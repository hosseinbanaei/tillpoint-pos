use crate::auth::Ctx;
use crate::catalog::query;
use crate::error::{Error, Result, invalid};
use crate::inventory::apply_movement;
use crate::shifts;
use crate::util::{MAX_TOTAL_CENTS, audit, div_round, flag, get_setting, now, outbox, require_at_most, set_setting};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_QTY: i64 = 100_000;
const MAX_PAYMENTS: usize = 50;

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Discount {
    /// Basis points: 1000 = 10%.
    Percent {
        bp: i64,
    },
    Amount {
        cents: i64,
    },
}

#[derive(Debug, Deserialize)]
pub struct LineIn {
    pub variant_id: i64,
    pub qty: i64,
    pub discount: Option<Discount>,
}

#[derive(Debug, Deserialize)]
pub struct CartIn {
    pub lines: Vec<LineIn>,
    pub order_discount: Option<Discount>,
}

#[derive(Debug, Serialize, Clone)]
pub struct PricedLine {
    pub variant_id: i64,
    pub name: String,
    pub sku: String,
    pub qty: i64,
    pub unit_price_cents: i64,
    pub gross_cents: i64,
    /// Line discount plus this line's share of the order discount.
    pub discount_cents: i64,
    pub tax_rate_bp: i64,
    pub tax_cents: i64,
    pub total_cents: i64,
    /// Kept out of the response: cashiers see quotes but not purchase costs.
    #[serde(skip)]
    pub cost_cents: Option<i64>,
    pub stock: i64,
}

#[derive(Debug, Serialize)]
pub struct Quote {
    pub lines: Vec<PricedLine>,
    pub subtotal_cents: i64,
    pub discount_cents: i64,
    pub tax_cents: i64,
    pub total_cents: i64,
    pub tax_inclusive: bool,
    /// Total discount as basis points of the subtotal.
    pub discount_bp: i64,
}

fn discount_value(d: Option<Discount>, base: i64) -> Result<i64> {
    Ok(match d {
        None => 0,
        Some(Discount::Percent { bp }) => {
            if !(0..=10000).contains(&bp) {
                return invalid("percent discount must be between 0 and 100");
            }
            div_round(base * bp, 10000)
        }
        Some(Discount::Amount { cents }) => {
            if cents < 0 {
                return invalid("discount cannot be negative");
            }
            cents.min(base)
        }
    })
}

/// Splits `total` across `weights` proportionally; shares always sum to `total`.
fn allocate(total: i64, weights: &[i64]) -> Vec<i64> {
    let sum: i64 = weights.iter().sum();
    if sum == 0 || total == 0 {
        return vec![0; weights.len()];
    }
    // The product can exceed i64; each share cannot.
    let part = |w: i64| (total as i128 * w as i128 / sum as i128) as i64;
    let remainder = |w: i64| total as i128 * w as i128 % sum as i128;
    let mut shares: Vec<i64> = weights.iter().map(|&w| part(w)).collect();
    let mut order: Vec<usize> = (0..weights.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(remainder(weights[i])), i));
    let leftover = total - shares.iter().sum::<i64>();
    for &i in order.iter().take(leftover as usize) {
        shares[i] += 1;
    }
    shares
}

