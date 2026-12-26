//! End-to-end scenarios through the same command API the UI uses.
use serde_json::{Value, json};
use std::path::PathBuf;
use tillpoint_core::App;

struct Env {
    app: App,
    dir: PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tillpoint-test-{tag}-{}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    d
}

fn setup(tag: &str, demo: bool, inclusive: bool) -> Env {
    let dir = temp_dir(tag);
    let app = App::open(&dir).unwrap();
    app.call(
        "setup.complete",
        None,
        json!({"store_name": "Test Store", "currency": "USD", "currency_symbol": "$", "prices_include_tax": inclusive,
        "username": "owner", "display_name": "Owner", "password": "correct-horse", "demo": demo}),
    )
    .unwrap();
    Env { app, dir }
}

fn login(app: &App, user: &str, pass: &str) -> String {
    app.call("auth.login", None, json!({"username": user, "password": pass})).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string()
}

fn call(app: &App, t: &str, cmd: &str, args: Value) -> Value {
    app.call(cmd, Some(t), args).unwrap_or_else(|e| panic!("{cmd} failed: {e}"))
}

fn fail(app: &App, t: &str, cmd: &str, args: Value) -> String {
    app.call(cmd, Some(t), args).unwrap_err().code().to_string()
}

/// Tea 10.00 at 10% tax and Cake 3.33 at 0%, 10 and 5 in stock. Returns (admin token, tea id, cake id).
fn catalog(app: &App) -> (String, i64, i64) {
    let t = login(app, "owner", "correct-horse");
    let tax10 = call(app, &t, "catalog.save_tax", json!({"name": "Ten", "rate_bp": 1000}))["id"].as_i64().unwrap();
    let tax0 =
        call(app, &t, "catalog.taxes", json!({})).as_array().unwrap().iter().find(|x| x["rate_bp"] == 0).unwrap()["id"]
            .as_i64()
            .unwrap();
    let mk = |name: &str, sku: &str, price: i64, cost: Value, stock: i64, tax: i64, barcode: Value| {
        call(
            app,
            &t,
            "catalog.save_product",
            json!({"name": name, "tax_rate_id": tax, "variants": [{"sku": sku, "barcode": barcode, "price_cents": price, "cost_cents": cost, "reorder_level": 2, "initial_stock": stock}]}),
        );
        call(app, &t, "catalog.lookup", json!({"code": sku}))["variant_id"].as_i64().unwrap()
    };
    let tea = mk("Tea", "TEA", 1000, json!(400), 10, tax10, json!("4006381333931"));
    let cake = mk("Cake", "CAKE", 333, Value::Null, 5, tax0, Value::Null);
    (t, tea, cake)
}

fn open_shift(app: &App, t: &str, float: i64) {
    call(app, t, "shifts.open", json!({"opening_cents": float}));
}

#[test]
fn offline_sale_with_discounts_and_taxes_updates_stock_and_receipt() {
    let env = setup("sale", false, false);
    let (t, tea, cake) = catalog(&env.app);
    open_shift(&env.app, &t, 10_000);
    let cart = json!({"lines": [
        {"variant_id": tea, "qty": 2, "discount": {"kind": "percent", "bp": 1000}},
        {"variant_id": cake, "qty": 1}], "order_discount": {"kind": "amount", "cents": 100}});
    let q = call(&env.app, &t, "sales.quote", cart.clone());
    assert_eq!(
        (
            q["subtotal_cents"].as_i64(),
            q["discount_cents"].as_i64(),
            q["tax_cents"].as_i64(),
            q["total_cents"].as_i64()
        ),
        (Some(2333), Some(300), Some(172), Some(2205))
    );
    let mut checkout = cart;
    checkout["payments"] = json!([{"method": "cash", "amount_cents": 3000}]);
    let r = call(&env.app, &t, "sales.checkout", checkout);
    let text = r["receipt"].as_str().unwrap();
    assert!(
        text.contains("Test Store") && text.contains("$22.05") && text.contains("Change") && text.contains("$7.95"),
        "{text}"
    );
    assert!(r["print_error"].is_null());
    let stock = call(&env.app, &t, "inventory.stock", json!({}));
    let on_hand =
        |id: i64| stock.as_array().unwrap().iter().find(|s| s["variant_id"] == id).unwrap()["stock"].as_i64().unwrap();
    assert_eq!((on_hand(tea), on_hand(cake)), (8, 4));
    assert_eq!(call(&env.app, &t, "db.check", json!({}))["ok"], true);
}

