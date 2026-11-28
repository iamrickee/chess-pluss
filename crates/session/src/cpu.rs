//! Pluggable CPU execution. The game controller asks a [`CpuBackend`] to start a
//! search and then polls the returned [`CpuTask`] from `Game::update`, so the
//! search can run anywhere: a native thread, a browser Web Worker, a remote server,
//! or inline (blocking) as a last resort.

use std::sync::Arc;

use engine::search::{self, SearchLimits, SearchResult};
use engine::{Position, Ruleset, RulesetSpec};
use serde::{Deserialize, Serialize};

/// A self-contained search job that can cross thread, worker or network boundaries.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchRequest {
    pub id: u64,
    pub spec: RulesetSpec,
    pub start_fen: String,
    /// Moves played from `start_fen`, in UCI notation (needed for repetition detection).
    pub moves: Vec<String>,
    pub limits: SearchLimits,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchReply {
    pub id: u64,
    pub result: Result<SearchResult, String>,
}

impl SearchRequest {
    /// Rebuilds the position from scratch (for backends without shared memory).
    pub fn position(&self) -> Result<Position, String> {
        let rules = Ruleset::new(self.spec.clone())?;
        self.position_with(&rules)
    }

    /// Like [`Self::position`], reusing an already-built ruleset.
    pub fn position_with(&self, rules: &Arc<Ruleset>) -> Result<Position, String> {
        let mut pos = Position::from_fen(Arc::clone(rules), &self.start_fen)?;
        for uci in &self.moves {
            let m = pos.parse_uci(uci).ok_or_else(|| format!("illegal move in history: {uci}"))?;
            pos.make_move(m);
        }
        Ok(pos)
    }

    /// Runs the search to completion on the current thread.
    pub fn run(&self) -> SearchReply {
        let result = self.position().map(|pos| {
            let stop = std::sync::atomic::AtomicBool::new(false);
            search::search(&pos, &self.limits, &stop)
        });
        SearchReply { id: self.id, result }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("request serialises")
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
}

impl SearchReply {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("reply serialises")
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
}

/// Sent by an out-of-process worker once it can accept requests.
pub const WORKER_READY: &str = "ready";

pub enum CpuPoll {
    Pending,
    Done(SearchResult),
    Failed(String),
}

/// A running search.
pub trait CpuTask {
    fn poll(&mut self) -> CpuPoll;
    /// Abandon the search. Must not block.
    fn cancel(&mut self);
}

/// Starts searches. `position` is the live position (cheap to clone for in-process
/// backends); `request` is the same job as plain data (for out-of-process backends).
pub trait CpuBackend {
    fn start(&mut self, position: &Position, request: SearchRequest) -> Box<dyn CpuTask>;
}

/// The best backend for the current platform: a background thread natively,
/// inline on the web (frontends should install a Web Worker backend instead).
pub fn default_backend() -> Box<dyn CpuBackend> {
    #[cfg(not(target_arch = "wasm32"))]
    return Box::new(ThreadBackend);
    #[cfg(target_arch = "wasm32")]
    return Box::new(InlineBackend);
}

// ---------------------------------------------------------------- inline

/// Runs the search synchronously inside `start`. Simple and portable, but it
/// blocks the caller for the whole search.
pub struct InlineBackend;

struct ReadyTask(Option<CpuPoll>);

impl CpuTask for ReadyTask {
    fn poll(&mut self) -> CpuPoll {
        self.0.take().unwrap_or(CpuPoll::Pending)
    }
    fn cancel(&mut self) {
        self.0 = None;
    }
}

impl CpuBackend for InlineBackend {
    fn start(&mut self, position: &Position, request: SearchRequest) -> Box<dyn CpuTask> {
        let stop = std::sync::atomic::AtomicBool::new(false);
        let res = search::search(position, &request.limits, &stop);
        Box::new(ReadyTask(Some(CpuPoll::Done(res))))
    }
}

// ---------------------------------------------------------------- native thread

#[cfg(not(target_arch = "wasm32"))]
pub use thread::ThreadBackend;

#[cfg(not(target_arch = "wasm32"))]
mod thread {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, TryRecvError};
    use std::sync::Arc;

    use engine::search::{self, SearchResult};
    use engine::Position;

    use super::*;

    /// Runs each search on its own OS thread.
    pub struct ThreadBackend;

    struct ThreadTask {
        rx: Receiver<SearchResult>,
        stop: Arc<AtomicBool>,
    }

    impl CpuTask for ThreadTask {
        fn poll(&mut self) -> CpuPoll {
            match self.rx.try_recv() {
                Ok(res) => CpuPoll::Done(res),
                Err(TryRecvError::Empty) => CpuPoll::Pending,
                Err(TryRecvError::Disconnected) => CpuPoll::Failed("search thread exited".into()),
            }
        }
        fn cancel(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    impl Drop for ThreadTask {
        fn drop(&mut self) {
            self.cancel();
        }
    }

    impl CpuBackend for ThreadBackend {
        fn start(&mut self, position: &Position, request: SearchRequest) -> Box<dyn CpuTask> {
            let (tx, rx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let pos = position.clone();
            let flag = Arc::clone(&stop);
            std::thread::spawn(move || {
                let _ = tx.send(search::search(&pos, &request.limits, &flag));
            });
            Box::new(ThreadTask { rx, stop })
        }
    }
}
