use crate::auth::Ctx;
use crate::barcode;
use crate::error::{Result, invalid};
use crate::inventory::apply_movement;
use crate::util::{MAX_PRICE_CENTS, MAX_STOCK, audit, now, outbox, require_at_most, require_text};
use rusqlite::{Connection, params, params_from_iter};
use serde::Deserialize;
use serde_json::{Value, json};

/// One row as a JSON object with the given keys.
fn row_json(r: &rusqlite::Row, cols: &[&str]) -> rusqlite::Result<Value> {
    let mut o = serde_json::Map::new();
    for (i, c) in cols.iter().enumerate() {
        let v: rusqlite::types::Value = r.get(i)?;
        o.insert(
            (*c).into(),
            match v {
                rusqlite::types::Value::Integer(n) => json!(n),
                rusqlite::types::Value::Real(f) => json!(f),
                rusqlite::types::Value::Text(s) => json!(s),
                _ => Value::Null,
            },
        );
    }
    Ok(Value::Object(o))
}

/// Generic row-to-JSON query used by read-only endpoints.
pub fn query(conn: &Connection, sql: &str, p: &[&dyn rusqlite::ToSql], cols: &[&str]) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(sql)?;
    let out = stmt.query_map(p, |r| row_json(r, cols))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(out)
}

pub fn categories(conn: &Connection) -> Result<Vec<Value>> {
    query(conn, "SELECT id, name, color FROM categories ORDER BY name", &[], &["id", "name", "color"])
}

#[derive(Deserialize)]
pub struct CategoryIn {
    pub id: Option<i64>,
    pub name: String,
    pub color: Option<String>,
}

pub fn save_category(conn: &Connection, ctx: &Ctx, c: &CategoryIn) -> Result<i64> {
    let name = require_text(&c.name, "name", 40)?;
    let color = c.color.clone().unwrap_or_else(|| "#c9c2b4".into());
    if color.len() != 7 || !color.starts_with('#') || !color[1..].chars().all(|h| h.is_ascii_hexdigit()) {
        return invalid("color must look like #aabbcc");
    }
    let id = match c.id {
        Some(id) => {
            conn.execute("UPDATE categories SET name = ?, color = ? WHERE id = ?", params![name, color, id])?;
            id
        }
        None => {
            conn.execute("INSERT INTO categories(name, color) VALUES (?, ?)", params![name, color])?;
            conn.last_insert_rowid()
        }
    };
    outbox(conn, "category", id, "upsert")?;
    audit(conn, Some(ctx), "category.save", "category", Some(id), &name)?;
    Ok(id)
}

pub fn taxes(conn: &Connection) -> Result<Vec<Value>> {
    query(
        conn,
        "SELECT id, name, rate_bp, active FROM tax_rates ORDER BY rate_bp, name",
        &[],
        &["id", "name", "rate_bp", "active"],
    )
}

#[derive(Deserialize)]
pub struct TaxIn {
    pub id: Option<i64>,
    pub name: String,
    pub rate_bp: i64,
    pub active: Option<bool>,
}

/// Changing a rate never rewrites past sales: sale lines snapshot the rate.
pub fn save_tax(conn: &Connection, ctx: &Ctx, t: &TaxIn) -> Result<i64> {
    let name = require_text(&t.name, "name", 40)?;
    if !(0..=10000).contains(&t.rate_bp) {
        return invalid("tax rate must be between 0% and 100%");
    }
    let active = t.active.unwrap_or(true);
    let id = match t.id {
        Some(id) => {
            conn.execute(
                "UPDATE tax_rates SET name = ?, rate_bp = ?, active = ? WHERE id = ?",
                params![name, t.rate_bp, active, id],
            )?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO tax_rates(name, rate_bp, active) VALUES (?,?,?)",
                params![name, t.rate_bp, active],
            )?;
            conn.last_insert_rowid()
        }
    };
    outbox(conn, "tax_rate", id, "upsert")?;
    audit(conn, Some(ctx), "tax.save", "tax_rate", Some(id), &format!("{name} {}bp", t.rate_bp))?;
    Ok(id)
}