#[test]
fn tax_inclusive_pricing_does_not_add_tax_on_top() {
    let env = setup("incl", false, true);
    let (t, tea, _) = catalog(&env.app);
    let q = call(&env.app, &t, "sales.quote", json!({"lines": [{"variant_id": tea, "qty": 1}]}));
    assert_eq!((q["total_cents"].as_i64(), q["tax_cents"].as_i64()), (Some(1000), Some(91)));
}

#[test]
fn barcode_lookup_and_unknown_code() {
    let env = setup("scan", false, false);
    let (t, tea, _) = catalog(&env.app);
    assert_eq!(call(&env.app, &t, "catalog.lookup", json!({"code": " 4006381333931 "}))["variant_id"], tea);
    assert_eq!(fail(&env.app, &t, "catalog.lookup", json!({"code": "9999999999999"})), "not_found");
}

#[test]
fn failed_checkout_leaves_no_trace() {
    let env = setup("atomic", false, false);
    let (t, tea, cake) = catalog(&env.app);
    open_shift(&env.app, &t, 0);
    let bad = json!({"lines": [{"variant_id": tea, "qty": 1}, {"variant_id": cake, "qty": 6}], "payments": [{"method": "cash", "amount_cents": 99_999}]});
    assert_eq!(fail(&env.app, &t, "sales.checkout", bad), "conflict");
    assert_eq!(call(&env.app, &t, "sales.list", json!({})).as_array().unwrap().len(), 0);
    let stock = call(&env.app, &t, "inventory.stock", json!({}));
    assert!(stock.as_array().unwrap().iter().any(|s| s["variant_id"] == tea && s["stock"] == 10));
    let ok = json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": 1100}]});
    let id = call(&env.app, &t, "sales.checkout", ok)["sale_id"].as_i64().unwrap();
    assert!(call(&env.app, &t, "sales.get", json!({"id": id}))["receipt_no"].as_str().unwrap().ends_with("-000001"));
}

#[test]
fn requires_open_shift_and_full_payment() {
    let env = setup("pay", false, false);
    let (t, tea, _) = catalog(&env.app);
    let sale =
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": 1100}]});
    assert_eq!(fail(&env.app, &t, "sales.checkout", sale.clone()), "conflict");
    open_shift(&env.app, &t, 0);
    let short =
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "card", "amount_cents": 500}]});
    assert_eq!(fail(&env.app, &t, "sales.checkout", short), "invalid");
    call(&env.app, &t, "sales.checkout", sale);
}

