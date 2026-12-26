use crate::error::{Error, Result, invalid};
use rusqlite::{Connection, backup::Backup};
use std::path::Path;
use std::time::Duration;

const MIGRATIONS: &[(i64, &str)] = &[(1, include_str!("../migrations/001_init.sql"))];

pub fn latest_version() -> i64 {
    MIGRATIONS.last().map(|m| m.0).unwrap_or(0)
}

fn configure(conn: &Connection) -> Result<()> {
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
    Ok(())
}

/// Opens (creating if needed) the database file and brings the schema up to date.
pub fn open(path: &Path) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

pub fn open_memory() -> Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

pub fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Applies pending migrations, each in its own transaction.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let current = schema_version(conn)?;
    if current > latest_version() {
        return invalid(format!("database schema v{current} is newer than this app (v{})", latest_version()));
    }
    for (version, sql) in MIGRATIONS.iter().filter(|m| m.0 > current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {version}"))?;
        tx.commit()?;
    }
    Ok(())
}

/// Full structural and referential check. Returns problems found (empty = healthy).
pub fn check(conn: &Connection) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let mut stmt = conn.prepare("PRAGMA integrity_check")?;
    for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let line = row?;
        if line != "ok" {
            problems.push(line);
        }
    }
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let fk = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1).unwrap_or(0))))?;
    for row in fk {
        let (table, rowid) = row?;
        problems.push(format!("foreign key violation in {table} row {rowid}"));
    }
    Ok(problems)
}

/// Consistent snapshot of the live database (safe while the app is running).
pub fn backup_to(conn: &Connection, dest: &Path) -> Result<()> {
    if dest.exists() {
        std::fs::remove_file(dest)?;
    }
    conn.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()])?;
    Ok(())
}

/// Replaces the contents of the live database with a validated backup file.
pub fn restore_from(conn: &mut Connection, src: &Path) -> Result<()> {
    let probe = Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| Error::Invalid("not a valid Tillpoint backup".into()))?;
    let problems = check(&probe).map_err(|_| Error::Invalid("not a valid Tillpoint backup".into()))?;
    if !problems.is_empty() {
        return invalid(format!("backup failed integrity check: {}", problems[0]));
    }
    let v = schema_version(&probe)?;
    if v == 0 || v > latest_version() {
        return invalid("backup has an unsupported schema version");
    }
    probe
        .query_row("SELECT count(*) FROM settings", [], |_| Ok(()))
        .map_err(|_| Error::Invalid("not a valid Tillpoint backup".into()))?;
    {
        let b = Backup::new(&probe, conn)?;
        b.run_to_completion(256, Duration::from_millis(0), None)?;
    }
    configure(conn)?;
    migrate(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_fresh_database() {
        let conn = open_memory().unwrap();
        assert_eq!(schema_version(&conn).unwrap(), latest_version());
        assert!(check(&conn).unwrap().is_empty());
    }

    #[test]
    fn rejects_newer_schema() {
        let mut conn = open_memory().unwrap();
        conn.execute_batch("PRAGMA user_version = 99").unwrap();
        assert!(migrate(&mut conn).is_err());
    }
}
