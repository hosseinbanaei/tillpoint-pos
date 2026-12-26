// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::{Value, json};
use tauri::{Manager, State};
use tillpoint_core::App;

/// The single bridge between the UI and the Rust core. Errors cross the boundary as a
/// JSON string `{"code", "message"}` that the UI turns back into an `ApiError`.
#[tauri::command]
async fn rpc(app: State<'_, App>, cmd: String, token: Option<String>, args: Value) -> Result<Value, String> {
    app.call(&cmd, token.as_deref(), args).map_err(|e| json!({"code": e.code(), "message": e.to_string()}).to_string())
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // Per-user data directory: ~/.local/share/<identifier> on Linux, %APPDATA%\<identifier> on Windows.
            let dir = app.path().app_data_dir()?;
            app.manage(App::open(&dir)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![rpc])
        .run(tauri::generate_context!())
        .expect("failed to start Tillpoint");
}