#[test]
fn returns_restock_and_never_exceed_sold_quantity() {
    let env = setup("ret", false, false);
    let (t, tea, _) = catalog(&env.app);
    open_shift(&env.app, &t, 10_000);
    let id = call(
        &env.app,
        &t,
        "sales.checkout",
        json!({"lines": [{"variant_id": tea, "qty": 3, "discount": {"kind": "amount", "cents": 100}}],
        "payments": [{"method": "card", "amount_cents": 3190, "reference": "A1"}]}),
    )["sale_id"]
        .as_i64()
        .unwrap();
    let sale = call(&env.app, &t, "sales.get", json!({"id": id}));
    assert_eq!(sale["total_cents"], 3190);
    let line = sale["lines"][0]["id"].as_i64().unwrap();
    let refund = |qty: i64, method: &str| {
        env.app.call("sales.refund", Some(&t), json!({"sale_id": id, "lines": [{"sale_line_id": line, "qty": qty}], "method": method, "reason": "faulty", "restock": true}))
    };
    assert_eq!(refund(1, "other").unwrap_err().code(), "invalid");
    refund(1, "card").unwrap();
    refund(1, "card").unwrap();
    assert_eq!(refund(2, "card").unwrap_err().code(), "conflict");
    refund(1, "card").unwrap();
    let after = call(&env.app, &t, "sales.get", json!({"id": id}));
    let refunded: i64 = after["refunds"].as_array().unwrap().iter().map(|r| r["refund_cents"].as_i64().unwrap()).sum();
    assert_eq!(refunded, 3190);
    let stock = call(&env.app, &t, "inventory.stock", json!({}));
    assert!(stock.as_array().unwrap().iter().any(|s| s["variant_id"] == tea && s["stock"] == 10));
    assert_eq!(call(&env.app, &t, "db.check", json!({}))["ok"], true);
}

#[test]
fn shift_reconciliation_counts_cash_flows_only() {
    let env = setup("shift", false, false);
    let (t, tea, _) = catalog(&env.app);
    open_shift(&env.app, &t, 10_000);
    let cash =
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": 2000}]});
    let sale = call(&env.app, &t, "sales.checkout", cash)["sale_id"].as_i64().unwrap();
    call(
        &env.app,
        &t,
        "sales.checkout",
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "card", "amount_cents": 1100}]}),
    );
    call(&env.app, &t, "shifts.cash_move", json!({"kind": "in", "amount_cents": 500, "reason": "float top-up"}));
    call(&env.app, &t, "shifts.cash_move", json!({"kind": "out", "amount_cents": 300, "reason": "supplies"}));
    let line = call(&env.app, &t, "sales.get", json!({"id": sale}))["lines"][0]["id"].as_i64().unwrap();
    call(
        &env.app,
        &t,
        "sales.refund",
        json!({"sale_id": sale, "lines": [{"sale_line_id": line, "qty": 1}], "method": "cash", "restock": false}),
    );
    // 10000 float + 1100 cash sale + 500 in - 300 out - 1100 cash refund
    let current = call(&env.app, &t, "shifts.current", json!({}));
    assert_eq!(current["totals"]["expected_cash_cents"], 10_200);
    assert_eq!(current["totals"]["card_sales_cents"], 1100);
    assert_eq!(fail(&env.app, &t, "shifts.close", json!({"counted_cents": 10_100})), "invalid");
    call(&env.app, &t, "shifts.close", json!({"counted_cents": 10_100, "note": "short by one dollar"}));
    let shifts = call(&env.app, &t, "shifts.list", json!({}));
    assert_eq!(shifts[0]["difference_cents"], -100);
    assert!(call(&env.app, &t, "shifts.current", json!({})).is_null());
    assert_eq!(
        fail(&env.app, &t, "shifts.cash_move", json!({"kind": "in", "amount_cents": 1, "reason": "x"})),
        "conflict"
    );
}

#[test]
fn permissions_are_enforced_server_side() {
    let env = setup("perm", false, false);
    let (admin, tea, _) = catalog(&env.app);
    call(
        &env.app,
        &admin,
        "users.create",
        json!({"username": "cara", "display_name": "Cara", "role": "cashier", "password": "correct-horse"}),
    );
    let c = login(&env.app, "cara", "correct-horse");
    open_shift(&env.app, &admin, 0);
    for (cmd, args) in [
        ("users.list", json!({})),
        ("sales.refund", json!({"sale_id": 1, "lines": [], "method": "cash", "restock": false})),
        ("inventory.adjust", json!({"variant_id": tea, "mode": "delta", "quantity": 1, "reason": "adjustment"})),
        ("reports.dashboard", json!({})),
        ("settings.set", json!({"store_name": "x"})),
        ("backup.create", json!({})),
        ("catalog.save_category", json!({"name": "x"})),
    ] {
        assert_eq!(fail(&env.app, &c, cmd, args), "forbidden", "{cmd}");
    }
    let big = json!({"lines": [{"variant_id": tea, "qty": 1, "discount": {"kind": "percent", "bp": 2500}}], "payments": [{"method": "cash", "amount_cents": 2000}]});
    assert_eq!(fail(&env.app, &c, "sales.checkout", big.clone()), "forbidden");
    call(&env.app, &admin, "sales.checkout", big);
    assert_eq!(env.app.call("sales.list", None, json!({})).unwrap_err().code(), "unauthenticated");
    // A cashier only sees their own sales.
    assert_eq!(call(&env.app, &c, "sales.list", json!({})).as_array().unwrap().len(), 0);
}

