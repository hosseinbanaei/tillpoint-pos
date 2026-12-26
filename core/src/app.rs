use crate::auth::{self, Ctx};
use crate::error::{Error, Result, invalid};
use crate::util::{audit, flag, get_setting, now, set_setting};
use crate::{catalog, db, demo, hardware, inventory, receipt, reports, sales, shifts, sync};
use rusqlite::{Connection, ErrorCode, TransactionBehavior};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use web_time::Instant;

const SESSION_IDLE: Duration = Duration::from_secs(8 * 3600);
const KEEP_AUTO_BACKUPS: usize = 10;

pub struct App {
    conn: Mutex<Connection>,
    sessions: Mutex<HashMap<String, (i64, Instant)>>,
    dir: PathBuf,
    recovery_notice: Option<String>,
    /// Set for an in-memory demo store: backups are kept here because there is no disk.
    snapshots: Option<Mutex<Vec<(String, Connection)>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn arg<T: DeserializeOwned>(v: &Value) -> Result<T> {
    serde_json::from_value(v.clone()).map_err(|e| Error::Invalid(format!("bad request: {e}")))
}

fn out<T: serde::Serialize>(v: T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| Error::Invalid(e.to_string()))
}

fn random_hex(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(std::io::Error::other)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn open_checked(path: &Path) -> Result<Connection> {
    let conn = db::open(path)?;
    let problems = db::check(&conn)?;
    if let Some(p) = problems.first() {
        return Err(Error::Corrupt(format!("database check failed: {p}")));
    }
    Ok(conn)
}

/// Only real damage justifies replacing the file. A busy, unreadable or newer
/// database is healthy data and must stay where it is.
fn is_damaged(e: &Error) -> bool {
    match e {
        Error::Corrupt(_) => true,
        Error::Db(rusqlite::Error::SqliteFailure(f, _)) => {
            matches!(f.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        }
        _ => false,
    }
}

/// The `YYYYmmdd-HHMMSS.db` tail of a backup name.
fn stamp(name: &str) -> &str {
    name.get(name.len().saturating_sub(18)..).unwrap_or(name)
}

/// Newest first, whatever kind of backup it is.
fn backup_files(dir: &Path) -> Vec<(String, std::fs::Metadata)> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".db"))
        .filter_map(|e| Some((e.file_name().to_string_lossy().into_owned(), e.metadata().ok()?)))
        .collect();
    v.sort_by(|a, b| stamp(&b.0).cmp(stamp(&a.0)).then_with(|| b.0.cmp(&a.0)));
    v
}

impl App {
    /// Opens the store in `dir`. An unreadable database is set aside and replaced by the
    /// newest valid backup (or an empty store if there is none); the app reports this.
    pub fn open(dir: &Path) -> Result<App> {
        std::fs::create_dir_all(dir.join("backups"))?;
        let path = dir.join("tillpoint.db");
        let mut notice = None;
        let conn = match open_checked(&path) {
            Ok(c) => c,
            Err(why) if !is_damaged(&why) => return Err(why),
            Err(why) => {
                let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
                let kept = dir.join(format!("tillpoint.db.corrupt-{stamp}"));
                if path.exists() {
                    std::fs::rename(&path, &kept)?;
                }
                for ext in ["-wal", "-shm"] {
                    let side = dir.join(format!("tillpoint.db{ext}"));
                    if side.exists() {
                        // Kept with the damaged file: it may hold the latest transactions.
                        std::fs::rename(side, dir.join(format!("tillpoint.db.corrupt-{stamp}{ext}")))?;
                    }
                }
                let mut restored = None;
                for (name, _) in backup_files(&dir.join("backups")) {
                    if std::fs::copy(dir.join("backups").join(&name), &path).is_ok() && open_checked(&path).is_ok() {
                        restored = Some(name);
                        break;
                    }
                }
                let msg = match &restored {
                    Some(n) => format!(
                        "The database could not be read ({why}). It was restored from backup {n}; the damaged file was kept as {}.",
                        kept.display()
                    ),
                    None => format!(
                        "The database could not be read ({why}) and no backup was available. A new empty store was created; the damaged file was kept as {}.",
                        kept.display()
                    ),
                };
                notice = Some(msg);
                if restored.is_none() && path.exists() {
                    std::fs::remove_file(&path)?;
                }
                open_checked(&path)?
            }
        };
        let app = App {
            conn: Mutex::new(conn),
            sessions: Mutex::new(HashMap::new()),
            dir: dir.to_path_buf(),
            recovery_notice: notice,
            snapshots: None,
        };
        {
            let c = lock(&app.conn);
            if let Some(n) = &app.recovery_notice {
                audit(&c, None, "recovery", "database", None, n)?;
            }
            app.auto_backup(&c).ok();
        }
        Ok(app)
    }

