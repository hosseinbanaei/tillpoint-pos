use crate::auth::Ctx;
use crate::catalog::query;
use crate::error::{Error, Result, invalid};
use crate::util::{MAX_TOTAL_CENTS, audit, now, outbox, require_at_most};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

pub fn open_shift_id(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn.query_row("SELECT id FROM shifts WHERE status = 'open'", [], |r| r.get(0)).optional()?)
}

#[derive(Debug, Serialize)]
pub struct Totals {
    pub opening_cents: i64,
    pub sales_count: i64,
    pub sales_cents: i64,
    pub cash_sales_cents: i64,
    pub card_sales_cents: i64,
    pub other_sales_cents: i64,
    pub cash_in_cents: i64,
    pub cash_out_cents: i64,
    pub refunds_cents: i64,
    pub cash_refunds_cents: i64,
    pub expected_cash_cents: i64,
}

pub fn totals(conn: &Connection, shift_id: i64) -> Result<Totals> {
    let sum = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [shift_id], |r| r.get(0))?) };
    let method = |m: &str| {
        sum(&format!(
            "SELECT COALESCE(SUM(p.amount_cents),0) FROM payments p JOIN sales s ON s.id = p.sale_id WHERE s.shift_id = ?1 AND p.method = '{m}'"
        ))
    };
    let opening = sum("SELECT opening_cents FROM shifts WHERE id = ?1")?;
    let cash = method("cash")?;
    let cash_in = sum("SELECT COALESCE(SUM(amount_cents),0) FROM cash_movements WHERE shift_id = ?1 AND kind = 'in'")?;
    let cash_out =
        sum("SELECT COALESCE(SUM(amount_cents),0) FROM cash_movements WHERE shift_id = ?1 AND kind = 'out'")?;
    let cash_refunds =
        sum("SELECT COALESCE(SUM(refund_cents),0) FROM returns WHERE shift_id = ?1 AND method = 'cash'")?;
    Ok(Totals {
        opening_cents: opening,
        sales_count: sum("SELECT count(*) FROM sales WHERE shift_id = ?1")?,
        sales_cents: sum("SELECT COALESCE(SUM(total_cents),0) FROM sales WHERE shift_id = ?1")?,
        cash_sales_cents: cash,
        card_sales_cents: method("card")?,
        other_sales_cents: method("other")?,
        cash_in_cents: cash_in,
        cash_out_cents: cash_out,
        refunds_cents: sum("SELECT COALESCE(SUM(refund_cents),0) FROM returns WHERE shift_id = ?1")?,
        cash_refunds_cents: cash_refunds,
        expected_cash_cents: opening + cash + cash_in - cash_out - cash_refunds,
    })
}

pub fn open(conn: &Connection, ctx: &Ctx, opening_cents: i64) -> Result<i64> {
    if opening_cents < 0 {
        return invalid("opening balance cannot be negative");
    }
    require_at_most(opening_cents, MAX_TOTAL_CENTS, "opening balance")?;
    if open_shift_id(conn)?.is_some() {
        return Err(Error::Conflict("a shift is already open".into()));
    }
    conn.execute(
        "INSERT INTO shifts(user_id, opened_at, opening_cents) VALUES (?,?,?)",
        params![ctx.user_id, now(), opening_cents],
    )?;
    let id = conn.last_insert_rowid();
    outbox(conn, "shift", id, "upsert")?;
    audit(conn, Some(ctx), "shift.open", "shift", Some(id), &format!("float {opening_cents}"))?;
    Ok(id)
}

