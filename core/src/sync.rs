use crate::error::{Result, invalid};
use crate::util::{get_setting, now};
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

/// Entity name -> (table, child tables keyed by parent column).
fn table(entity: &str) -> Option<(&'static str, &'static [(&'static str, &'static str)])> {
    Some(match entity {
        "category" => ("categories", &[]),
        "tax_rate" => ("tax_rates", &[]),
        "supplier" => ("suppliers", &[]),
        "product" => ("products", &[]),
        "variant" => ("variants", &[]),
        "stock_movement" => ("stock_movements", &[]),
        "purchase_order" => ("purchase_orders", &[("purchase_order_lines", "po_id")]),
        "sale" => ("sales", &[("sale_lines", "sale_id"), ("payments", "sale_id")]),
        "return" => ("returns", &[("return_lines", "return_id")]),
        "shift" => ("shifts", &[]),
        "cash_movement" => ("cash_movements", &[]),
        _ => return None,
    })
}

fn rows(conn: &Connection, sql: &str, id: i64) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(sql)?;
    let names: Vec<String> = stmt.column_names().map(str::to_string).collect();
    let out = stmt
        .query_map([id], |r| {
            let mut o = Map::new();
            for (i, n) in names.iter().enumerate() {
                o.insert(
                    n.clone(),
                    match r.get::<_, rusqlite::types::Value>(i)? {
                        rusqlite::types::Value::Integer(v) => json!(v),
                        rusqlite::types::Value::Real(v) => json!(v),
                        rusqlite::types::Value::Text(v) => json!(v),
                        _ => Value::Null,
                    },
                );
            }
            Ok(Value::Object(o))
        })?
        .collect::<std::result::Result<_, _>>()?;
    Ok(out)
}

pub fn status(conn: &Connection) -> Result<Value> {
    let pending: i64 = conn.query_row("SELECT count(*) FROM sync_outbox WHERE synced_at IS NULL", [], |r| r.get(0))?;
    let last: Option<String> = conn.query_row("SELECT max(synced_at) FROM sync_outbox", [], |r| r.get(0))?;
    let endpoint = get_setting(conn, "sync_endpoint")?;
    Ok(json!({
        "device_id": get_setting(conn, "device_id")?,
        "pending": pending,
        "last_synced_at": last,
        "endpoint": endpoint,
        "mode": "offline",
        "note": "No sync service is bundled. Pending changes stay in the local outbox and can be pulled with sync.pending and confirmed with sync.ack.",
    }))
}

/// Oldest unsent changes with their current row data. A change whose row no longer
/// exists is sent as a delete tombstone.
pub fn pending(conn: &Connection, limit: i64) -> Result<Value> {
    let ids: Vec<(i64, String, i64, String, String)> = conn
        .prepare(
            "SELECT id, entity, entity_id, op, created_at FROM sync_outbox WHERE synced_at IS NULL ORDER BY id LIMIT ?",
        )?
        .query_map([limit.clamp(1, 500)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut changes = Vec::new();
    for (id, entity, entity_id, op, at) in ids {
        let Some((tbl, children)) = table(&entity) else { return invalid(format!("unknown entity {entity}")) };
        let row = rows(conn, &format!("SELECT * FROM {tbl} WHERE id = ?"), entity_id)?.into_iter().next();
        let mut data = row.clone().unwrap_or(Value::Null);
        if row.is_some() {
            for (child, col) in children {
                data[*child] = json!(rows(conn, &format!("SELECT * FROM {child} WHERE {col} = ?"), entity_id)?);
            }
        }
        changes.push(json!({"seq": id, "entity": entity, "entity_id": entity_id, "op": if row.is_none() { "delete" } else { op.as_str() }, "at": at, "data": data}));
    }
    Ok(json!({"device_id": get_setting(conn, "device_id")?, "changes": changes}))
}

pub fn ack(conn: &Connection, seqs: &[i64]) -> Result<i64> {
    let mut n = 0;
    for s in seqs {
        n += conn
            .execute("UPDATE sync_outbox SET synced_at = ? WHERE id = ? AND synced_at IS NULL", params![now(), s])?
            as i64;
    }
    Ok(n)
}
