//! The in-memory store behind the browser demo.

use serde_json::{Value, json};
use tillpoint_core::App;

fn sign_in(app: &App, user: &str) -> String {
    let reply = app.call("auth.login", None, json!({"username": user, "password": "tillpoint-demo"})).unwrap();
    reply["token"].as_str().unwrap().to_string()
}

#[test]
fn public_accounts_work_and_backups_restore_without_a_disk() {
    let app = App::demo().unwrap();
    sign_in(&app, "sam");
    sign_in(&app, "mara");
    let token = sign_in(&app, "admin");
    let call = |cmd: &str, args: Value| app.call(cmd, Some(&token), args).unwrap();

    let export = call("reports.export", json!({"kind": "inventory"}));
    assert!(export["csv"].as_str().unwrap().lines().count() > 1);

    let backup = call("backup.create", json!({}));
    call("settings.set", json!({"store_name": "Changed"}));
    assert_eq!(call("backup.list", json!({}))[0]["name"], backup["name"]);
    call("backup.restore", json!({"name": backup["name"]}));

    let token = sign_in(&app, "admin");
    let settings = app.call("settings.get", Some(&token), json!({})).unwrap();
    assert_eq!(settings["store_name"], "Marigold Cafe");
}