#[test]
fn stock_adjustments_keep_ledger_consistent() {
    let env = setup("stock", false, false);
    let (t, tea, _) = catalog(&env.app);
    call(
        &env.app,
        &t,
        "inventory.adjust",
        json!({"variant_id": tea, "mode": "count", "quantity": 4, "reason": "correction", "note": "recount"}),
    );
    call(
        &env.app,
        &t,
        "inventory.adjust",
        json!({"variant_id": tea, "mode": "delta", "quantity": -1, "reason": "damage"}),
    );
    assert_eq!(
        fail(
            &env.app,
            &t,
            "inventory.adjust",
            json!({"variant_id": tea, "mode": "delta", "quantity": -50, "reason": "damage"})
        ),
        "conflict"
    );
    let low = call(&env.app, &t, "inventory.stock", json!({"low_only": true}));
    assert!(
        low.as_array().unwrap().iter().any(|s| s["variant_id"] == tea && s["stock"] == 3 && s["low"] == 0)
            || low.as_array().unwrap().iter().all(|s| s["variant_id"] != tea)
    );
    let moves = call(&env.app, &t, "inventory.movements", json!({"variant_id": tea}));
    assert_eq!(moves.as_array().unwrap().len(), 3);
    assert_eq!(call(&env.app, &t, "db.check", json!({}))["ok"], true);
}

#[test]
fn purchase_order_receiving_adds_stock_and_updates_cost() {
    let env = setup("po", false, false);
    let (t, tea, _) = catalog(&env.app);
    let sup = call(&env.app, &t, "catalog.save_supplier", json!({"name": "Acme"}))["id"].as_i64().unwrap();
    let po = call(
        &env.app,
        &t,
        "purchasing.create",
        json!({"supplier_id": sup, "lines": [{"variant_id": tea, "qty": 20, "unit_cost_cents": 450}]}),
    )["id"]
        .as_i64()
        .unwrap();
    call(&env.app, &t, "purchasing.receive", json!({"id": po}));
    assert_eq!(fail(&env.app, &t, "purchasing.receive", json!({"id": po})), "conflict");
    let stock = call(&env.app, &t, "inventory.stock", json!({}));
    let tea_row = stock.as_array().unwrap().iter().find(|s| s["variant_id"] == tea).unwrap();
    assert_eq!((tea_row["stock"].as_i64(), tea_row["cost_cents"].as_i64()), (Some(30), Some(450)));
}

#[test]
fn backup_restore_round_trip() {
    let env = setup("backup", false, false);
    let (t, tea, _) = catalog(&env.app);
    open_shift(&env.app, &t, 0);
    let name = call(&env.app, &t, "backup.create", json!({}))["name"].as_str().unwrap().to_string();
    call(
        &env.app,
        &t,
        "sales.checkout",
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": 1100}]}),
    );
    assert_eq!(call(&env.app, &t, "sales.list", json!({})).as_array().unwrap().len(), 1);
    assert_eq!(fail(&env.app, &t, "backup.restore", json!({"name": "../x.db"})), "invalid");
    call(&env.app, &t, "backup.restore", json!({"name": name}));
    let t = login(&env.app, "owner", "correct-horse");
    assert_eq!(call(&env.app, &t, "sales.list", json!({})).as_array().unwrap().len(), 0);
    assert!(
        call(&env.app, &t, "backup.list", json!({}))
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["name"].as_str().unwrap().starts_with("pre-restore-"))
    );
}

