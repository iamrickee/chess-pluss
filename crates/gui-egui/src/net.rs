//! WebSocket connection to the room server (browser only; native builds report that
//! online play needs the web version).

use session::net::ServerMsg;

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
// Only a handful of these exist at a time, so the size difference doesn't matter.
#[allow(clippy::large_enum_variant)]
pub enum NetEvent {
    Msg(ServerMsg),
    Closed,
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use eframe::egui;
    use session::net::{ClientMsg, ServerMsg};
    use wasm_bindgen::prelude::*;
    use web_sys::{CloseEvent, Event, MessageEvent, WebSocket};

    use super::NetEvent;

    #[derive(Default)]
    struct Shared {
        open: bool,
        /// Messages sent before the socket opened.
        queued: Vec<String>,
        inbox: VecDeque<NetEvent>,
    }

    pub struct NetClient {
        ws: WebSocket,
        shared: Rc<RefCell<Shared>>,
        _on_open: Closure<dyn FnMut(Event)>,
        _on_message: Closure<dyn FnMut(MessageEvent)>,
        _on_close: Closure<dyn FnMut(CloseEvent)>,
    }

    impl NetClient {
        pub fn connect(ctx: &egui::Context) -> Result<Self, String> {
            let ws = WebSocket::new(&crate::web::ws_url()).map_err(|e| format!("could not connect: {e:?}"))?;
            let shared = Rc::new(RefCell::new(Shared::default()));

            let on_open = {
                let (shared, ws) = (Rc::clone(&shared), ws.clone());
                Closure::<dyn FnMut(Event)>::new(move |_| {
                    let mut s = shared.borrow_mut();
                    s.open = true;
                    for m in s.queued.drain(..) {
                        let _ = ws.send_with_str(&m);
                    }
                })
            };
            let on_message = {
                let (shared, ctx) = (Rc::clone(&shared), ctx.clone());
                Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
                    if let Some(text) = e.data().as_string()
                        && let Ok(msg) = ServerMsg::from_json(&text)
                    {
                        shared.borrow_mut().inbox.push_back(NetEvent::Msg(msg));
                        ctx.request_repaint();
                    }
                })
            };
            let on_close = {
                let (shared, ctx) = (Rc::clone(&shared), ctx.clone());
                Closure::<dyn FnMut(CloseEvent)>::new(move |_| {
                    let mut s = shared.borrow_mut();
                    s.open = false;
                    s.inbox.push_back(NetEvent::Closed);
                    ctx.request_repaint();
                })
            };
            ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
            ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
            ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
            Ok(NetClient { ws, shared, _on_open: on_open, _on_message: on_message, _on_close: on_close })
        }

        pub fn send(&self, msg: &ClientMsg) {
            let json = msg.to_json();
            let mut s = self.shared.borrow_mut();
            if s.open {
                let _ = self.ws.send_with_str(&json);
            } else {
                s.queued.push(json);
            }
        }

        pub fn poll(&self) -> Vec<NetEvent> {
            self.shared.borrow_mut().inbox.drain(..).collect()
        }

        pub fn is_open(&self) -> bool {
            self.shared.borrow().open
        }
    }

    impl Drop for NetClient {
        fn drop(&mut self) {
            self.ws.set_onopen(None);
            self.ws.set_onmessage(None);
            self.ws.set_onclose(None);
            let _ = self.ws.close();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use eframe::egui;
    use session::net::ClientMsg;

    use super::NetEvent;

    pub struct NetClient;

    impl NetClient {
        pub fn connect(_ctx: &egui::Context) -> Result<Self, String> {
            Err("Online play is available in the browser version.".into())
        }
        pub fn send(&self, _msg: &ClientMsg) {}
        pub fn poll(&self) -> Vec<NetEvent> {
            Vec::new()
        }
        pub fn is_open(&self) -> bool {
            false
        }
    }
}

pub use imp::NetClient;