pub fn cash_move(conn: &Connection, ctx: &Ctx, kind: &str, amount_cents: i64, reason: &str) -> Result<i64> {
    if !["in", "out"].contains(&kind) || amount_cents <= 0 {
        return invalid("choose in or out with a positive amount");
    }
    require_at_most(amount_cents, MAX_TOTAL_CENTS, "amount")?;
    let reason = crate::util::require_text(reason, "reason", 120)?;
    let shift = open_shift_id(conn)?.ok_or_else(|| Error::Conflict("no open shift".into()))?;
    if kind == "out" && totals(conn, shift)?.expected_cash_cents < amount_cents {
        return invalid("the drawer does not hold that much cash");
    }
    conn.execute(
        "INSERT INTO cash_movements(shift_id, kind, amount_cents, reason, user_id, created_at) VALUES (?,?,?,?,?,?)",
        params![shift, kind, amount_cents, reason, ctx.user_id, now()],
    )?;
    let id = conn.last_insert_rowid();
    outbox(conn, "cash_movement", id, "upsert")?;
    audit(conn, Some(ctx), "cash.move", "shift", Some(shift), &format!("{kind} {amount_cents}: {reason}"))?;
    Ok(id)
}

/// Closes the open shift. A non-zero difference needs an explanation in `note`.
pub fn close(conn: &Connection, ctx: &Ctx, counted_cents: i64, note: &str) -> Result<i64> {
    if counted_cents < 0 {
        return invalid("counted cash cannot be negative");
    }
    require_at_most(counted_cents, MAX_TOTAL_CENTS, "counted cash")?;
    let id = open_shift_id(conn)?.ok_or_else(|| Error::Conflict("no open shift".into()))?;
    let expected = totals(conn, id)?.expected_cash_cents;
    let diff = counted_cents - expected;
    if diff != 0 && note.trim().is_empty() {
        return invalid("the count differs from the expected cash: add a note explaining the difference");
    }
    conn.execute(
        "UPDATE shifts SET status = 'closed', closed_at = ?, closed_by = ?, counted_cents = ?, expected_cents = ?, difference_cents = ?, note = ? WHERE id = ?",
        params![now(), ctx.user_id, counted_cents, expected, diff, note.trim(), id],
    )?;
    outbox(conn, "shift", id, "upsert")?;
    audit(
        conn,
        Some(ctx),
        "shift.close",
        "shift",
        Some(id),
        &format!("expected {expected} counted {counted_cents} diff {diff}"),
    )?;
    Ok(id)
}

const SHIFT_COLS: &[&str] = &[
    "id",
    "status",
    "opened_at",
    "closed_at",
    "opening_cents",
    "counted_cents",
    "expected_cents",
    "difference_cents",
    "note",
    "opened_by",
    "closed_by",
];
const SHIFT_SQL: &str = "SELECT s.id, s.status, s.opened_at, s.closed_at, s.opening_cents, s.counted_cents, s.expected_cents, s.difference_cents, s.note,
  u.display_name, c.display_name FROM shifts s JOIN users u ON u.id = s.user_id LEFT JOIN users c ON c.id = s.closed_by";

pub fn current(conn: &Connection) -> Result<Value> {
    match open_shift_id(conn)? {
        None => Ok(Value::Null),
        Some(id) => report(conn, id),
    }
}

pub fn report(conn: &Connection, id: i64) -> Result<Value> {
    let mut rows = query(conn, &format!("{SHIFT_SQL} WHERE s.id = ?"), &[&id], SHIFT_COLS)?;
    let mut shift = rows.pop().ok_or_else(|| Error::NotFound("shift not found".into()))?;
    shift["totals"] = serde_json::to_value(totals(conn, id)?).unwrap_or(Value::Null);
    shift["movements"] = json!(query(
        conn,
        "SELECT m.id, m.created_at, m.kind, m.amount_cents, m.reason, u.display_name FROM cash_movements m JOIN users u ON u.id = m.user_id WHERE m.shift_id = ? ORDER BY m.id",
        &[&id],
        &["id", "created_at", "kind", "amount_cents", "reason", "user"],
    )?);
    Ok(shift)
}

pub fn list(conn: &Connection, limit: i64) -> Result<Vec<Value>> {
    query(conn, &format!("{SHIFT_SQL} ORDER BY s.id DESC LIMIT ?"), &[&limit.clamp(1, 500)], SHIFT_COLS)
}
