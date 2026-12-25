use super::{ErrorCode, UsageError, UsageResult};
use crate::usage::tracker::Delta;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior, params};
use std::fs;
use std::path::Path;
use std::time::Duration;

const SCHEMA_VERSION: u32 = 2;

const SCHEMA_APPS: &str = r#"
CREATE TABLE apps (
    id INTEGER PRIMARY KEY,
    app_key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL
);
"#;

const SCHEMA_USAGE_DAY: &str = r#"
CREATE TABLE usage_day (
    local_date TEXT NOT NULL CHECK(local_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    app_id INTEGER NOT NULL REFERENCES apps(id),
    focus_ms INTEGER NOT NULL CHECK(focus_ms >= 0),
    open_ms INTEGER NOT NULL CHECK(open_ms >= focus_ms),
    PRIMARY KEY(local_date, app_id)
);
"#;

const MIGRATION_V1_TO_V2: &str = r#"DROP TABLE usage_hour;"#;

#[cfg(test)]
thread_local! {
    static FAIL_SCHEMA_CREATE_AFTER_APPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_V1_MIGRATION_AFTER_DROP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn fail_schema_create_after_apps() -> UsageResult<()> {
    FAIL_SCHEMA_CREATE_AFTER_APPS.with(|hook| {
        if hook.replace(false) {
            Err(UsageError::new(ErrorCode::Storage))
        } else {
            Ok(())
        }
    })
}

#[cfg(test)]
fn fail_v1_migration_after_drop() -> UsageResult<()> {
    FAIL_V1_MIGRATION_AFTER_DROP.with(|hook| {
        if hook.replace(false) {
            Err(UsageError::new(ErrorCode::Storage))
        } else {
            Ok(())
        }
    })
}

fn create_schema_v2(tx: &Transaction<'_>) -> UsageResult<()> {
    tx.execute_batch(SCHEMA_APPS)?;
    #[cfg(test)]
    {
        fail_schema_create_after_apps()?;
    }
    tx.execute_batch(SCHEMA_USAGE_DAY)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

fn migrate_v1_to_v2(tx: &Transaction<'_>) -> UsageResult<()> {
    tx.execute_batch(MIGRATION_V1_TO_V2)?;
    #[cfg(test)]
    {
        fail_v1_migration_after_drop()?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

pub(crate) fn open(path: &Path) -> UsageResult<Connection> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|_| UsageError::new(ErrorCode::Storage))?;
    }
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    let version = version(&conn)?;
    match version {
        0 => {
            let tx = conn.transaction()?;
            create_schema_v2(&tx)?;
            tx.commit()?;
        }
        1 => {
            let tx = conn.transaction()?;
            migrate_v1_to_v2(&tx)?;
            tx.commit()?;
        }
        SCHEMA_VERSION => {}
        _ => return Err(UsageError::new(ErrorCode::Schema)),
    }
    Ok(conn)
}

pub(crate) fn reader(path: &Path) -> UsageResult<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    configure(&conn)?;
    if version(&conn)? != SCHEMA_VERSION {
        return Err(UsageError::new(ErrorCode::Schema));
    }
    Ok(conn)
}

pub(crate) fn write(conn: &mut Connection, rows: &[Delta]) -> UsageResult<()> {
    conn.busy_timeout(Duration::ZERO)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if version(&tx)? != SCHEMA_VERSION {
        return Err(UsageError::new(ErrorCode::Schema));
    }

    for row in rows {
        let date = row.date.format("%Y-%m-%d").to_string();
        tx.execute(
            "INSERT INTO apps(app_key, name) VALUES (?1, ?2)
             ON CONFLICT(app_key) DO UPDATE SET name = excluded.name",
            params![row.app_key, row.name],
        )?;
        let app_id: i64 = tx.query_row(
            "SELECT id FROM apps WHERE app_key = ?1",
            [&row.app_key],
            |result| result.get(0),
        )?;
        tx.execute(
            "INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(local_date, app_id) DO UPDATE SET
                 focus_ms = usage_day.focus_ms + excluded.focus_ms,
                 open_ms = usage_day.open_ms + excluded.open_ms",
            params![date, app_id, row.focus_ms, row.open_ms],
        )?;
    }

    tx.commit()?;
    Ok(())
}

pub(crate) fn has_history(conn: &Connection) -> UsageResult<bool> {
    Ok(
        conn.query_row("SELECT EXISTS(SELECT 1 FROM usage_day)", [], |row| {
            row.get(0)
        })?,
    )
}

fn configure(conn: &Connection) -> UsageResult<()> {
    conn.busy_timeout(Duration::ZERO)?;
    conn.pragma_update(None, "foreign_keys", 1)?;
    Ok(())
}

fn version(conn: &Connection) -> UsageResult<u32> {
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

impl From<rusqlite::Error> for UsageError {
    fn from(error: rusqlite::Error) -> Self {
        let code = match &error {
            rusqlite::Error::SqliteFailure(inner, _) => match inner.code {
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                    ErrorCode::Busy
                }
                rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase => {
                    ErrorCode::Corrupt
                }
                _ => ErrorCode::Storage,
            },
            _ => ErrorCode::Storage,
        };
        Self::new(code)
    }
}

#[cfg(test)]
mod tests;
