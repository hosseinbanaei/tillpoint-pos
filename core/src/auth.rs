use crate::error::{Error, Result, invalid};
use crate::util::{audit, now, require_text};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use chrono::{Duration, Utc};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

const MAX_FAILED: i64 = 5;
const LOCK_MINUTES: i64 = 5;
pub const MIN_PASSWORD: usize = 8;

#[derive(Debug, Clone, Serialize)]
pub struct Ctx {
    pub user_id: i64,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub permissions: HashSet<String>,
}

impl Ctx {
    pub fn can(&self, perm: &str) -> bool {
        self.permissions.contains(perm)
    }
    pub fn require(&self, perm: &str) -> Result<()> {
        if self.can(perm) { Ok(()) } else { Err(Error::Forbidden(perm.to_string())) }
    }
}

pub fn hash_password(password: &str) -> Result<String> {
    if password.chars().count() < MIN_PASSWORD {
        return invalid(format!("password must be at least {MIN_PASSWORD} characters"));
    }
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| Error::Invalid(format!("could not hash password: {e}")))
}

fn verify_password(hash: &str, password: &str) -> bool {
    Argon2::default().verify_password(password.as_bytes(), hash).is_ok()
}

pub fn load_ctx(conn: &Connection, user_id: i64) -> Result<Ctx> {
    let (username, display_name, role, active): (String, String, String, bool) =
        conn.query_row("SELECT username, display_name, role, active FROM users WHERE id = ?", [user_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
    if !active {
        return Err(Error::Unauthenticated);
    }
    let mut stmt = conn.prepare("SELECT permission FROM role_permissions WHERE role = ?")?;
    let permissions = stmt.query_map([&role], |r| r.get::<_, String>(0))?.collect::<std::result::Result<_, _>>()?;
    Ok(Ctx { user_id, username, display_name, role, permissions })
}

pub fn login(conn: &Connection, username: &str, password: &str) -> Result<Ctx> {
    let bad = || Error::Invalid("invalid username or password".into());
    let row = conn.query_row(
        "SELECT id, password_hash, active, failed_attempts, locked_until FROM users WHERE username = ?",
        [username.trim()],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        },
    );
    let (id, hash, active, failed, locked_until) = match row {
        Ok(v) => v,
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            // Anyone can type here: keep only as much as a real username can hold.
            audit(conn, None, "login.failed", "user", None, &username.trim().chars().take(32).collect::<String>())?;
            return Err(bad());
        }
        Err(e) => return Err(e.into()),
    };
    if let Some(until) = locked_until
        && until > now()
    {
        return Err(Error::Forbidden("account temporarily locked after repeated failed sign-ins".into()));
    }
    if !active || !verify_password(&hash, password) {
        let failed = failed + 1;
        let lock = (failed >= MAX_FAILED)
            .then(|| (Utc::now() + Duration::minutes(LOCK_MINUTES)).format("%Y-%m-%dT%H:%M:%SZ").to_string());
        conn.execute(
            "UPDATE users SET failed_attempts = ?1, locked_until = ?2 WHERE id = ?3",
            params![if lock.is_some() { 0 } else { failed }, lock, id],
        )?;
        audit(conn, None, "login.failed", "user", Some(id), username.trim())?;
        return Err(bad());
    }
    conn.execute("UPDATE users SET failed_attempts = 0, locked_until = NULL WHERE id = ?", [id])?;
    let ctx = load_ctx(conn, id)?;
    audit(conn, Some(&ctx), "login", "user", Some(id), "")?;
    Ok(ctx)
}

pub fn change_password(conn: &Connection, ctx: &Ctx, current: &str, new: &str) -> Result<()> {
    let hash: String = conn.query_row("SELECT password_hash FROM users WHERE id = ?", [ctx.user_id], |r| r.get(0))?;
    if !verify_password(&hash, current) {
        return invalid("current password is incorrect");
    }
    conn.execute("UPDATE users SET password_hash = ? WHERE id = ?", params![hash_password(new)?, ctx.user_id])?;
    audit(conn, Some(ctx), "password.change", "user", Some(ctx.user_id), "")
}

pub fn list_users(conn: &Connection) -> Result<Value> {
    let mut stmt =
        conn.prepare("SELECT id, username, display_name, role, active, created_at FROM users ORDER BY username")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "username": r.get::<_, String>(1)?, "display_name": r.get::<_, String>(2)?,
                "role": r.get::<_, String>(3)?, "active": r.get::<_, bool>(4)?, "created_at": r.get::<_, String>(5)?}))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Value::Array(rows))
}

#[derive(Deserialize)]
pub struct NewUser {
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub password: String,
}

