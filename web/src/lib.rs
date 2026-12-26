//! Browser demo entry point. It answers the same requests as the preview bridge, but the store
//! lives in this page's memory, so every visitor gets a private copy that a reload resets.

use serde_json::{Value, json};
use std::cell::OnceCell;
use tillpoint_core::App;
use wasm_bindgen::prelude::wasm_bindgen;

thread_local!(static APP: OnceCell<App> = const { OnceCell::new() });

/// Takes `{"cmd", "token", "args"}` and returns `{"ok": …}` or `{"error": {"code", "message"}}`.
#[wasm_bindgen]
pub fn rpc(body: &str) -> String {
    APP.with(|cell| {
        if cell.get().is_none() {
            match App::demo() {
                Ok(app) => drop(cell.set(app)),
                Err(e) => return json!({"error": {"code": e.code(), "message": e.to_string()}}).to_string(),
            }
        }
        let request: Value = serde_json::from_str(body).unwrap_or_default();
        let reply = cell.get().map(|app| {
            app.call(request["cmd"].as_str().unwrap_or(""), request["token"].as_str(), request["args"].clone())
        });
        match reply {
            Some(Ok(value)) => json!({"ok": value}),
            Some(Err(e)) => json!({"error": {"code": e.code(), "message": e.to_string()}}),
            None => json!({"error": {"code": "network", "message": "The demo store did not start"}}),
        }
        .to_string()
    })
}