pub fn suppliers(conn: &Connection) -> Result<Vec<Value>> {
    query(
        conn,
        "SELECT id, name, contact, phone, email, notes, active FROM suppliers ORDER BY name",
        &[],
        &["id", "name", "contact", "phone", "email", "notes", "active"],
    )
}

#[derive(Deserialize)]
pub struct SupplierIn {
    pub id: Option<i64>,
    pub name: String,
    #[serde(default)]
    pub contact: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub notes: String,
    pub active: Option<bool>,
}

pub fn save_supplier(conn: &Connection, ctx: &Ctx, s: &SupplierIn) -> Result<i64> {
    let name = require_text(&s.name, "name", 80)?;
    let active = s.active.unwrap_or(true);
    let id = match s.id {
        Some(id) => {
            conn.execute(
                "UPDATE suppliers SET name=?, contact=?, phone=?, email=?, notes=?, active=? WHERE id=?",
                params![name, s.contact, s.phone, s.email, s.notes, active, id],
            )?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO suppliers(name, contact, phone, email, notes, active) VALUES (?,?,?,?,?,?)",
                params![name, s.contact, s.phone, s.email, s.notes, active],
            )?;
            conn.last_insert_rowid()
        }
    };
    outbox(conn, "supplier", id, "upsert")?;
    audit(conn, Some(ctx), "supplier.save", "supplier", Some(id), &name)?;
    Ok(id)
}

const SELLABLE: &str =
    "SELECT v.id, v.product_id, p.name, v.label, v.sku, v.barcode, v.price_cents, v.stock, p.category_id,
  COALESCE(c.name, ''), COALESCE(c.color, '#c9c2b4'), COALESCE(t.rate_bp, 0), v.reorder_level
  FROM variants v JOIN products p ON p.id = v.product_id
  LEFT JOIN categories c ON c.id = p.category_id LEFT JOIN tax_rates t ON t.id = p.tax_rate_id
  WHERE v.active = 1 AND p.active = 1";
const SELLABLE_COLS: &[&str] = &[
    "variant_id",
    "product_id",
    "name",
    "label",
    "sku",
    "barcode",
    "price_cents",
    "stock",
    "category_id",
    "category",
    "color",
    "tax_rate_bp",
    "reorder_level",
];

pub(crate) fn like(q: &str) -> String {
    format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
}

/// Sellable variants for the terminal grid and manual search.
pub fn search(conn: &Connection, q: &str, category_id: Option<i64>, limit: i64) -> Result<Vec<Value>> {
    let mut sql = format!("{SELLABLE} ");
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    if !q.trim().is_empty() {
        sql.push_str("AND (p.name LIKE ?1 ESCAPE '\\' OR v.label LIKE ?1 ESCAPE '\\' OR v.sku LIKE ?1 ESCAPE '\\' OR v.barcode LIKE ?1 ESCAPE '\\') ");
        args.push(like(q.trim()).into());
    }
    if let Some(c) = category_id {
        sql.push_str(&format!("AND p.category_id = ?{} ", args.len() + 1));
        args.push(c.into());
    }
    sql.push_str(&format!("ORDER BY p.name, v.label LIMIT {}", limit.clamp(1, 500)));
    let mut stmt = conn.prepare(&sql)?;
    let cols = SELLABLE_COLS;
    let out =
        stmt.query_map(params_from_iter(args), |r| row_json(r, cols))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(out)
}

