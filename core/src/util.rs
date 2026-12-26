use crate::auth::Ctx;
use crate::error::{Result, invalid};
use rusqlite::{Connection, OptionalExtension, params};

pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Integer division rounding half away from zero (denominator > 0).
pub fn div_round(num: i64, den: i64) -> i64 {
    debug_assert!(den > 0);
    let q = (num.abs() * 2 + den) / (den * 2);
    if num < 0 { -q } else { q }
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<String> {
    Ok(conn.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0)).optional()?.unwrap_or_default())
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn flag(conn: &Connection, key: &str) -> Result<bool> {
    Ok(get_setting(conn, key)? == "1")
}

pub fn audit(
    conn: &Connection,
    ctx: Option<&Ctx>,
    action: &str,
    entity: &str,
    id: Option<i64>,
    detail: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO audit_log(user_id, username, action, entity, entity_id, detail, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![ctx.map(|c| c.user_id), ctx.map(|c| c.username.as_str()).unwrap_or(""), action, entity, id, detail, now()],
    )?;
    Ok(())
}

pub fn outbox(conn: &Connection, entity: &str, id: i64, op: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_outbox(entity, entity_id, op, created_at) VALUES (?1,?2,?3,?4)",
        params![entity, id, op, now()],
    )?;
    Ok(())
}

/// Upper bounds that keep every money and quantity calculation inside `i64`.
/// The unit price limit is above the largest amount the interface accepts.
pub const MAX_PRICE_CENTS: i64 = 100_000_000_000;
pub const MAX_TOTAL_CENTS: i64 = 100_000_000_000_000;
pub const MAX_STOCK: i64 = 1_000_000_000;

pub fn require_at_most(value: i64, max: i64, field: &str) -> Result<()> {
    if value > max {
        return invalid(format!("{field} is too large"));
    }
    Ok(())
}

pub fn require_text(value: &str, field: &str, max: usize) -> Result<String> {
    let v = value.trim();
    if v.is_empty() {
        return invalid(format!("{field} is required"));
    }
    if v.chars().count() > max {
        return invalid(format!("{field} is too long (max {max})"));
    }
    Ok(v.to_string())
}

#[cfg(test)]
mod tests {
    use super::div_round;

    #[test]
    fn rounds_half_away_from_zero() {
        assert_eq!(div_round(5, 2), 3);
        assert_eq!(div_round(-5, 2), -3);
        assert_eq!(div_round(4, 3), 1);
        assert_eq!(div_round(0, 7), 0);
    }
}