pub fn quote(conn: &Connection, cart: &CartIn) -> Result<Quote> {
    let inclusive = flag(conn, "prices_include_tax")?;
    let mut base = Vec::new();
    let mut gross_total: i64 = 0;
    for l in &cart.lines {
        if l.qty < 1 || l.qty > MAX_QTY {
            return invalid(format!("quantity must be between 1 and {MAX_QTY}"));
        }
        let (name, sku, price, cost, stock, rate): (String, String, i64, Option<i64>, i64, i64) = conn
            .query_row(
                "SELECT p.name || CASE WHEN v.label = '' THEN '' ELSE ' - ' || v.label END, v.sku, v.price_cents, v.cost_cents, v.stock, COALESCE(t.rate_bp, 0)
                 FROM variants v JOIN products p ON p.id = v.product_id LEFT JOIN tax_rates t ON t.id = p.tax_rate_id
                 WHERE v.id = ? AND v.active = 1 AND p.active = 1",
                [l.variant_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .map_err(|_| Error::NotFound(format!("product {} is not available", l.variant_id)))?;
        let gross = price.saturating_mul(l.qty);
        gross_total = gross_total.saturating_add(gross);
        require_at_most(gross_total, MAX_TOTAL_CENTS, "sale total")?;
        let line_disc = discount_value(l.discount, gross)?;
        base.push((l, name, sku, price, cost, stock, rate, gross, line_disc));
    }
    let after: Vec<i64> = base.iter().map(|b| b.7 - b.8).collect();
    let order_disc = discount_value(cart.order_discount, after.iter().sum())?;
    let alloc = allocate(order_disc, &after);

    let mut lines = Vec::new();
    for (i, (l, name, sku, price, cost, stock, rate, gross, line_disc)) in base.into_iter().enumerate() {
        let net = after[i] - alloc[i];
        let (tax, total) = if inclusive {
            (div_round(net * rate, 10000 + rate), net)
        } else {
            let t = div_round(net * rate, 10000);
            (t, net + t)
        };
        lines.push(PricedLine {
            variant_id: l.variant_id,
            name,
            sku,
            qty: l.qty,
            unit_price_cents: price,
            gross_cents: gross,
            discount_cents: line_disc + alloc[i],
            tax_rate_bp: rate,
            tax_cents: tax,
            total_cents: total,
            cost_cents: cost,
            stock,
        });
    }
    let subtotal: i64 = lines.iter().map(|l| l.gross_cents).sum();
    let discount: i64 = lines.iter().map(|l| l.discount_cents).sum();
    Ok(Quote {
        subtotal_cents: subtotal,
        discount_cents: discount,
        tax_cents: lines.iter().map(|l| l.tax_cents).sum(),
        total_cents: lines.iter().map(|l| l.total_cents).sum(),
        tax_inclusive: inclusive,
        discount_bp: if subtotal > 0 { div_round(discount * 10000, subtotal) } else { 0 },
        lines,
    })
}

#[derive(Debug, Deserialize)]
pub struct PaymentIn {
    pub method: String,
    pub amount_cents: i64,
    #[serde(default)]
    pub reference: String,
}

#[derive(Debug, Deserialize)]
pub struct CheckoutIn {
    #[serde(flatten)]
    pub cart: CartIn,
    pub payments: Vec<PaymentIn>,
    #[serde(default)]
    pub note: String,
}

struct PaymentRow {
    method: String,
    applied: i64,
    tendered: i64,
    change: i64,
    reference: String,
}

/// Card details are never captured: card payments are taken on an external terminal
/// and only the amount and an optional approval reference are recorded.
fn settle(total: i64, payments: &[PaymentIn]) -> Result<Vec<PaymentRow>> {
    let mut rows: Vec<PaymentRow> = Vec::new();
    let mut cash_tendered = 0;
    if payments.len() > MAX_PAYMENTS {
        return invalid("too many payments on one sale");
    }
    for p in payments {
        if p.amount_cents <= 0 {
            return invalid("payment amounts must be positive");
        }
        require_at_most(p.amount_cents, MAX_TOTAL_CENTS, "payment")?;
        match p.method.as_str() {
            "cash" => cash_tendered += p.amount_cents,
            "card" | "other" => rows.push(PaymentRow {
                method: p.method.clone(),
                applied: p.amount_cents,
                tendered: p.amount_cents,
                change: 0,
                reference: p.reference.trim().chars().take(40).collect(),
            }),
            m => return invalid(format!("unknown payment method {m}")),
        }
    }
    let non_cash: i64 = rows.iter().map(|r| r.applied).sum();
    if non_cash > total {
        return invalid("card and other payments exceed the total");
    }
    let due_cash = total - non_cash;
    if cash_tendered < due_cash {
        return invalid(format!("payment is short by {} cents", due_cash - cash_tendered));
    }
    if cash_tendered > 0 && due_cash > 0 {
        rows.insert(
            0,
            PaymentRow {
                method: "cash".into(),
                applied: due_cash,
                tendered: cash_tendered,
                change: cash_tendered - due_cash,
                reference: String::new(),
            },
        );
    } else if cash_tendered > 0 {
        return invalid("cash tendered but nothing is due in cash");
    }
    Ok(rows)
}

pub fn checkout(conn: &Connection, ctx: &Ctx, input: &CheckoutIn) -> Result<i64> {
    if input.cart.lines.is_empty() {
        return invalid("the cart is empty");
    }
    let shift = shifts::open_shift_id(conn)?.ok_or_else(|| Error::Conflict("open a shift before selling".into()))?;
    let q = quote(conn, &input.cart)?;
    if q.discount_cents > 0 && !ctx.can("discount.unlimited") {
        let max: i64 = get_setting(conn, "cashier_max_discount_pct")?.parse().unwrap_or(0);
        if q.discount_bp > max * 100 {
            return Err(Error::Forbidden(format!("discounts above {max}% need a manager")));
        }
    }
    let payments = settle(q.total_cents, &input.payments)?;

    let seq: i64 = get_setting(conn, "receipt_seq")?.parse().unwrap_or(0) + 1;
    set_setting(conn, "receipt_seq", &seq.to_string())?;
    let device = get_setting(conn, "device_id")?;
    let receipt_no = format!("{}-{seq:06}", device.chars().take(4).collect::<String>().to_uppercase());
    conn.execute(
        "INSERT INTO sales(receipt_no, shift_id, user_id, created_at, subtotal_cents, discount_cents, tax_cents, total_cents, tax_inclusive, note)
         VALUES (?,?,?,?,?,?,?,?,?,?)",
        params![receipt_no, shift, ctx.user_id, now(), q.subtotal_cents, q.discount_cents, q.tax_cents, q.total_cents, q.tax_inclusive, input.note.trim()],
    )?;
    let sale_id = conn.last_insert_rowid();
    let allow_negative = flag(conn, "allow_negative_stock")?;
    for l in &q.lines {
        conn.execute(
            "INSERT INTO sale_lines(sale_id, variant_id, name, sku, qty, unit_price_cents, gross_cents, discount_cents, tax_rate_bp, tax_cents, total_cents, cost_cents)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
            params![sale_id, l.variant_id, l.name, l.sku, l.qty, l.unit_price_cents, l.gross_cents, l.discount_cents, l.tax_rate_bp, l.tax_cents, l.total_cents, l.cost_cents],
        )?;
        apply_movement(
            conn,
            Some(ctx.user_id),
            l.variant_id,
            -l.qty,
            "sale",
            Some(("sale", sale_id)),
            &receipt_no,
            allow_negative,
        )?;
    }
    for p in &payments {
        conn.execute(
            "INSERT INTO payments(sale_id, method, amount_cents, tendered_cents, change_cents, reference) VALUES (?,?,?,?,?,?)",
            params![sale_id, p.method, p.applied, p.tendered, p.change, p.reference],
        )?;
    }
    outbox(conn, "sale", sale_id, "upsert")?;
    audit(conn, Some(ctx), "sale.complete", "sale", Some(sale_id), &format!("{receipt_no} total {}", q.total_cents))?;
    Ok(sale_id)
}

#[derive(Debug, Serialize)]
pub struct SaleLineOut {
    pub id: i64,
    pub name: String,
    pub sku: String,
    pub qty: i64,
    pub returned_qty: i64,
    pub unit_price_cents: i64,
    pub discount_cents: i64,
    pub tax_rate_bp: i64,
    pub tax_cents: i64,
    pub total_cents: i64,
}

#[derive(Debug, Serialize)]
pub struct PaymentOut {
    pub method: String,
    pub amount_cents: i64,
    pub tendered_cents: i64,
    pub change_cents: i64,
    pub reference: String,
}

#[derive(Debug, Serialize)]
pub struct RefundOut {
    pub id: i64,
    pub created_at: String,
    pub refund_cents: i64,
    pub method: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct SaleDetail {
    pub id: i64,
    pub receipt_no: String,
    pub created_at: String,
    pub cashier: String,
    pub note: String,
    pub subtotal_cents: i64,
    pub discount_cents: i64,
    pub tax_cents: i64,
    pub total_cents: i64,
    pub tax_inclusive: bool,
    pub lines: Vec<SaleLineOut>,
    pub payments: Vec<PaymentOut>,
    pub refunds: Vec<RefundOut>,
}

pub fn get(conn: &Connection, id: i64) -> Result<SaleDetail> {
    let mut sale = conn.query_row(
        "SELECT s.id, s.receipt_no, s.created_at, u.display_name, s.note, s.subtotal_cents, s.discount_cents, s.tax_cents, s.total_cents, s.tax_inclusive
         FROM sales s JOIN users u ON u.id = s.user_id WHERE s.id = ?",
        [id],
        |r| Ok(SaleDetail {
            id: r.get(0)?, receipt_no: r.get(1)?, created_at: r.get(2)?, cashier: r.get(3)?, note: r.get(4)?, subtotal_cents: r.get(5)?,
            discount_cents: r.get(6)?, tax_cents: r.get(7)?, total_cents: r.get(8)?, tax_inclusive: r.get(9)?, lines: vec![], payments: vec![], refunds: vec![],
        }),
    )?;
    sale.lines = conn
        .prepare("SELECT id, name, sku, qty, returned_qty, unit_price_cents, discount_cents, tax_rate_bp, tax_cents, total_cents FROM sale_lines WHERE sale_id = ? ORDER BY id")?
        .query_map([id], |r| Ok(SaleLineOut {
            id: r.get(0)?, name: r.get(1)?, sku: r.get(2)?, qty: r.get(3)?, returned_qty: r.get(4)?, unit_price_cents: r.get(5)?,
            discount_cents: r.get(6)?, tax_rate_bp: r.get(7)?, tax_cents: r.get(8)?, total_cents: r.get(9)?,
        }))?
        .collect::<std::result::Result<_, _>>()?;
    sale.payments = conn
        .prepare("SELECT method, amount_cents, tendered_cents, change_cents, reference FROM payments WHERE sale_id = ? ORDER BY id")?
        .query_map([id], |r| Ok(PaymentOut { method: r.get(0)?, amount_cents: r.get(1)?, tendered_cents: r.get(2)?, change_cents: r.get(3)?, reference: r.get(4)? }))?
        .collect::<std::result::Result<_, _>>()?;
    sale.refunds = conn
        .prepare("SELECT id, created_at, refund_cents, method, reason FROM returns WHERE sale_id = ? ORDER BY id")?
        .query_map([id], |r| {
            Ok(RefundOut {
                id: r.get(0)?,
                created_at: r.get(1)?,
                refund_cents: r.get(2)?,
                method: r.get(3)?,
                reason: r.get(4)?,
            })
        })?
        .collect::<std::result::Result<_, _>>()?;
    Ok(sale)
}

#[derive(Deserialize, Default)]
pub struct ListIn {
    pub from: Option<String>,
    pub to: Option<String>,
    #[serde(default)]
    pub q: String,
    pub limit: Option<i64>,
}

/// Another user's sale looks missing to anyone without `sales.view_all`.
pub fn ensure_visible(conn: &Connection, ctx: &Ctx, id: i64) -> Result<()> {
    let owner: i64 = conn.query_row("SELECT user_id FROM sales WHERE id = ?", [id], |r| r.get(0))?;
    if owner != ctx.user_id && !ctx.can("sales.view_all") {
        return Err(Error::NotFound("record not found".into()));
    }
    Ok(())
}

/// Cashiers only see their own sales; `sales.view_all` lifts that.
pub fn list(conn: &Connection, ctx: &Ctx, f: &ListIn) -> Result<Vec<Value>> {
    let own: Option<i64> = (!ctx.can("sales.view_all")).then_some(ctx.user_id);
    query(
        conn,
        "SELECT s.id, s.receipt_no, s.created_at, u.display_name, s.total_cents,
           COALESCE((SELECT SUM(refund_cents) FROM returns WHERE sale_id = s.id), 0),
           COALESCE((SELECT group_concat(DISTINCT method) FROM payments WHERE sale_id = s.id), ''),
           (SELECT SUM(qty) FROM sale_lines WHERE sale_id = s.id)
         FROM sales s JOIN users u ON u.id = s.user_id
         WHERE (?1 IS NULL OR date(s.created_at, 'localtime') >= ?1) AND (?2 IS NULL OR date(s.created_at, 'localtime') <= ?2)
           AND (?3 = '' OR s.receipt_no LIKE '%' || ?3 || '%') AND (?4 IS NULL OR s.user_id = ?4)
         ORDER BY s.id DESC LIMIT ?5",
        &[&f.from, &f.to, &f.q.trim(), &own, &f.limit.unwrap_or(200).clamp(1, 2000)],
        &["id", "receipt_no", "created_at", "cashier", "total_cents", "refunded_cents", "methods", "items"],
    )
}

#[derive(Deserialize)]
pub struct ReturnLineIn {
    pub sale_line_id: i64,
    pub qty: i64,
}

#[derive(Deserialize)]
pub struct ReturnIn {
    pub sale_id: i64,
    pub lines: Vec<ReturnLineIn>,
    pub method: String,
    #[serde(default)]
    pub reason: String,
    pub restock: bool,
}

/// Refund for the next `q` units of a line. Cumulative rounding makes the refunds of
/// a line add up to exactly its sold total however the units are returned.
fn share(total: i64, qty: i64, returned_before: i64, q: i64) -> i64 {
    let part = |units: i64| {
        let (num, den) = (total as i128 * units as i128, qty as i128);
        ((num.abs() * 2 + den) / (den * 2) * num.signum()) as i64
    };
    part(returned_before + q) - part(returned_before)
}

pub fn refund(conn: &Connection, ctx: &Ctx, input: &ReturnIn) -> Result<i64> {
    if input.lines.is_empty() || input.lines.iter().any(|l| l.qty < 1) {
        return invalid("choose at least one item with a positive quantity");
    }
    let mut seen = std::collections::HashSet::new();
    if !input.lines.iter().all(|l| seen.insert(l.sale_line_id)) {
        return invalid("list each line of the sale once");
    }
    let shift = shifts::open_shift_id(conn)?
        .ok_or_else(|| Error::Conflict("open a shift before processing a return".into()))?;
    let used: i64 = conn.query_row(
        "SELECT count(*) FROM payments WHERE sale_id = ? AND method = ?",
        params![input.sale_id, input.method],
        |r| r.get(0),
    )?;
    if input.method != "cash" && used == 0 {
        return invalid("refund must go back to cash or to a payment method used on the sale");
    }
    if !["cash", "card", "other"].contains(&input.method.as_str()) {
        return invalid("unknown refund method");
    }
    let mut total = 0;
    let mut tax = 0;
    let mut planned = Vec::new();
    for l in &input.lines {
        let (qty, returned, line_total, line_tax, variant_id): (i64, i64, i64, i64, i64) = conn
            .query_row(
                "SELECT qty, returned_qty, total_cents, tax_cents, variant_id FROM sale_lines WHERE id = ? AND sale_id = ?",
                params![l.sale_line_id, input.sale_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .map_err(|_| Error::NotFound("line does not belong to this sale".into()))?;
        if returned + l.qty > qty {
            return Err(Error::Conflict(format!("only {} unit(s) left to return on this line", qty - returned)));
        }
        let (r, t) = (share(line_total, qty, returned, l.qty), share(line_tax, qty, returned, l.qty));
        total += r;
        tax += t;
        planned.push((l.sale_line_id, l.qty, r, t, variant_id));
    }
    conn.execute(
        "INSERT INTO returns(sale_id, shift_id, user_id, created_at, refund_cents, tax_cents, method, reason, restock) VALUES (?,?,?,?,?,?,?,?,?)",
        params![input.sale_id, shift, ctx.user_id, now(), total, tax, input.method, input.reason.trim(), input.restock],
    )?;
    let rid = conn.last_insert_rowid();
    for (line_id, qty, r, t, variant_id) in planned {
        conn.execute(
            "INSERT INTO return_lines(return_id, sale_line_id, qty, refund_cents, tax_cents) VALUES (?,?,?,?,?)",
            params![rid, line_id, qty, r, t],
        )?;
        conn.execute("UPDATE sale_lines SET returned_qty = returned_qty + ? WHERE id = ?", params![qty, line_id])?;
        if input.restock {
            apply_movement(
                conn,
                Some(ctx.user_id),
                variant_id,
                qty,
                "return",
                Some(("return", rid)),
                input.reason.trim(),
                true,
            )?;
        }
    }
    outbox(conn, "return", rid, "upsert")?;
    audit(
        conn,
        Some(ctx),
        "sale.refund",
        "sale",
        Some(input.sale_id),
        &format!("refund {total} via {}", input.method),
    )?;
    Ok(rid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocation_sums_exactly() {
        let a = allocate(100, &[333, 333, 334]);
        assert_eq!(a.iter().sum::<i64>(), 100);
        assert_eq!(allocate(5, &[0, 0]), vec![0, 0]);
        assert_eq!(allocate(1, &[1, 1, 1]), vec![1, 0, 0]);
    }

    #[test]
    fn refund_shares_add_up() {
        let total = 1000;
        let parts: i64 = (0..3).map(|i| share(total, 3, i, 1)).sum();
        assert_eq!(parts, 1000);
        assert_eq!(share(total, 3, 0, 3), 1000);
    }

    #[test]
    fn settle_handles_change_and_split() {
        let p = |m: &str, a| PaymentIn { method: m.into(), amount_cents: a, reference: String::new() };
        let rows = settle(1000, &[p("cash", 2000)]).unwrap();
        assert_eq!((rows[0].applied, rows[0].change), (1000, 1000));
        let rows = settle(1000, &[p("card", 400), p("cash", 1000)]).unwrap();
        assert_eq!(rows.iter().map(|r| r.applied).sum::<i64>(), 1000);
        assert!(settle(1000, &[p("cash", 999)]).is_err());
        assert!(settle(1000, &[p("card", 1001)]).is_err());
        assert!(settle(1000, &[p("card", 1000), p("cash", 5)]).is_err());
        assert!(settle(1000, &[p("crypto", 1000)]).is_err());
    }
}