/// Exact barcode (or SKU) lookup used by scanners.
pub fn lookup(conn: &Connection, code: &str) -> Result<Value> {
    let code = code.trim();
    let sql = format!("{SELLABLE} AND (v.barcode = ?1 OR v.sku = ?1) LIMIT 1");
    let mut stmt = conn.prepare(&sql)?;
    let mut it = stmt.query_map([code], |r| row_json(r, SELLABLE_COLS))?;
    match it.next() {
        Some(v) => Ok(v?),
        None => Err(crate::error::Error::NotFound(format!("no product with barcode or SKU {code}"))),
    }
}

pub fn products(conn: &Connection, q: &str) -> Result<Vec<Value>> {
    let pattern = like(q.trim());
    let mut stmt = conn.prepare(
        "SELECT p.id, p.name, p.category_id, p.tax_rate_id, p.supplier_id, p.active FROM products p
         WHERE ?1 = '%%' OR p.name LIKE ?1 ESCAPE '\\' OR EXISTS (SELECT 1 FROM variants v WHERE v.product_id = p.id AND (v.sku LIKE ?1 ESCAPE '\\' OR v.barcode LIKE ?1 ESCAPE '\\'))
         ORDER BY p.name LIMIT 500",
    )?;
    let mut out = stmt
        .query_map([&pattern], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "category_id": r.get::<_, Option<i64>>(2)?,
                "tax_rate_id": r.get::<_, Option<i64>>(3)?, "supplier_id": r.get::<_, Option<i64>>(4)?, "active": r.get::<_, bool>(5)?}))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut vstmt = conn.prepare("SELECT id, label, sku, barcode, price_cents, cost_cents, stock, reorder_level, active FROM variants WHERE product_id = ? ORDER BY id")?;
    for p in out.iter_mut() {
        let id = p["id"].as_i64().unwrap_or(0);
        let vs = vstmt
            .query_map([id], |r| {
                Ok(json!({"id": r.get::<_, i64>(0)?, "label": r.get::<_, String>(1)?, "sku": r.get::<_, String>(2)?, "barcode": r.get::<_, Option<String>>(3)?,
                    "price_cents": r.get::<_, i64>(4)?, "cost_cents": r.get::<_, Option<i64>>(5)?, "stock": r.get::<_, i64>(6)?,
                    "reorder_level": r.get::<_, i64>(7)?, "active": r.get::<_, bool>(8)?}))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        p["variants"] = Value::Array(vs);
    }
    Ok(out)
}

#[derive(Deserialize)]
pub struct VariantIn {
    pub id: Option<i64>,
    #[serde(default)]
    pub label: String,
    pub sku: String,
    pub barcode: Option<String>,
    pub price_cents: i64,
    pub cost_cents: Option<i64>,
    #[serde(default)]
    pub reorder_level: i64,
    pub active: Option<bool>,
    /// Only used when the variant is created.
    #[serde(default)]
    pub initial_stock: i64,
}

#[derive(Deserialize)]
pub struct ProductIn {
    pub id: Option<i64>,
    pub name: String,
    pub category_id: Option<i64>,
    pub tax_rate_id: Option<i64>,
    pub supplier_id: Option<i64>,
    pub active: Option<bool>,
    pub variants: Vec<VariantIn>,
}

pub fn save_product(conn: &Connection, ctx: &Ctx, p: &ProductIn) -> Result<i64> {
    let name = require_text(&p.name, "name", 120)?;
    if p.variants.is_empty() {
        return invalid("a product needs at least one variant");
    }
    let active = p.active.unwrap_or(true);
    let pid = match p.id {
        Some(id) => {
            conn.execute(
                "UPDATE products SET name=?, category_id=?, tax_rate_id=?, supplier_id=?, active=? WHERE id=?",
                params![name, p.category_id, p.tax_rate_id, p.supplier_id, active, id],
            )?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO products(name, category_id, tax_rate_id, supplier_id, active, created_at) VALUES (?,?,?,?,?,?)",
                params![name, p.category_id, p.tax_rate_id, p.supplier_id, active, now()],
            )?;
            conn.last_insert_rowid()
        }
    };
    for v in &p.variants {
        let sku = require_text(&v.sku, "SKU", 40)?;
        if v.price_cents < 0 || v.cost_cents.is_some_and(|c| c < 0) || v.reorder_level < 0 {
            return invalid("price, cost and reorder level cannot be negative");
        }
        require_at_most(v.price_cents, MAX_PRICE_CENTS, "price")?;
        require_at_most(v.cost_cents.unwrap_or(0), MAX_PRICE_CENTS, "cost")?;
        require_at_most(v.reorder_level, MAX_STOCK, "reorder level")?;
        let code = match v.barcode.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
            Some(b) => Some(barcode::normalize(b)?),
            None => None,
        };
        let vactive = v.active.unwrap_or(true);
        let vid = match v.id {
            Some(id) => {
                conn.execute(
                    "UPDATE variants SET label=?, sku=?, barcode=?, price_cents=?, cost_cents=?, reorder_level=?, active=? WHERE id=? AND product_id=?",
                    params![v.label.trim(), sku, code, v.price_cents, v.cost_cents, v.reorder_level, vactive, id, pid],
                )?;
                id
            }
            None => {
                conn.execute(
                    "INSERT INTO variants(product_id, label, sku, barcode, price_cents, cost_cents, reorder_level, active) VALUES (?,?,?,?,?,?,?,?)",
                    params![pid, v.label.trim(), sku, code, v.price_cents, v.cost_cents, v.reorder_level, vactive],
                )?;
                let id = conn.last_insert_rowid();
                if v.initial_stock != 0 {
                    apply_movement(
                        conn,
                        Some(ctx.user_id),
                        id,
                        v.initial_stock,
                        "initial",
                        Some(("product", pid)),
                        "opening stock",
                        true,
                    )?;
                }
                id
            }
        };
        outbox(conn, "variant", vid, "upsert")?;
    }
    outbox(conn, "product", pid, "upsert")?;
    audit(conn, Some(ctx), "product.save", "product", Some(pid), &name)?;
    Ok(pid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_memory;

    fn admin(conn: &Connection) -> Ctx {
        crate::testutil::user(conn, "admin", "admin")
    }

    fn product(name: &str, sku: &str, barcode: Option<&str>) -> ProductIn {
        ProductIn {
            id: None,
            name: name.into(),
            category_id: None,
            tax_rate_id: None,
            supplier_id: None,
            active: None,
            variants: vec![VariantIn {
                id: None,
                label: String::new(),
                sku: sku.into(),
                barcode: barcode.map(Into::into),
                price_cents: 250,
                cost_cents: Some(100),
                reorder_level: 2,
                active: None,
                initial_stock: 10,
            }],
        }
    }

    #[test]
    fn saves_searches_and_looks_up() {
        let conn = open_memory().unwrap();
        let ctx = admin(&conn);
        save_product(&conn, &ctx, &product("Espresso beans", "BEAN-1", Some("4006381333931"))).unwrap();
        assert_eq!(search(&conn, "espr", None, 10).unwrap().len(), 1);
        assert_eq!(search(&conn, "100%", None, 10).unwrap().len(), 0);
        let hit = lookup(&conn, "4006381333931").unwrap();
        assert_eq!(hit["stock"], 10);
        assert!(lookup(&conn, "0000000000000").is_err());
    }

    #[test]
    fn rejects_duplicate_barcode_and_bad_check_digit() {
        let conn = open_memory().unwrap();
        let ctx = admin(&conn);
        save_product(&conn, &ctx, &product("A", "A-1", Some("4006381333931"))).unwrap();
        assert_eq!(
            save_product(&conn, &ctx, &product("B", "B-1", Some("4006381333931"))).unwrap_err().code(),
            "conflict"
        );
        assert_eq!(
            save_product(&conn, &ctx, &product("C", "C-1", Some("4006381333932"))).unwrap_err().code(),
            "invalid"
        );
    }
}