#[test]
fn corrupt_database_recovers_from_latest_backup() {
    let dir = temp_dir("recover");
    {
        let env = {
            let app = App::open(&dir).unwrap();
            app.call("setup.complete", None, json!({"store_name": "Recover Co", "username": "owner", "display_name": "Owner", "password": "correct-horse"})).unwrap();
            Env { app, dir: dir.clone() }
        };
        let t = login(&env.app, "owner", "correct-horse");
        call(&env.app, &t, "backup.create", json!({}));
        std::mem::forget(env); // keep the directory for the reopen below
    }
    std::fs::write(dir.join("tillpoint.db"), b"this is not a database at all, definitely not").unwrap();
    std::fs::remove_file(dir.join("tillpoint.db-wal")).ok();
    std::fs::remove_file(dir.join("tillpoint.db-shm")).ok();
    let app = App::open(&dir).unwrap();
    let status = app.call("app.status", None, json!({})).unwrap();
    assert!(status["recovery_notice"].as_str().unwrap().contains("restored from backup"));
    assert_eq!(status["store_name"], "Recover Co");
    assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".corrupt-")));
    let _env = Env { app, dir };
}

#[test]
fn sync_outbox_records_changes_for_later_upload() {
    let env = setup("sync", false, false);
    let (t, tea, _) = catalog(&env.app);
    open_shift(&env.app, &t, 0);
    call(
        &env.app,
        &t,
        "sales.checkout",
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": 1100}]}),
    );
    let batch = call(&env.app, &t, "sync.pending", json!({"limit": 500}));
    let changes = batch["changes"].as_array().unwrap();
    let sale = changes.iter().find(|c| c["entity"] == "sale").expect("sale change");
    assert_eq!(sale["data"]["sale_lines"].as_array().unwrap().len(), 1);
    assert_eq!(sale["data"]["payments"].as_array().unwrap().len(), 1);
    let seqs: Vec<i64> = changes.iter().map(|c| c["seq"].as_i64().unwrap()).collect();
    assert_eq!(
        call(&env.app, &t, "sync.ack", json!({"seqs": seqs}))["acknowledged"].as_i64().unwrap(),
        changes.len() as i64
    );
    assert_eq!(call(&env.app, &t, "sync.status", json!({}))["pending"], 0);
}