pub fn create_user(conn: &Connection, ctx: Option<&Ctx>, u: &NewUser) -> Result<i64> {
    let username = require_text(&u.username, "username", 32)?;
    if username.chars().count() < 3 || !username.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
        return invalid("username must be 3-32 letters, digits, '.', '_' or '-'");
    }
    let display = require_text(&u.display_name, "display name", 60)?;
    conn.execute(
        "INSERT INTO users(username, display_name, role, password_hash, created_at) VALUES (?1,?2,?3,?4,?5)",
        params![username, display, u.role, hash_password(&u.password)?, now()],
    )?;
    let id = conn.last_insert_rowid();
    audit(conn, ctx, "user.create", "user", Some(id), &format!("{username} ({})", u.role))?;
    Ok(id)
}

#[derive(Deserialize)]
pub struct UserPatch {
    pub id: i64,
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub active: Option<bool>,
    pub password: Option<String>,
}

pub fn update_user(conn: &Connection, ctx: &Ctx, p: &UserPatch) -> Result<()> {
    let (role, active): (String, bool) =
        conn.query_row("SELECT role, active FROM users WHERE id = ?", [p.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let new_role = p.role.clone().unwrap_or(role.clone());
    let new_active = p.active.unwrap_or(active);
    if p.id == ctx.user_id && !new_active {
        return invalid("you cannot deactivate your own account");
    }
    if role == "admin" && active && (new_role != "admin" || !new_active) {
        let admins: i64 =
            conn.query_row("SELECT count(*) FROM users WHERE role = 'admin' AND active = 1", [], |r| r.get(0))?;
        if admins <= 1 {
            return invalid("at least one active administrator is required");
        }
    }
    if let Some(name) = &p.display_name {
        conn.execute(
            "UPDATE users SET display_name = ? WHERE id = ?",
            params![require_text(name, "display name", 60)?, p.id],
        )?;
    }
    conn.execute("UPDATE users SET role = ?, active = ? WHERE id = ?", params![new_role, new_active, p.id])?;
    if let Some(pw) = &p.password {
        conn.execute(
            "UPDATE users SET password_hash = ?, failed_attempts = 0, locked_until = NULL WHERE id = ?",
            params![hash_password(pw)?, p.id],
        )?;
    }
    audit(
        conn,
        Some(ctx),
        "user.update",
        "user",
        Some(p.id),
        &format!("role={new_role} active={new_active} password_reset={}", p.password.is_some()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_memory;

    fn user(conn: &Connection, name: &str, role: &str) -> i64 {
        create_user(
            conn,
            None,
            &NewUser {
                username: name.into(),
                display_name: name.into(),
                role: role.into(),
                password: "correct-horse".into(),
            },
        )
        .unwrap()
    }

    #[test]
    fn hashes_are_not_plaintext_and_verify() {
        let h = hash_password("correct-horse").unwrap();
        assert!(h.starts_with("$argon2id$") && !h.contains("correct-horse"));
        assert!(verify_password(&h, "correct-horse") && !verify_password(&h, "wrong"));
        assert!(hash_password("short").is_err());
    }

    #[test]
    fn hashes_written_by_earlier_releases_still_verify() {
        let stored =
            "$argon2id$v=19$m=19456,t=2,p=1$Kuy+ZYJ4Z57Qh2kZtYOoxA$W3QQQexLugG/xquo0tqrRJQqIqQTF90+dU6F5y6lWtQ";
        assert!(verify_password(stored, "correct-horse") && !verify_password(stored, "wrong-horse"));
    }

    #[test]
    fn login_locks_after_repeated_failures() {
        let conn = open_memory().unwrap();
        user(&conn, "alice", "cashier");
        for _ in 0..5 {
            assert!(login(&conn, "alice", "nope-nope").is_err());
        }
        let err = login(&conn, "alice", "correct-horse").unwrap_err();
        assert_eq!(err.code(), "forbidden");
    }

    #[test]
    fn roles_carry_permissions() {
        let conn = open_memory().unwrap();
        let c = user(&conn, "carl", "cashier");
        let m = user(&conn, "mia", "manager");
        assert!(load_ctx(&conn, c).unwrap().can("sell") && !load_ctx(&conn, c).unwrap().can("refund"));
        assert!(load_ctx(&conn, m).unwrap().can("refund") && !load_ctx(&conn, m).unwrap().can("users.manage"));
    }

    #[test]
    fn last_admin_is_protected() {
        let conn = open_memory().unwrap();
        let a = user(&conn, "root", "admin");
        let ctx = load_ctx(&conn, a).unwrap();
        let other = user(&conn, "other", "admin");
        let patch = |id, role: &str| UserPatch {
            id,
            display_name: None,
            role: Some(role.into()),
            active: None,
            password: None,
        };
        update_user(&conn, &ctx, &patch(other, "cashier")).unwrap();
        assert!(update_user(&conn, &ctx, &patch(a, "cashier")).is_err());
    }
}
