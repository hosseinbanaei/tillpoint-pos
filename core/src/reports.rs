use crate::catalog::query;
use crate::error::{Result, invalid};
use crate::shifts;
use chrono::{Duration, Local, NaiveDate};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default, Clone)]
pub struct Range {
    pub from: Option<String>,
    pub to: Option<String>,
}

fn bounds(r: &Range) -> Result<(String, String)> {
    let today = Local::now().date_naive();
    let parse = |s: &Option<String>, default: NaiveDate| -> Result<String> {
        match s {
            None => Ok(default.to_string()),
            Some(v) => NaiveDate::parse_from_str(v, "%Y-%m-%d")
                .map(|d| d.to_string())
                .or_else(|_| invalid("dates must look like YYYY-MM-DD")),
        }
    };
    let (from, to) = (parse(&r.from, today - Duration::days(29))?, parse(&r.to, today)?);
    if from > to {
        return invalid("the start date is after the end date");
    }
    Ok((from, to))
}

/// Revenue estimate net of tax and returned units, only for lines whose cost was known when sold.
const PROFIT: &str = "COALESCE(SUM(CASE WHEN l.cost_cents IS NULL THEN 0
  ELSE (l.total_cents - l.tax_cents) * (l.qty - l.returned_qty) / l.qty - l.cost_cents * (l.qty - l.returned_qty) END), 0)";

pub fn daily(conn: &Connection, r: &Range) -> Result<Vec<Value>> {
    let (from, to) = bounds(r)?;
    // A day can have refunds and no sales, so the days come from both sides.
    query(
        conn,
        &format!(
            "WITH d AS (
               SELECT date(s.created_at,'localtime') AS day, count(DISTINCT s.id) AS orders, SUM(l.total_cents) AS sales, SUM(l.tax_cents) AS tax, {PROFIT} AS profit
               FROM sales s JOIN sale_lines l ON l.sale_id = s.id
               WHERE date(s.created_at,'localtime') BETWEEN ?1 AND ?2 GROUP BY day),
             rf AS (SELECT date(created_at,'localtime') AS day, SUM(refund_cents) AS refunds FROM returns
               WHERE date(created_at,'localtime') BETWEEN ?1 AND ?2 GROUP BY day)
             SELECT days.day, COALESCE(d.orders, 0), COALESCE(d.sales, 0), COALESCE(d.tax, 0), COALESCE(rf.refunds, 0),
               COALESCE(d.sales, 0) - COALESCE(rf.refunds, 0), COALESCE(d.profit, 0)
             FROM (SELECT day FROM d UNION SELECT day FROM rf) days LEFT JOIN d ON d.day = days.day LEFT JOIN rf ON rf.day = days.day
             ORDER BY days.day"
        ),
        &[&from, &to],
        &["day", "orders", "sales_cents", "tax_cents", "refunds_cents", "net_cents", "profit_cents"],
    )
}

pub fn top_products(conn: &Connection, r: &Range, limit: i64) -> Result<Vec<Value>> {
    let (from, to) = bounds(r)?;
    query(
        conn,
        "SELECT l.name, l.sku, SUM(l.qty - l.returned_qty), SUM(l.total_cents * (l.qty - l.returned_qty) / l.qty)
         FROM sale_lines l JOIN sales s ON s.id = l.sale_id WHERE date(s.created_at,'localtime') BETWEEN ?1 AND ?2
         GROUP BY l.variant_id HAVING SUM(l.qty - l.returned_qty) > 0 ORDER BY 3 DESC, 4 DESC LIMIT ?3",
        &[&from, &to, &limit.clamp(1, 200)],
        &["name", "sku", "units", "revenue_cents"],
    )
}

pub fn payments(conn: &Connection, r: &Range) -> Result<Vec<Value>> {
    let (from, to) = bounds(r)?;
    query(
        conn,
        "SELECT m.method,
           COALESCE((SELECT SUM(p.amount_cents) FROM payments p JOIN sales s ON s.id = p.sale_id WHERE p.method = m.method AND date(s.created_at,'localtime') BETWEEN ?1 AND ?2), 0),
           COALESCE((SELECT SUM(refund_cents) FROM returns WHERE method = m.method AND date(created_at,'localtime') BETWEEN ?1 AND ?2), 0)
         FROM (SELECT 'cash' AS method UNION SELECT 'card' UNION SELECT 'other') m ORDER BY m.method",
        &[&from, &to],
        &["method", "received_cents", "refunded_cents"],
    )
}