    /// A throwaway store filled with the demo data, for running without a disk (browser demo).
    pub fn demo() -> Result<App> {
        let app = App {
            conn: Mutex::new(db::open_memory()?),
            sessions: Mutex::new(HashMap::new()),
            dir: PathBuf::new(),
            recovery_notice: None,
            snapshots: Some(Mutex::new(Vec::new())),
        };
        app.call(
            "setup.complete",
            None,
            json!({"store_name": "Marigold Cafe", "username": "admin", "display_name": "Alex Admin",
                   "password": demo::DEMO_PASSWORD, "demo": true}),
        )?;
        Ok(app)
    }

    fn backups_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }

    fn make_backup(&self, conn: &Connection, prefix: &str) -> Result<String> {
        let name = format!("{prefix}-{}.db", chrono::Utc::now().format("%Y%m%d-%H%M%S"));
        if let Some(snapshots) = &self.snapshots {
            let mut copy = Connection::open_in_memory()?;
            rusqlite::backup::Backup::new(conn, &mut copy)?.run_to_completion(1024, Duration::ZERO, None)?;
            let mut list = lock(snapshots);
            list.retain(|(n, _)| *n != name);
            list.insert(0, (name.clone(), copy));
            list.truncate(KEEP_AUTO_BACKUPS);
            return Ok(name);
        }
        std::fs::create_dir_all(self.backups_dir())?;
        db::backup_to(conn, &self.backups_dir().join(&name))?;
        Ok(name)
    }

    fn auto_backup(&self, conn: &Connection) -> Result<()> {
        self.make_backup(conn, "auto")?;
        let autos: Vec<_> =
            backup_files(&self.backups_dir()).into_iter().filter(|(n, _)| n.starts_with("auto-")).collect();
        for (name, _) in autos.into_iter().skip(KEEP_AUTO_BACKUPS) {
            std::fs::remove_file(self.backups_dir().join(name)).ok();
        }
        Ok(())
    }

    fn authenticate(&self, conn: &Connection, token: Option<&str>) -> Result<Ctx> {
        let token = token.ok_or(Error::Unauthenticated)?;
        let mut sessions = lock(&self.sessions);
        let user_id = match sessions.get_mut(token) {
            Some((uid, seen)) if seen.elapsed() < SESSION_IDLE => {
                *seen = Instant::now();
                *uid
            }
            _ => {
                sessions.remove(token);
                return Err(Error::Unauthenticated);
            }
        };
        drop(sessions);
        auth::load_ctx(conn, user_id).inspect_err(|_| {
            lock(&self.sessions).remove(token);
        })
    }

    /// Single entry point for every UI action.
    pub fn call(&self, cmd: &str, token: Option<&str>, args: Value) -> Result<Value> {
        let mut conn = lock(&self.conn);
        match cmd {
            "app.status" => return self.status(&conn),
            "setup.complete" => return self.setup(&mut conn, &args),
            "auth.login" => {
                let (u, p) = (args["username"].as_str().unwrap_or(""), args["password"].as_str().unwrap_or(""));
                let ctx = auth::login(&conn, u, p)?;
                let token = random_hex(32)?;
                lock(&self.sessions).insert(token.clone(), (ctx.user_id, Instant::now()));
                return Ok(json!({"token": token, "user": ctx}));
            }
            _ => {}
        }
        let ctx = self.authenticate(&conn, token)?;
        if let Some(perm) = required_permission(cmd)? {
            ctx.require(perm)?;
        }
        match cmd {
            "auth.logout" => {
                if let Some(t) = token {
                    lock(&self.sessions).remove(t);
                }
                return Ok(Value::Null);
            }
            "backup.restore" => return self.restore(&mut conn, &ctx, &args),
            // VACUUM INTO cannot run inside a transaction.
            "backup.create" => {
                let name = self.make_backup(&conn, "manual")?;
                audit(&conn, Some(&ctx), "backup.create", "database", None, &name)?;
                return Ok(json!({"name": name}));
            }
            _ => {}
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = self.handle(&tx, &ctx, cmd, &args)?;
        tx.commit()?;
        // Hardware work happens after the sale is safely stored; a printer fault never undoes a sale.
        match cmd {
            "sales.checkout" => {
                let id = result["sale_id"].as_i64().unwrap_or(0);
                let text = self.receipt_text(&conn, id, false)?;
                let cash = result["cash"].as_bool().unwrap_or(false);
                let want_print = args["print"].as_bool().unwrap_or(true);
                let kick = cash && flag(&conn, "open_drawer_on_cash")?;
                let printed = if want_print {
                    hardware::print_receipt(&conn, "receipt", &text, kick)
                } else if kick {
                    hardware::open_drawer(&conn)
                } else {
                    Ok(())
                };
                Ok(json!({"sale_id": id, "receipt": text, "print_error": printed.err().map(|e| e.to_string())}))
            }
            "shifts.close" => {
                self.auto_backup(&conn).ok();
                Ok(result)
            }
            _ => Ok(result),
        }
    }

    fn receipt_text(&self, conn: &Connection, sale_id: i64, duplicate: bool) -> Result<String> {
        let sale = sales::get(conn, sale_id)?;
        let store = receipt::Store {
            name: get_setting(conn, "store_name")?,
            address: get_setting(conn, "store_address")?,
            footer: get_setting(conn, "receipt_footer")?,
            symbol: get_setting(conn, "currency_symbol")?,
            width: get_setting(conn, "printer_width")?.parse().unwrap_or(42),
        };
        Ok(receipt::render(&sale, &store, duplicate))
    }

    fn status(&self, conn: &Connection) -> Result<Value> {
        let users: i64 = conn.query_row("SELECT count(*) FROM users", [], |r| r.get(0))?;
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "setup_required": users == 0,
            "schema_version": db::schema_version(conn)?,
            "store_name": get_setting(conn, "store_name")?,
            "demo": flag(conn, "demo_loaded")?,
            "recovery_notice": self.recovery_notice,
        }))
    }

    fn setup(&self, conn: &mut Connection, a: &Value) -> Result<Value> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let users: i64 = tx.query_row("SELECT count(*) FROM users", [], |r| r.get(0))?;
        if users > 0 {
            return Err(Error::Conflict("setup has already been completed".into()));
        }
        let s = |k: &str| a[k].as_str().unwrap_or("").trim().to_string();
        set_setting(&tx, "store_name", &crate::util::require_text(&s("store_name"), "store name", 60)?)?;
        let (currency, symbol) = (s("currency"), s("currency_symbol"));
        if !currency.is_empty() {
            set_setting(&tx, "currency", &currency.chars().take(3).collect::<String>().to_uppercase())?;
            set_setting(&tx, "currency_symbol", &symbol.chars().take(3).collect::<String>())?;
        }
        set_setting(
            &tx,
            "prices_include_tax",
            if a["prices_include_tax"].as_bool().unwrap_or(false) { "1" } else { "0" },
        )?;
        set_setting(&tx, "device_id", &random_hex(8)?)?;
        let id = auth::create_user(
            &tx,
            None,
            &auth::NewUser {
                username: s("username"),
                display_name: s("display_name"),
                role: "admin".into(),
                password: a["password"].as_str().unwrap_or("").into(),
            },
        )?;
        let admin = auth::load_ctx(&tx, id)?;
        if a["demo"].as_bool().unwrap_or(false) {
            demo::seed(&tx, &admin)?;
        } else {
            catalog::save_tax(
                &tx,
                &admin,
                &catalog::TaxIn { id: None, name: "No tax".into(), rate_bp: 0, active: None },
            )?;
        }
        set_setting(&tx, "setup_done", "1")?;
        audit(&tx, Some(&admin), "setup.complete", "store", None, "")?;
        tx.commit()?;
        Ok(json!({"ok": true}))
    }

    fn restore(&self, conn: &mut Connection, ctx: &Ctx, a: &Value) -> Result<Value> {
        let name = a["name"].as_str().unwrap_or("");
        if name.contains(['/', '\\']) || !name.ends_with(".db") {
            return invalid("invalid backup name");
        }
        let missing = || Error::NotFound("backup not found".into());
        let safety = match &self.snapshots {
            Some(snapshots) => {
                // Taken out first: making the safety copy may push the oldest snapshot off the list.
                let (name, source) = {
                    let mut list = lock(snapshots);
                    let at = list.iter().position(|(n, _)| n == name).ok_or_else(missing)?;
                    list.remove(at)
                };
                let safety = self.make_backup(conn, "pre-restore")?;
                rusqlite::backup::Backup::new(&source, conn)?.run_to_completion(1024, Duration::ZERO, None)?;
                lock(snapshots).push((name, source));
                safety
            }
            None => {
                let src = self.backups_dir().join(name);
                if !src.exists() {
                    return Err(missing());
                }
                let safety = self.make_backup(conn, "pre-restore")?;
                db::restore_from(conn, &src)?;
                safety
            }
        };
        lock(&self.sessions).clear();
        audit(
            conn,
            Some(ctx),
            "backup.restore",
            "database",
            None,
            &format!("{name} (previous state saved as {safety})"),
        )
        .ok();
        Ok(json!({"restored": name, "previous_state": safety, "sign_in_again": true}))
    }

    fn handle(&self, c: &Connection, ctx: &Ctx, cmd: &str, a: &Value) -> Result<Value> {
        match cmd {
            "auth.me" => out(ctx),
            "auth.change_password" => {
                auth::change_password(c, ctx, a["current"].as_str().unwrap_or(""), a["new"].as_str().unwrap_or(""))?;
                Ok(Value::Null)
            }
            "users.list" => auth::list_users(c),
            "users.create" => Ok(json!({"id": auth::create_user(c, Some(ctx), &arg(a)?)?})),
            "users.update" => {
                auth::update_user(c, ctx, &arg(a)?)?;
                Ok(Value::Null)
            }
            "roles.list" => {
                let rows = catalog::query(
                    c,
                    "SELECT role, permission FROM role_permissions ORDER BY role, permission",
                    &[],
                    &["role", "permission"],
                )?;
                Ok(Value::Array(rows))
            }
            "audit.list" => out(catalog::query(
                c,
                "SELECT id, created_at, username, action, entity, entity_id, detail FROM audit_log ORDER BY id DESC LIMIT ?",
                &[&a["limit"].as_i64().unwrap_or(200).clamp(1, 1000)],
                &["id", "created_at", "username", "action", "entity", "entity_id", "detail"],
            )?),

            "catalog.categories" => out(catalog::categories(c)?),
            "catalog.taxes" => out(catalog::taxes(c)?),
            "catalog.suppliers" => out(catalog::suppliers(c)?),
            "catalog.products" => out(catalog::products(c, a["q"].as_str().unwrap_or(""))?),
            "catalog.search" => out(catalog::search(
                c,
                a["q"].as_str().unwrap_or(""),
                a["category_id"].as_i64(),
                a["limit"].as_i64().unwrap_or(60),
            )?),
            "catalog.lookup" => catalog::lookup(c, a["code"].as_str().unwrap_or("")),
            "catalog.save_category" => Ok(json!({"id": catalog::save_category(c, ctx, &arg(a)?)?})),
            "catalog.save_tax" => Ok(json!({"id": catalog::save_tax(c, ctx, &arg(a)?)?})),
            "catalog.save_supplier" => Ok(json!({"id": catalog::save_supplier(c, ctx, &arg(a)?)?})),
            "catalog.save_product" => Ok(json!({"id": catalog::save_product(c, ctx, &arg(a)?)?})),

            "inventory.stock" => {
                out(inventory::stock_list(c, a["q"].as_str().unwrap_or(""), a["low_only"].as_bool().unwrap_or(false))?)
            }
            "inventory.movements" => {
                out(inventory::movements(c, a["variant_id"].as_i64(), a["limit"].as_i64().unwrap_or(200))?)
            }
            "inventory.adjust" => Ok(json!({"balance": inventory::adjust(c, ctx, &arg(a)?)?})),
            "purchasing.list" => out(inventory::list_pos(c)?),
            "purchasing.create" => Ok(json!({"id": inventory::create_po(c, ctx, &arg(a)?)?})),
            "purchasing.receive" => {
                inventory::receive_po(c, ctx, &arg(a)?)?;
                Ok(Value::Null)
            }
            "purchasing.cancel" => {
                inventory::cancel_po(c, ctx, a["id"].as_i64().unwrap_or(0))?;
                Ok(Value::Null)
            }

            "sales.quote" => out(sales::quote(c, &arg(a)?)?),
            "sales.checkout" => {
                let input: sales::CheckoutIn = arg(a)?;
                let cash = input.payments.iter().any(|p| p.method == "cash");
                Ok(json!({"sale_id": sales::checkout(c, ctx, &input)?, "cash": cash}))
            }
            "sales.list" => out(sales::list(c, ctx, &arg(a)?)?),
            "sales.get" | "sales.receipt" | "sales.reprint" => {
                let id = a["id"].as_i64().unwrap_or(0);
                sales::ensure_visible(c, ctx, id)?;
                match cmd {
                    "sales.get" => return out(sales::get(c, id)?),
                    "sales.receipt" => return Ok(json!({"text": self.receipt_text(c, id, true)?})),
                    _ => {}
                }
                let text = self.receipt_text(c, id, true)?;
                audit(c, Some(ctx), "receipt.reprint", "sale", Some(id), "")?;
                // Printed inside the transaction only to keep the audit entry paired with the action.
                hardware::print_receipt(c, "receipt", &text, false)?;
                Ok(json!({"text": text}))
            }
            "sales.refund" => Ok(json!({"id": sales::refund(c, ctx, &arg(a)?)?})),
            "held.list" => out(catalog::query(
                c,
                "SELECT id, label, payload, created_at FROM held_carts WHERE user_id = ? ORDER BY id",
                &[&ctx.user_id],
                &["id", "label", "payload", "created_at"],
            )?),
            "held.save" => {
                let payload = a["payload"].to_string();
                if payload.len() > 100_000 {
                    return invalid("cart is too large to park");
                }
                c.execute(
                    "INSERT INTO held_carts(user_id, label, payload, created_at) VALUES (?,?,?,?)",
                    rusqlite::params![
                        ctx.user_id,
                        a["label"].as_str().unwrap_or("").chars().take(40).collect::<String>(),
                        payload,
                        now()
                    ],
                )?;
                Ok(json!({"id": c.last_insert_rowid()}))
            }
            "held.delete" => {
                c.execute(
                    "DELETE FROM held_carts WHERE id = ? AND user_id = ?",
                    rusqlite::params![a["id"].as_i64().unwrap_or(0), ctx.user_id],
                )?;
                Ok(Value::Null)
            }
            "draft.save" => {
                let payload = a["payload"].to_string();
                if payload.len() > 100_000 {
                    return invalid("cart is too large");
                }
                set_setting(c, &format!("draft_cart_{}", ctx.user_id), &payload)?;
                Ok(Value::Null)
            }
            "draft.get" => {
                Ok(serde_json::from_str(&get_setting(c, &format!("draft_cart_{}", ctx.user_id))?)
                    .unwrap_or(Value::Null))
            }

            "shifts.current" => shifts::current(c),
            "shifts.open" => Ok(json!({"id": shifts::open(c, ctx, a["opening_cents"].as_i64().unwrap_or(-1))?})),
            "shifts.close" => Ok(
                json!({"id": shifts::close(c, ctx, a["counted_cents"].as_i64().unwrap_or(-1), a["note"].as_str().unwrap_or(""))?}),
            ),
            "shifts.cash_move" => Ok(
                json!({"id": shifts::cash_move(c, ctx, a["kind"].as_str().unwrap_or(""), a["amount_cents"].as_i64().unwrap_or(0), a["reason"].as_str().unwrap_or(""))?}),
            ),
            "shifts.list" => out(shifts::list(c, a["limit"].as_i64().unwrap_or(60))?),
            "shifts.report" => shifts::report(c, a["id"].as_i64().unwrap_or(0)),

            "reports.dashboard" => reports::dashboard(c),
            "reports.daily" => out(reports::daily(c, &arg(a)?)?),
            "reports.top_products" => out(reports::top_products(c, &arg(a)?, a["limit"].as_i64().unwrap_or(10))?),
            "reports.payments" => out(reports::payments(c, &arg(a)?)?),
            "reports.inventory" => reports::inventory(c),
            "reports.export" => {
                let kind = a["kind"].as_str().unwrap_or("");
                let csv = reports::to_csv(&reports::export_rows(c, kind, &arg(a)?)?);
                let name = format!("{kind}-{}.csv", chrono::Local::now().format("%Y%m%d-%H%M%S"));
                let path = self.dir.join("exports").join(&name);
                if self.snapshots.is_none() {
                    std::fs::create_dir_all(self.dir.join("exports"))?;
                    std::fs::write(&path, &csv)?;
                }
                audit(c, Some(ctx), "report.export", "report", None, &name)?;
                Ok(json!({"name": name, "path": path.display().to_string(), "csv": csv}))
            }

            "settings.get" => {
                let rows = catalog::query(
                    c,
                    "SELECT key, value FROM settings WHERE key NOT LIKE 'draft_cart_%' AND key NOT IN ('receipt_seq')",
                    &[],
                    &["key", "value"],
                )?;
                Ok(Value::Object(
                    rows.into_iter()
                        .map(|r| (r["key"].as_str().unwrap_or("").to_string(), r["value"].clone()))
                        .collect(),
                ))
            }
            "settings.set" => {
                let map = a.as_object().ok_or_else(|| Error::Invalid("expected an object".into()))?;
                for (k, v) in map {
                    let v = v.as_str().unwrap_or("").trim();
                    validate_setting(k, v)?;
                    set_setting(c, k, v)?;
                }
                audit(
                    c,
                    Some(ctx),
                    "settings.update",
                    "settings",
                    None,
                    &map.keys().cloned().collect::<Vec<_>>().join(","),
                )?;
                Ok(Value::Null)
            }

            "hardware.status" => Ok(json!({"printer": hardware::Printer::from_settings(c)?.status(), "scanner": {
                "mode": "keyboard", "detail": "Scanners that type like a keyboard work with no setup. Use simulated scans to demo without a scanner."}})),
            "hardware.test_print" => {
                hardware::print_receipt(
                    c,
                    "test",
                    &format!("{}\nPrinter test OK\n{}\n", get_setting(c, "store_name")?, now()),
                    false,
                )?;
                Ok(Value::Null)
            }
            "hardware.open_drawer" => {
                hardware::open_drawer(c)?;
                audit(c, Some(ctx), "drawer.open", "drawer", None, "manual")?;
                Ok(Value::Null)
            }
            "hardware.simulated_prints" => out(catalog::query(
                c,
                "SELECT id, kind, content, created_at FROM simulated_prints ORDER BY id DESC LIMIT 20",
                &[],
                &["id", "kind", "content", "created_at"],
            )?),

            "backup.list" => Ok(Value::Array(match &self.snapshots {
                Some(snapshots) => {
                    let bytes: i64 = c.query_row(
                        "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
                        [],
                        |r| r.get(0),
                    )?;
                    lock(snapshots).iter().map(|(n, _)| json!({"name": n, "bytes": bytes})).collect()
                }
                None => backup_files(&self.backups_dir())
                    .into_iter()
                    .map(|(n, m)| json!({"name": n, "bytes": m.len()}))
                    .collect(),
            })),
            "db.check" => {
                let mut problems = db::check(c)?;
                problems.extend(inventory::verify_stock(c)?);
                Ok(json!({"ok": problems.is_empty(), "problems": problems}))
            }

            "sync.status" => sync::status(c),
            "sync.pending" => sync::pending(c, a["limit"].as_i64().unwrap_or(100)),
            "sync.ack" => Ok(json!({"acknowledged": sync::ack(c, &arg::<Vec<i64>>(&a["seqs"])?)?})),
            _ => Err(Error::NotFound(format!("unknown command {cmd}"))),
        }
    }
}

