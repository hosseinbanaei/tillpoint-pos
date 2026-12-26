//! Loopback-only preview server. The desktop app is the product; this exists so the
//! same UI and the same Rust core can be demonstrated in a browser and tested end to end.
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};
use tillpoint_core::App;
use tiny_http::{Header, Method, Request, Response, Server};

const MAX_BODY: u64 = 1_000_000;

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

fn json_response(status: u16, body: &Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(Header::from_bytes("Content-Type", "application/json").expect("static header"))
}

fn rpc(app: &App, req: &mut Request) -> Response<std::io::Cursor<Vec<u8>>> {
    let mut body = String::new();
    if req.as_reader().take(MAX_BODY).read_to_string(&mut body).is_err() {
        return json_response(400, &json!({"code": "invalid", "message": "unreadable body"}));
    }
    let Ok(v) = serde_json::from_str::<Value>(&body) else {
        return json_response(400, &json!({"code": "invalid", "message": "body must be JSON"}));
    };
    let token = v["token"].as_str();
    match app.call(v["cmd"].as_str().unwrap_or(""), token, v["args"].clone()) {
        Ok(result) => json_response(200, &json!({"ok": result})),
        Err(e) => json_response(200, &json!({"error": {"code": e.code(), "message": e.to_string()}})),
    }
}

fn serve_file(root: &Path, url: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    let rel = url.split('?').next().unwrap_or("/").trim_start_matches('/');
    let wanted = if rel.is_empty() { root.join("index.html") } else { root.join(rel) };
    // Canonicalise so `..` and symlinks cannot leave the UI folder; unknown paths fall back to the SPA shell.
    let path = wanted
        .canonicalize()
        .ok()
        .filter(|p| p.starts_with(root) && p.is_file())
        .unwrap_or_else(|| root.join("index.html"));
    match std::fs::read(&path) {
        Ok(bytes) => Response::from_data(bytes)
            .with_header(Header::from_bytes("Content-Type", mime(&path)).expect("static header")),
        Err(_) => Response::from_string("UI not built: run `npm run build` in ui/").with_status_code(404),
    }
}

fn main() {
    let port: u16 = std::env::var("TILLPOINT_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5174);
    let data = PathBuf::from(std::env::var("TILLPOINT_DATA").unwrap_or_else(|_| ".local/data".into()));
    let ui = PathBuf::from(std::env::var("TILLPOINT_UI").unwrap_or_else(|_| "ui/dist".into()))
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("ui/dist"));
    let app = App::open(&data).unwrap_or_else(|e| {
        eprintln!("cannot open data directory {}: {e}", data.display());
        std::process::exit(1);
    });
    let server = Server::http(("127.0.0.1", port)).unwrap_or_else(|e| {
        eprintln!("cannot listen on 127.0.0.1:{port}: {e}");
        std::process::exit(1);
    });
    println!("Tillpoint preview on http://127.0.0.1:{port} (data: {})", data.display());
    let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    for mut req in server.incoming_requests() {
        // Reject foreign Host headers so a web page cannot reach this server through DNS rebinding.
        let host_ok =
            req.headers().iter().any(|h| h.field.equiv("Host") && allowed.iter().any(|a| a == h.value.as_str()));
        let response = if !host_ok {
            Response::from_string("forbidden").with_status_code(403)
        } else if req.method() == &Method::Post && req.url() == "/rpc" {
            // Another site can post plain text here without asking; JSON needs a preflight, which fails.
            if req
                .headers()
                .iter()
                .any(|h| h.field.equiv("Content-Type") && h.value.as_str().starts_with("application/json"))
            {
                rpc(&app, &mut req)
            } else {
                json_response(415, &json!({"code": "invalid", "message": "body must be sent as application/json"}))
            }
        } else if req.method() == &Method::Get {
            serve_file(&ui, req.url())
        } else {
            Response::from_string("method not allowed").with_status_code(405)
        };
        let _ = req.respond(response);
    }
}
