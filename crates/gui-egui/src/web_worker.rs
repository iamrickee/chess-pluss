//! CPU backend for the browser: runs searches in a Web Worker (the `cpu-worker`
//! crate) so the page stays responsive while the CPU thinks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use engine::Position;
use session::cpu::{CpuBackend, CpuPoll, CpuTask, SearchReply, SearchRequest, WORKER_READY};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{MessageEvent, Worker};

/// Loader script trunk generates for the `worker` binary (see index.html).
const WORKER_URL: &str = "./worker_loader.js";

#[derive(Default)]
struct Shared {
    worker: Option<Worker>,
    /// The worker drops messages sent before its wasm has loaded, so requests wait
    /// here until it posts `WORKER_READY`.
    ready: bool,
    queued: Vec<String>,
    replies: HashMap<u64, SearchReply>,
    /// Keeps the JS callback alive for as long as the worker exists.
    on_message: Option<Closure<dyn FnMut(MessageEvent)>>,
}

impl Shared {
    fn terminate(&mut self) {
        if let Some(w) = self.worker.take() {
            w.terminate();
        }
        self.on_message = None;
        self.ready = false;
        self.queued.clear();
        self.replies.clear();
    }

    fn handle_message(&mut self, json: &str) {
        if json == WORKER_READY {
            self.ready = true;
            if let Some(w) = &self.worker {
                for msg in self.queued.drain(..) {
                    let _ = w.post_message(&JsValue::from_str(&msg));
                }
            }
        } else if let Ok(reply) = SearchReply::from_json(json) {
            self.replies.insert(reply.id, reply);
        }
    }

    fn send(&mut self, msg: String) -> Result<(), String> {
        match &self.worker {
            Some(w) if self.ready => {
                w.post_message(&JsValue::from_str(&msg)).map_err(|e| format!("could not message worker: {e:?}"))
            }
            _ => {
                self.queued.push(msg);
                Ok(())
            }
        }
    }
}

/// Cheap to clone; clones share one worker.
#[derive(Clone, Default)]
pub struct WorkerBackend(Rc<RefCell<Shared>>);

impl WorkerBackend {
    fn ensure_worker(&self) -> Result<(), String> {
        let mut s = self.0.borrow_mut();
        if s.worker.is_some() {
            return Ok(());
        }
        let worker = Worker::new(WORKER_URL).map_err(|e| format!("could not start worker: {e:?}"))?;
        let shared = Rc::downgrade(&self.0);
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let (Some(shared), Some(json)) = (shared.upgrade(), event.data().as_string()) else { return };
            shared.borrow_mut().handle_message(&json);
        });
        worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        s.on_message = Some(on_message);
        s.worker = Some(worker);
        Ok(())
    }
}

struct WorkerTask {
    shared: Rc<RefCell<Shared>>,
    id: u64,
    error: Option<String>,
}

impl CpuTask for WorkerTask {
    fn poll(&mut self) -> CpuPoll {
        if let Some(e) = self.error.take() {
            return CpuPoll::Failed(e);
        }
        match self.shared.borrow_mut().replies.remove(&self.id) {
            None => CpuPoll::Pending,
            Some(SearchReply { result: Ok(res), .. }) => CpuPoll::Done(res),
            Some(SearchReply { result: Err(e), .. }) => CpuPoll::Failed(e),
        }
    }

    fn cancel(&mut self) {
        // A worker can't be interrupted mid-search, so kill it; a fresh one starts next time.
        self.shared.borrow_mut().terminate();
    }
}

impl CpuBackend for WorkerBackend {
    fn start(&mut self, _position: &Position, request: SearchRequest) -> Box<dyn CpuTask> {
        let id = request.id;
        let error = self.ensure_worker().and_then(|()| self.0.borrow_mut().send(request.to_json())).err();
        Box::new(WorkerTask { shared: Rc::clone(&self.0), id, error })
    }
}