/// `None` = any signed-in user.
fn required_permission(cmd: &str) -> Result<Option<&'static str>> {
    Ok(match cmd {
        "auth.logout"
        | "auth.me"
        | "auth.change_password"
        | "catalog.categories"
        | "catalog.taxes"
        | "settings.get"
        | "hardware.status" => None,
        "users.list" | "users.create" | "users.update" | "roles.list" => Some("users.manage"),
        "audit.list" => Some("audit.view"),
        "catalog.products"
        | "catalog.save_category"
        | "catalog.save_tax"
        | "catalog.save_product"
        | "catalog.save_supplier" => Some("catalog.manage"),
        "catalog.suppliers" | "inventory.stock" | "inventory.movements" | "purchasing.list" => Some("inventory.view"),
        "inventory.adjust" => Some("inventory.adjust"),
        "purchasing.create" | "purchasing.receive" | "purchasing.cancel" => Some("purchasing.manage"),
        "catalog.search"
        | "catalog.lookup"
        | "sales.quote"
        | "sales.checkout"
        | "sales.list"
        | "sales.get"
        | "sales.receipt"
        | "sales.reprint"
        | "held.list"
        | "held.save"
        | "held.delete"
        | "draft.save"
        | "draft.get"
        | "hardware.test_print"
        | "hardware.open_drawer"
        | "hardware.simulated_prints" => Some("sell"),
        "sales.refund" => Some("refund"),
        "shifts.current" | "shifts.open" | "shifts.close" | "shifts.cash_move" => Some("shift.operate"),
        "shifts.list" | "shifts.report" => Some("shift.view_all"),
        "reports.dashboard"
        | "reports.daily"
        | "reports.top_products"
        | "reports.payments"
        | "reports.inventory"
        | "reports.export" => Some("reports.view"),
        "settings.set" | "sync.status" | "sync.pending" | "sync.ack" => Some("settings.manage"),
        "backup.create" | "backup.list" | "backup.restore" | "db.check" => Some("backup.manage"),
        _ => return Err(Error::NotFound(format!("unknown command {cmd}"))),
    })
}

