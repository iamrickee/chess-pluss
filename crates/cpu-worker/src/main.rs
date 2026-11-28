//! Browser Web Worker: receives a JSON `SearchRequest`, runs the search, posts back a
//! JSON `SearchReply`. Running here keeps the page responsive while the CPU thinks.
//! Built by trunk alongside the web frontend (see `crates/gui-egui/index.html`).

#[cfg(target_arch = "wasm32")]
fn main() {
    use session::cpu::{SearchReply, SearchRequest};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    use web_sys::{DedicatedWorkerGlobalScope, MessageEvent};

    console_error_panic_hook::set_once();
    let scope: DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    let reply_scope = scope.clone();
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        let reply = match event.data().as_string().map(|json| SearchRequest::from_json(&json)) {
            Some(Ok(request)) => request.run(),
            Some(Err(e)) => SearchReply { id: 0, result: Err(format!("bad request: {e}")) },
            None => SearchReply { id: 0, result: Err("expected a JSON string".into()) },
        };
        let _ = reply_scope.post_message(&JsValue::from_str(&reply.to_json()));
    });
    scope.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget(); // lives as long as the worker

    // Messages that arrive while the wasm is still loading are dropped by the browser,
    // so tell the page we are ready; it queues requests until then.
    let _ = scope.post_message(&JsValue::from_str(session::cpu::WORKER_READY));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("cpu-worker only runs in a browser as a Web Worker; build the web app with trunk.");
}
