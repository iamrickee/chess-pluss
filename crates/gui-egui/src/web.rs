//! Browser helpers: the page URL (invite links), saved seats for reconnecting, and the
//! share sheet. Native builds get harmless stand-ins.

#[cfg(target_arch = "wasm32")]
mod imp {
    use wasm_bindgen::{JsCast, JsValue};

    const SEAT_KEY: &str = "chess-pluss-seat";

    fn window() -> Option<web_sys::Window> {
        web_sys::window()
    }

    /// `?room=CODE` from the address bar.
    pub fn url_room() -> Option<String> {
        let search = window()?.location().search().ok()?;
        let code = search.trim_start_matches('?').split('&').find_map(|kv| kv.strip_prefix("room="))?;
        let code = session::net::clean_code(code);
        (!code.is_empty()).then_some(code)
    }

    /// Puts the room in the address bar (so a reload rejoins), or clears it.
    pub fn set_url_room(code: Option<&str>) {
        let Some(w) = window() else { return };
        let Ok(path) = w.location().pathname() else { return };
        let url = match code {
            Some(c) => format!("{path}?room={c}"),
            None => path,
        };
        if let Ok(h) = w.history() {
            let _ = h.replace_state_with_url(&JsValue::NULL, "", Some(&url));
        }
    }

    pub fn invite_link(code: &str) -> String {
        let Some(w) = window() else { return code.to_string() };
        let loc = w.location();
        format!("{}{}?room={code}", loc.origin().unwrap_or_default(), loc.pathname().unwrap_or_default())
    }

    pub fn ws_url() -> String {
        let loc = window().expect("window").location();
        let scheme = if loc.protocol().as_deref() == Ok("https:") { "wss" } else { "ws" };
        format!("{scheme}://{}/ws", loc.host().unwrap_or_default())
    }

    fn storage() -> Option<web_sys::Storage> {
        window()?.local_storage().ok().flatten()
    }

    /// The seat token saved for `code`, if this browser was playing there.
    pub fn saved_token(code: &str) -> Option<String> {
        let v = storage()?.get_item(SEAT_KEY).ok().flatten()?;
        let (c, token) = v.split_once(':')?;
        (c == code).then(|| token.to_string())
    }

    pub fn save_seat(code: &str, token: &str) {
        if let Some(s) = storage() {
            let _ = s.set_item(SEAT_KEY, &format!("{code}:{token}"));
        }
    }

    /// A saved on/off preference (None if never set).
    pub fn load_flag(key: &str) -> Option<bool> {
        storage()?.get_item(key).ok().flatten().map(|v| v == "1")
    }

    pub fn save_flag(key: &str, on: bool) {
        if let Some(s) = storage() {
            let _ = s.set_item(key, if on { "1" } else { "0" });
        }
    }

    pub fn clear_seat() {
        if let Some(s) = storage() {
            let _ = s.remove_item(SEAT_KEY);
        }
    }