pub fn inventory(conn: &Connection) -> Result<Value> {
    let summary = query(
        conn,
        "SELECT COUNT(*), COALESCE(SUM(v.stock),0), COALESCE(SUM(v.stock * COALESCE(v.cost_cents,0)),0), COALESCE(SUM(v.stock * v.price_cents),0),
           COALESCE(SUM(v.stock <= v.reorder_level AND v.stock > 0),0), COALESCE(SUM(v.stock <= 0),0)
         FROM variants v JOIN products p ON p.id = v.product_id WHERE v.active = 1 AND p.active = 1",
        &[],
        &["variants", "units", "cost_value_cents", "retail_value_cents", "low", "out"],
    )?;
    Ok(
        json!({"summary": summary.into_iter().next().unwrap_or(Value::Null), "attention": crate::inventory::stock_list(conn, "", true)?}),
    )
}

pub fn dashboard(conn: &Connection) -> Result<Value> {
    let today = Local::now().date_naive();
    let week =
        daily(conn, &Range { from: Some((today - Duration::days(6)).to_string()), to: Some(today.to_string()) })?;
    let series: Vec<Value> = (0..7)
        .map(|i| {
            let day = (today - Duration::days(6 - i)).to_string();
            week.iter()
                .find(|w| w["day"] == day.as_str())
                .cloned()
                .unwrap_or_else(|| json!({"day": day, "orders": 0, "net_cents": 0, "sales_cents": 0}))
        })
        .collect();
    let t = series.last().cloned().unwrap_or(Value::Null);
    let r = Range { from: Some(today.to_string()), to: Some(today.to_string()) };
    Ok(json!({
        "today": t,
        "week": series,
        "top_today": top_products(conn, &r, 5)?,
        "payments_today": payments(conn, &r)?,
        "inventory": inventory(conn)?["summary"].clone(),
        "shift": shifts::current(conn)?,
    }))
}

fn cell(v: &Value, key: &str) -> String {
    let s = match v {
        Value::Null => String::new(),
        Value::Number(n) if key.ends_with("_cents") => {
            let c = n.as_i64().unwrap_or(0);
            format!("{}{}.{:02}", if c < 0 { "-" } else { "" }, c.abs() / 100, c.abs() % 100)
        }
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            // Neutralise spreadsheet formulas in user-controlled text.
            if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.clone() }
        }
        other => other.to_string(),
    };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

pub fn to_csv(rows: &[Value]) -> String {
    let Some(first) = rows.first().and_then(|r| r.as_object()) else { return String::new() };
    let keys: Vec<&String> = first.keys().collect();
    let mut out = keys.iter().map(|k| k.trim_end_matches("_cents").to_string()).collect::<Vec<_>>().join(",") + "\n";
    for r in rows {
        out.push_str(&keys.iter().map(|k| cell(&r[k.as_str()], k)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

/// Rows for a named export; the UI or app writes them to a CSV file.
pub fn export_rows(conn: &Connection, kind: &str, r: &Range) -> Result<Vec<Value>> {
    let (from, to) = bounds(r)?;
    match kind {
        "daily" => daily(conn, r),
        "top_products" => top_products(conn, r, 200),
        "payments" => payments(conn, r),
        "inventory" => query(
            conn,
            "SELECT p.name, v.label, v.sku, v.barcode, v.stock, v.reorder_level, v.cost_cents, v.price_cents FROM variants v JOIN products p ON p.id = v.product_id WHERE v.active = 1 ORDER BY p.name",
            &[],
            &["name", "label", "sku", "barcode", "stock", "reorder_level", "cost_cents", "price_cents"],
        ),
        "shifts" => shifts::list(conn, 500),
        "sales" => query(
            conn,
            "SELECT s.receipt_no, s.created_at, u.display_name, s.subtotal_cents, s.discount_cents, s.tax_cents, s.total_cents,
               COALESCE((SELECT group_concat(DISTINCT method) FROM payments WHERE sale_id = s.id), '')
             FROM sales s JOIN users u ON u.id = s.user_id WHERE date(s.created_at,'localtime') BETWEEN ?1 AND ?2 ORDER BY s.id",
            &[&from, &to],
            &["receipt_no", "created_at", "cashier", "subtotal_cents", "discount_cents", "tax_cents", "total_cents", "methods"],
        ),
        _ => invalid("unknown export"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_quotes_and_neutralises_formulas() {
        let csv = to_csv(&[json!({"name": "=HYPERLINK(\"x\")", "note": "a,b", "total_cents": 1250, "qty": 3})]);
        assert_eq!(csv, "name,note,total,qty\n\"'=HYPERLINK(\"\"x\"\")\",\"a,b\",12.50,3\n");
    }

    #[test]
    fn rejects_bad_ranges() {
        assert!(bounds(&Range { from: Some("2026-02-01".into()), to: Some("2026-01-01".into()) }).is_err());
        assert!(bounds(&Range { from: Some("nope".into()), to: None }).is_err());
    }
}