fn validate_setting(key: &str, v: &str) -> Result<()> {
    let bool_ok = || if v == "0" || v == "1" { Ok(()) } else { invalid(format!("{key} must be 0 or 1")) };
    let range = |lo: i64, hi: i64| match v.parse::<i64>() {
        Ok(n) if (lo..=hi).contains(&n) => Ok(()),
        _ => invalid(format!("{key} must be a number from {lo} to {hi}")),
    };
    match key {
        "store_name" => crate::util::require_text(v, "store name", 60).map(|_| ()),
        "store_address" | "receipt_footer" => {
            if v.len() <= 200 {
                Ok(())
            } else {
                invalid(format!("{key} is too long"))
            }
        }
        "currency" | "currency_symbol" => {
            if (1..=3).contains(&v.chars().count()) {
                Ok(())
            } else {
                invalid(format!("{key} must be 1-3 characters"))
            }
        }
        "prices_include_tax" | "allow_negative_stock" | "open_drawer_on_cash" => bool_ok(),
        "cashier_max_discount_pct" => range(0, 100),
        "printer_width" => range(24, 64),
        "printer_kind" => {
            if ["simulated", "device", "network"].contains(&v) {
                Ok(())
            } else {
                invalid("printer kind must be simulated, device or network")
            }
        }
        "printer_target" | "sync_endpoint" => {
            if v.len() <= 200 {
                Ok(())
            } else {
                invalid(format!("{key} is too long"))
            }
        }
        _ => invalid(format!("setting {key} cannot be changed")),
    }
}