#[test]
fn demo_dataset_is_consistent_and_fills_reports() {
    let env = setup("demo", true, false);
    let t = login(&env.app, "owner", "correct-horse");
    assert_eq!(call(&env.app, &t, "db.check", json!({}))["ok"], true, "{}", call(&env.app, &t, "db.check", json!({})));
    assert!(call(&env.app, &t, "catalog.products", json!({})).as_array().unwrap().len() >= 25);
    let daily = call(&env.app, &t, "reports.daily", json!({}));
    assert!(daily.as_array().unwrap().len() >= 10);
    assert!(!call(&env.app, &t, "reports.top_products", json!({})).as_array().unwrap().is_empty());
    let csv = call(&env.app, &t, "reports.export", json!({"kind": "sales"}));
    assert!(csv["csv"].as_str().unwrap().starts_with("receipt_no,created_at"));
    assert!(call(&env.app, &t, "shifts.current", json!({})).is_null());
    assert!(
        !call(&env.app, &login(&env.app, "sam", "tillpoint-demo"), "catalog.search", json!({"q": "croissant"}))
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn setup_runs_once_and_passwords_need_length() {
    let env = setup("once", false, false);
    let again = env.app.call(
        "setup.complete",
        None,
        json!({"store_name": "X", "username": "evil", "display_name": "E", "password": "correct-horse"}),
    );
    assert_eq!(again.unwrap_err().code(), "conflict");
    let dir = temp_dir("short");
    let app = App::open(&dir).unwrap();
    let r = app.call(
        "setup.complete",
        None,
        json!({"store_name": "X", "username": "admin", "display_name": "A", "password": "short"}),
    );
    assert_eq!(r.unwrap_err().code(), "invalid");
    assert_eq!(app.call("app.status", None, json!({})).unwrap()["setup_required"], true);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn app_can_be_shared_across_threads() {
    // The desktop shell keeps one App in Tauri state, which needs Send + Sync.
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<App>();
}

#[test]
fn one_refund_request_cannot_return_the_same_line_twice() {
    let env = setup("dupline", false, false);
    let (t, tea, _) = catalog(&env.app);
    open_shift(&env.app, &t, 10_000);
    let id = call(
        &env.app,
        &t,
        "sales.checkout",
        json!({"lines": [{"variant_id": tea, "qty": 3}], "payments": [{"method": "cash", "amount_cents": 3300}]}),
    )["sale_id"]
        .as_i64()
        .unwrap();
    let line = call(&env.app, &t, "sales.get", json!({"id": id}))["lines"][0]["id"].as_i64().unwrap();
    // Each entry is rounded as if it were the first, so repeated entries would lose or gain cents.
    let twice = json!({"sale_id": id, "lines": [{"sale_line_id": line, "qty": 1}, {"sale_line_id": line, "qty": 1}], "method": "cash", "restock": true});
    assert_eq!(fail(&env.app, &t, "sales.refund", twice), "invalid");
    assert!(call(&env.app, &t, "sales.get", json!({"id": id}))["refunds"].as_array().unwrap().is_empty());
}

#[test]
fn a_cashier_cannot_open_or_reprint_another_users_sale() {
    let env = setup("idor", false, false);
    let (admin, tea, _) = catalog(&env.app);
    call(
        &env.app,
        &admin,
        "users.create",
        json!({"username": "cara", "display_name": "Cara", "role": "cashier", "password": "correct-horse"}),
    );
    let c = login(&env.app, "cara", "correct-horse");
    open_shift(&env.app, &admin, 0);
    let sale =
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": 1100}]});
    let theirs = call(&env.app, &admin, "sales.checkout", sale.clone())["sale_id"].as_i64().unwrap();
    for cmd in ["sales.get", "sales.receipt", "sales.reprint"] {
        assert_eq!(fail(&env.app, &c, cmd, json!({"id": theirs})), "not_found", "{cmd}");
    }
    let own = call(&env.app, &c, "sales.checkout", sale)["sale_id"].as_i64().unwrap();
    for cmd in ["sales.get", "sales.receipt", "sales.reprint"] {
        call(&env.app, &c, cmd, json!({"id": own}));
    }
    // The quote is shown to cashiers, so it must not carry purchase costs.
    let quote = call(&env.app, &c, "sales.quote", json!({"lines": [{"variant_id": tea, "qty": 1}]}));
    assert!(quote["lines"][0].get("cost_cents").is_none());
}

#[test]
fn refunds_count_on_days_without_sales() {
    let env = setup("refday", false, false);
    let (t, tea, _) = catalog(&env.app);
    open_shift(&env.app, &t, 10_000);
    let id = call(
        &env.app,
        &t,
        "sales.checkout",
        json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": 1100}]}),
    )["sale_id"]
        .as_i64()
        .unwrap();
    let line = call(&env.app, &t, "sales.get", json!({"id": id}))["lines"][0]["id"].as_i64().unwrap();
    rusqlite::Connection::open(env.dir.join("tillpoint.db"))
        .unwrap()
        .execute("UPDATE sales SET created_at = datetime(created_at, '-3 days')", [])
        .unwrap();
    call(
        &env.app,
        &t,
        "sales.refund",
        json!({"sale_id": id, "lines": [{"sale_line_id": line, "qty": 1}], "method": "cash", "restock": true}),
    );
    let dashboard = call(&env.app, &t, "reports.dashboard", json!({}));
    assert_eq!(dashboard["today"]["net_cents"], -1100);
    let daily = call(&env.app, &t, "reports.daily", json!({}));
    let net: i64 = daily.as_array().unwrap().iter().map(|d| d["net_cents"].as_i64().unwrap()).sum();
    assert_eq!(net, 0);
}

#[test]
fn oversized_amounts_are_rejected_instead_of_overflowing() {
    let env = setup("huge", false, false);
    let (t, tea, _) = catalog(&env.app);
    open_shift(&env.app, &t, 0);
    let product = |price: i64, stock: i64| json!({"name": "Big", "variants": [{"sku": "BIG", "price_cents": price, "initial_stock": stock}]});
    assert_eq!(fail(&env.app, &t, "catalog.save_product", product(i64::MAX, 0)), "invalid");
    assert_eq!(fail(&env.app, &t, "catalog.save_product", product(100, i64::MAX)), "invalid");
    assert_eq!(
        fail(
            &env.app,
            &t,
            "inventory.adjust",
            json!({"variant_id": tea, "mode": "delta", "quantity": i64::MAX, "reason": "adjustment"})
        ),
        "invalid"
    );
    assert_eq!(
        fail(&env.app, &t, "shifts.cash_move", json!({"kind": "in", "amount_cents": i64::MAX, "reason": "x"})),
        "invalid"
    );
    let pay = json!({"lines": [{"variant_id": tea, "qty": 1}], "payments": [{"method": "cash", "amount_cents": i64::MAX}, {"method": "cash", "amount_cents": i64::MAX}]});
    assert_eq!(fail(&env.app, &t, "sales.checkout", pay), "invalid");
    // The largest price the interface accepts, at the largest quantity, is refused rather than wrapped.
    call(&env.app, &t, "catalog.save_product", product(99_999_999_999, 0));
    let big = call(&env.app, &t, "catalog.lookup", json!({"code": "BIG"}))["variant_id"].as_i64().unwrap();
    assert_eq!(fail(&env.app, &t, "sales.quote", json!({"lines": [{"variant_id": big, "qty": 100_000}]})), "invalid");
    let q = call(
        &env.app,
        &t,
        "sales.quote",
        json!({"lines": [{"variant_id": big, "qty": 1000}], "order_discount": {"kind": "percent", "bp": 5000}}),
    );
    assert_eq!(q["total_cents"], 49_999_999_999_500i64);
}

#[test]
fn backups_are_ordered_by_time_whatever_their_kind() {
    let env = setup("order", false, false);
    let t = login(&env.app, "owner", "correct-horse");
    let dir = env.dir.join("backups");
    for name in ["pre-restore-20000101-000000.db", "manual-20010101-000000.db", "auto-20990101-000000.db"] {
        std::fs::write(dir.join(name), b"").unwrap();
    }
    let list = call(&env.app, &t, "backup.list", json!({}));
    let names: Vec<&str> = list.as_array().unwrap().iter().map(|b| b["name"].as_str().unwrap()).collect();
    assert_eq!(names.first(), Some(&"auto-20990101-000000.db"));
    assert_eq!(names.last(), Some(&"pre-restore-20000101-000000.db"));
}

#[test]
fn a_healthy_database_from_a_newer_version_is_left_alone() {
    let env = setup("newer", false, false);
    let dir = env.dir.clone();
    let db = dir.join("tillpoint.db");
    rusqlite::Connection::open(&db).unwrap().execute_batch("PRAGMA user_version = 99").unwrap();
    assert!(App::open(&dir).is_err());
    let version: i64 =
        rusqlite::Connection::open(&db).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 99);
    assert!(!std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".corrupt-")));
}
