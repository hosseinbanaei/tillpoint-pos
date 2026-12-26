use crate::auth::Ctx;
use crate::catalog::query;
use crate::error::{Error, Result, invalid};
use crate::util::{MAX_PRICE_CENTS, MAX_STOCK, audit, flag, now, outbox, require_at_most};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

/// The only place stock changes. Records the movement and keeps `variants.stock`
/// equal to the sum of movements.
#[allow(clippy::too_many_arguments)]
pub fn apply_movement(
    conn: &Connection,
    user_id: Option<i64>,
    variant_id: i64,
    delta: i64,
    reason: &str,
    reference: Option<(&str, i64)>,
    note: &str,
    allow_negative: bool,
) -> Result<i64> {
    if delta == 0 {
        return invalid("quantity change cannot be zero");
    }
    if delta.unsigned_abs() > MAX_STOCK as u64 {
        return invalid("quantity is too large");
    }
    let (stock, name): (i64, String) = conn
        .query_row(
            "SELECT v.stock, p.name || CASE WHEN v.label = '' THEN '' ELSE ' - ' || v.label END FROM variants v JOIN products p ON p.id = v.product_id WHERE v.id = ?",
            [variant_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| Error::NotFound(format!("variant {variant_id} not found")))?;
    let balance = stock + delta;
    if balance < 0 && !allow_negative {
        return Err(Error::Conflict(format!("not enough stock for {name}: {stock} on hand")));
    }
    conn.execute("UPDATE variants SET stock = ? WHERE id = ?", params![balance, variant_id])?;
    conn.execute(
        "INSERT INTO stock_movements(variant_id, delta, balance_after, reason, ref_type, ref_id, note, user_id, created_at) VALUES (?,?,?,?,?,?,?,?,?)",
        params![variant_id, delta, balance, reason, reference.map(|r| r.0), reference.map(|r| r.1), note, user_id, now()],
    )?;
    outbox(conn, "stock_movement", conn.last_insert_rowid(), "upsert")?;
    Ok(balance)
}

#[derive(Deserialize)]
pub struct Adjust {
    pub variant_id: i64,
    /// "delta" adds or removes units; "count" sets the on-hand quantity.
    pub mode: String,
    pub quantity: i64,
    pub reason: String,
    #[serde(default)]
    pub note: String,
}

pub fn adjust(conn: &Connection, ctx: &Ctx, a: &Adjust) -> Result<i64> {
    if !["adjustment", "damage", "correction"].contains(&a.reason.as_str()) {
        return invalid("reason must be adjustment, damage or correction");
    }
    let delta = match a.mode.as_str() {
        "delta" => a.quantity,
        "count" => {
            if a.quantity < 0 {
                return invalid("counted quantity cannot be negative");
            }
            let stock: i64 = conn.query_row("SELECT stock FROM variants WHERE id = ?", [a.variant_id], |r| r.get(0))?;
            a.quantity.saturating_sub(stock)
        }
        _ => return invalid("mode must be delta or count"),
    };
    if delta == 0 {
        return invalid("stock already matches the count");
    }
    let balance = apply_movement(
        conn,
        Some(ctx.user_id),
        a.variant_id,
        delta,
        &a.reason,
        None,
        a.note.trim(),
        flag(conn, "allow_negative_stock")?,
    )?;
    audit(
        conn,
        Some(ctx),
        "stock.adjust",
        "variant",
        Some(a.variant_id),
        &format!("{delta:+} ({}) -> {balance}", a.reason),
    )?;
    Ok(balance)
}

pub fn stock_list(conn: &Connection, q: &str, low_only: bool) -> Result<Vec<Value>> {
    let pattern = crate::catalog::like(q.trim());
    let sql = format!(
        "SELECT v.id, p.name, v.label, v.sku, COALESCE(c.name,''), v.stock, v.reorder_level, v.cost_cents, v.price_cents,
           CASE WHEN v.stock <= v.reorder_level THEN 1 ELSE 0 END
         FROM variants v JOIN products p ON p.id = v.product_id LEFT JOIN categories c ON c.id = p.category_id
         WHERE v.active = 1 AND p.active = 1 AND (p.name LIKE ?1 ESCAPE '\\' OR v.sku LIKE ?1 ESCAPE '\\') {}
         ORDER BY (v.stock <= v.reorder_level) DESC, p.name LIMIT 1000",
        if low_only { "AND v.stock <= v.reorder_level" } else { "" }
    );
    query(
        conn,
        &sql,
        &[&pattern],
        &[
            "variant_id",
            "name",
            "label",
            "sku",
            "category",
            "stock",
            "reorder_level",
            "cost_cents",
            "price_cents",
            "low",
        ],
    )
}

pub fn movements(conn: &Connection, variant_id: Option<i64>, limit: i64) -> Result<Vec<Value>> {
    query(
        conn,
        "SELECT m.id, m.created_at, p.name, v.label, v.sku, m.delta, m.balance_after, m.reason, m.note, COALESCE(u.username,'')
         FROM stock_movements m JOIN variants v ON v.id = m.variant_id JOIN products p ON p.id = v.product_id LEFT JOIN users u ON u.id = m.user_id
         WHERE (?1 IS NULL OR m.variant_id = ?1) ORDER BY m.id DESC LIMIT ?2",
        &[&variant_id, &limit.clamp(1, 1000)],
        &["id", "created_at", "name", "label", "sku", "delta", "balance_after", "reason", "note", "user"],
    )
}

/// Differences between cached stock and the movement ledger (empty = consistent).
pub fn verify_stock(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT v.id, v.stock, COALESCE((SELECT SUM(delta) FROM stock_movements WHERE variant_id = v.id), 0) FROM variants v
         WHERE v.stock <> COALESCE((SELECT SUM(delta) FROM stock_movements WHERE variant_id = v.id), 0)",
    )?;
    let out = stmt
        .query_map([], |r| {
            Ok(format!(
                "variant {} stock {} but movements sum to {}",
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        })?
        .collect::<std::result::Result<_, _>>()?;
    Ok(out)
}

#[derive(Deserialize)]
pub struct PoLineIn {
    pub variant_id: i64,
    pub qty: i64,
    pub unit_cost_cents: i64,
}

#[derive(Deserialize)]
pub struct PoIn {
    pub supplier_id: i64,
    #[serde(default)]
    pub note: String,
    pub lines: Vec<PoLineIn>,
}

pub fn create_po(conn: &Connection, ctx: &Ctx, po: &PoIn) -> Result<i64> {
    if po.lines.is_empty() {
        return invalid("a purchase order needs at least one line");
    }
    conn.execute(
        "INSERT INTO purchase_orders(supplier_id, note, created_by, created_at) VALUES (?,?,?,?)",
        params![po.supplier_id, po.note.trim(), ctx.user_id, now()],
    )?;
    let id = conn.last_insert_rowid();
    for l in &po.lines {
        if l.qty <= 0 || l.unit_cost_cents < 0 {
            return invalid("quantity must be positive and cost cannot be negative");
        }
        require_at_most(l.qty, MAX_STOCK, "quantity")?;
        require_at_most(l.unit_cost_cents, MAX_PRICE_CENTS, "cost")?;
        conn.execute(
            "INSERT INTO purchase_order_lines(po_id, variant_id, qty, unit_cost_cents) VALUES (?,?,?,?)",
            params![id, l.variant_id, l.qty, l.unit_cost_cents],
        )?;
    }
    outbox(conn, "purchase_order", id, "upsert")?;
    audit(conn, Some(ctx), "po.create", "purchase_order", Some(id), "")?;
    Ok(id)
}

pub fn list_pos(conn: &Connection) -> Result<Vec<Value>> {
    let mut pos = query(
        conn,
        "SELECT o.id, o.status, o.created_at, o.received_at, o.note, s.name,
           (SELECT SUM(qty * unit_cost_cents) FROM purchase_order_lines WHERE po_id = o.id)
         FROM purchase_orders o JOIN suppliers s ON s.id = o.supplier_id ORDER BY o.id DESC LIMIT 200",
        &[],
        &["id", "status", "created_at", "received_at", "note", "supplier", "total_cents"],
    )?;
    for po in pos.iter_mut() {
        let id = po["id"].as_i64().unwrap_or(0);
        po["lines"] = json!(query(
            conn,
            "SELECT l.id, l.variant_id, p.name, v.label, v.sku, l.qty, l.unit_cost_cents, l.received_qty
             FROM purchase_order_lines l JOIN variants v ON v.id = l.variant_id JOIN products p ON p.id = v.product_id WHERE l.po_id = ? ORDER BY l.id",
            &[&id],
            &["id", "variant_id", "name", "label", "sku", "qty", "unit_cost_cents", "received_qty"],
        )?);
    }
    Ok(pos)
}

#[derive(Deserialize)]
pub struct Receive {
    pub id: i64,
    /// Optional per-line received quantities; defaults to the ordered quantity.
    #[serde(default)]
    pub received: Vec<(i64, i64)>,
}

pub fn receive_po(conn: &Connection, ctx: &Ctx, r: &Receive) -> Result<()> {
    let status: String = conn.query_row("SELECT status FROM purchase_orders WHERE id = ?", [r.id], |x| x.get(0))?;
    if status != "ordered" {
        return Err(Error::Conflict(format!("purchase order is already {status}")));
    }
    let lines: Vec<(i64, i64, i64, i64)> = conn
        .prepare("SELECT id, variant_id, qty, unit_cost_cents FROM purchase_order_lines WHERE po_id = ?")?
        .query_map([r.id], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (line_id, variant_id, qty, cost) in lines {
        let got = r.received.iter().find(|(l, _)| *l == line_id).map(|(_, q)| *q).unwrap_or(qty);
        if got < 0 || got > qty {
            return invalid("received quantity must be between 0 and the ordered quantity");
        }
        conn.execute("UPDATE purchase_order_lines SET received_qty = ? WHERE id = ?", params![got, line_id])?;
        if got > 0 {
            apply_movement(
                conn,
                Some(ctx.user_id),
                variant_id,
                got,
                "purchase",
                Some(("purchase_order", r.id)),
                "",
                true,
            )?;
            conn.execute("UPDATE variants SET cost_cents = ? WHERE id = ?", params![cost, variant_id])?;
            outbox(conn, "variant", variant_id, "upsert")?;
        }
    }
    conn.execute("UPDATE purchase_orders SET status = 'received', received_at = ? WHERE id = ?", params![now(), r.id])?;
    outbox(conn, "purchase_order", r.id, "upsert")?;
    audit(conn, Some(ctx), "po.receive", "purchase_order", Some(r.id), "")
}

pub fn cancel_po(conn: &Connection, ctx: &Ctx, id: i64) -> Result<()> {
    let n =
        conn.execute("UPDATE purchase_orders SET status = 'cancelled' WHERE id = ? AND status = 'ordered'", [id])?;
    if n == 0 {
        return Err(Error::Conflict("only open purchase orders can be cancelled".into()));
    }
    outbox(conn, "purchase_order", id, "upsert")?;
    audit(conn, Some(ctx), "po.cancel", "purchase_order", Some(id), "")
}
