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
}

pub use imp::*;