    /// Opens the phone's share sheet. Returns false where there isn't one (desktop).
    pub fn share(title: &str, url: &str) -> bool {
        let Some(w) = window() else { return false };
        let nav: JsValue = w.navigator().into();
        let Ok(share) = js_sys::Reflect::get(&nav, &JsValue::from_str("share")) else { return false };
        let Ok(share) = share.dyn_into::<js_sys::Function>() else { return false };
        let data = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&data, &"title".into(), &title.into());
        let _ = js_sys::Reflect::set(&data, &"url".into(), &url.into());
        share.call1(&nav, &data).is_ok()
    }

    /// Catches the browser's Back button while a game or the tutorial is open: an
    /// extra history entry is kept while guarded, so Back only removes that entry
    /// (reported by `update`) instead of leaving the page.
    ///
    /// Mobile Chrome (and Brave) skip history entries a page adds without a user
    /// gesture, so besides the entry added as soon as a game opens, another one is
    /// added inside the next real tap or key press, which those browsers respect.
    pub struct BackGuard {
        /// Leftover entries being removed after the game ended (that `popstate` is ignored).
        settling: bool,
        state: std::rc::Rc<GuardState>,
    }

    #[derive(Default)]
    struct GuardState {
        /// Should Back be caught right now (a game or the tutorial is open)?
        wanted: std::cell::Cell<bool>,
        /// Our entries above the page's own one.
        depth: std::cell::Cell<i32>,
        /// Has an entry been added during a tap since the guard was (re)armed?
        gesture_pushed: std::cell::Cell<bool>,
        popped: std::cell::Cell<bool>,
        ignore: std::cell::Cell<u32>,
    }

    const GUARD_STATE: &str = "chess-pluss-guard";

    fn push_entry(s: &GuardState) -> bool {
        let ok = window()
            .and_then(|w| w.history().ok())
            .is_some_and(|h| h.push_state(&JsValue::from_str(GUARD_STATE), "").is_ok());
        if ok {
            s.depth.set(s.depth.get() + 1);
        }
        ok
    }

    impl BackGuard {
        pub fn new(ctx: &eframe::egui::Context) -> Self {
            use wasm_bindgen::closure::Closure;
            let state = std::rc::Rc::new(GuardState::default());
            if let Some(w) = window() {
                let s = std::rc::Rc::clone(&state);
                let ctx = ctx.clone();
                let on_pop = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
                    if s.ignore.get() > 0 {
                        s.ignore.set(s.ignore.get() - 1);
                    } else if s.depth.get() > 0 {
                        s.depth.set(s.depth.get() - 1);
                        s.popped.set(true);
                    }
                    ctx.request_repaint();
                });
                let _ = w.add_event_listener_with_callback("popstate", on_pop.as_ref().unchecked_ref());
                on_pop.forget();

                // Taps and key presses count as user gestures for the history entry.
                let s = std::rc::Rc::clone(&state);
                let on_gesture = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
                    if s.wanted.get() && !s.gesture_pushed.get() && s.ignore.get() == 0 && push_entry(&s) {
                        s.gesture_pushed.set(true);
                    }
                });
                for event in ["pointerup", "touchend", "keydown"] {
                    let _ = w.add_event_listener_with_callback_and_bool(event, on_gesture.as_ref().unchecked_ref(), true);
                }
                on_gesture.forget();
            }
            BackGuard { settling: false, state }
        }

        /// Call every frame with whether Back should be caught. Returns true when Back
        /// was pressed while caught (the guard re-arms itself if still wanted).
        pub fn update(&mut self, guard: bool) -> bool {
            let s = &self.state;
            let Some(history) = window().and_then(|w| w.history().ok()) else { return false };
            let pressed = s.popped.replace(false);
            if pressed {
                // Re-arm with a gesture entry on the next tap (e.g. "Stay").
                s.gesture_pushed.set(false);
            }
            s.wanted.set(guard);
            if guard && s.depth.get() == 0 && s.ignore.get() == 0 {
                s.gesture_pushed.set(false);
                push_entry(s);
            } else if !guard && s.depth.get() > 0 {
                // Done: drop our entries so Back on the menu leaves the page.
                let n = s.depth.replace(0);
                s.ignore.set(s.ignore.get() + 1);
                self.settling = history.go_with_delta(-n).is_ok();
            }
            if self.settling && s.ignore.get() == 0 {
                // The entry we went back to may still name a room.
                self.settling = false;
                set_url_room(None);
            }
            pressed
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    pub fn url_room() -> Option<String> {
        None
    }
    pub fn set_url_room(_code: Option<&str>) {}
    pub fn invite_link(code: &str) -> String {
        format!("http://localhost:3000/?room={code}")
    }
    pub fn saved_token(_code: &str) -> Option<String> {
        None
    }
    pub fn save_seat(_code: &str, _token: &str) {}
    pub fn clear_seat() {}
    pub fn load_flag(_key: &str) -> Option<bool> {
        None
    }
    pub fn save_flag(_key: &str, _on: bool) {}
    pub fn share(_title: &str, _url: &str) -> bool {
        false
    }
    /// No browser Back button natively.
    pub struct BackGuard;
    impl BackGuard {
        pub fn new(_ctx: &eframe::egui::Context) -> Self {
            BackGuard
        }
        pub fn update(&mut self, _guard: bool) -> bool {
            false
        }
    }
}

pub use imp::*;
