mod write;

use super::{FAIL_SCHEMA_CREATE_AFTER_APPS, FAIL_V1_MIGRATION_AFTER_DROP, open};
use crate::usage::tracker::Delta;
use crate::usage::{ErrorCode, UsageError, UsageResult};
use chrono::NaiveDate;
use rusqlite::Connection;
use tempfile::tempdir;

fn delta(date: &str, focus_ms: i64, open_ms: i64) -> Delta {
    Delta {
        app_key: "exe:chrome.exe".to_string(),
        name: "Chrome".to_string(),
        date: NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap(),
        focus_ms,
        open_ms,
    }
}

fn error<T>(result: UsageResult<T>) -> UsageError {
    match result {
        Ok(_) => panic!("the operation must fail"),
        Err(error) => error,
    }
}

fn count(conn: &Connection, table: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table}");
    conn.query_row(&sql, [], |row| row.get(0)).unwrap()
}

fn sums(conn: &Connection, table: &str) -> (i64, i64) {
    let sql = format!("SELECT COALESCE(SUM(focus_ms), 0), COALESCE(SUM(open_ms), 0) FROM {table}");
    conn.query_row(&sql, [], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
}

fn assert_missing(conn: &Connection, name: &str) {
    let found: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(found, 0, "{name} must not exist");
}

fn table_names(conn: &Connection) -> Vec<String> {
    conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn apps(conn: &Connection) -> Vec<(i64, String, String)> {
    conn.prepare("SELECT id, app_key, name FROM apps ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn days(conn: &Connection) -> Vec<(String, i64, i64, i64)> {
    conn.prepare(
        "SELECT local_date, app_id, focus_ms, open_ms
         FROM usage_day ORDER BY local_date, app_id",
    )
    .unwrap()
    .query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn version(conn: &Connection) -> u32 {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn creates_schema_two_or_rolls_back() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("nested").join("usage.sqlite3");
    let conn = open(&path).unwrap();
    assert_eq!(version(&conn), 2);
    assert_eq!(table_names(&conn), vec!["apps", "usage_day"]);
    let timeout: u32 = conn
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert_eq!(timeout, 0);
    drop(conn);

    let conn = open(&path).unwrap();
    assert_eq!(version(&conn), 2);
    assert_eq!(table_names(&conn), vec!["apps", "usage_day"]);
    let app_columns: Vec<(String, i64, i64)> = conn
        .prepare("PRAGMA table_info(apps)")
        .unwrap()
        .query_map([], |row| Ok((row.get(1)?, row.get(3)?, row.get(5)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(app_columns.contains(&("app_key".to_string(), 1, 0)));
    assert!(app_columns.contains(&("name".to_string(), 1, 0)));
    let day_columns: Vec<(String, i64, i64)> = conn
        .prepare("PRAGMA table_info(usage_day)")
        .unwrap()
        .query_map([], |row| Ok((row.get(1)?, row.get(3)?, row.get(5)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        day_columns,
        vec![
            ("local_date".to_string(), 1, 1),
            ("app_id".to_string(), 1, 2),
            ("focus_ms".to_string(), 1, 0),
            ("open_ms".to_string(), 1, 0),
        ]
    );
    let foreign_keys: Vec<(String, String, String)> = conn
        .prepare("PRAGMA foreign_key_list(usage_day)")
        .unwrap()
        .query_map([], |row| Ok((row.get(2)?, row.get(3)?, row.get(4)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        foreign_keys,
        vec![("apps".to_string(), "app_id".to_string(), "id".to_string())]
    );

    let app_id: i64 = conn
        .query_row(
            "INSERT INTO apps(app_key, name) VALUES ('exe:a', 'A') RETURNING id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        conn.execute(
            "INSERT INTO apps(app_key, name) VALUES ('exe:a', 'Duplicate')",
            []
        )
        .is_err()
    );
    assert!(
        conn.execute("INSERT INTO apps(app_key, name) VALUES ('exe:b', NULL)", [])
            .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms) VALUES ('bad', ?1, 0, 0)",
            [app_id],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms) VALUES ('2026-12-24', ?1, -1, 0)",
            [app_id],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms) VALUES ('2026-12-24', ?1, 2, 1)",
            [app_id],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms) VALUES ('2026-12-24', 999, 0, 0)",
            [],
        )
        .is_err()
    );
    drop(conn);

    let rollback_path = temp.path().join("rollback.sqlite3");
    FAIL_SCHEMA_CREATE_AFTER_APPS.with(|hook| hook.set(true));
    let failure = error(open(&rollback_path));
    assert_eq!(failure.code, ErrorCode::Storage);
    assert!(failure.retryable);
    assert!(!FAIL_SCHEMA_CREATE_AFTER_APPS.with(|hook| hook.get()));
    let check = Connection::open(&rollback_path).unwrap();
    assert_eq!(version(&check), 0);
    assert!(table_names(&check).is_empty());
    assert_missing(&check, "apps");
    assert_missing(&check, "usage_day");
}

#[test]
fn migrates_v1_to_v2_and_preserves_daily_history() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("usage.sqlite3");
    let setup = Connection::open(&path).unwrap();
    setup
        .execute_batch(
            r#"
            PRAGMA foreign_keys = ON;
            PRAGMA user_version = 1;
            CREATE TABLE apps (
                id INTEGER PRIMARY KEY,
                app_key TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL
            );
            CREATE TABLE usage_hour (
                local_date TEXT NOT NULL CHECK(local_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
                hour INTEGER NOT NULL CHECK(hour BETWEEN 0 AND 23),
                app_id INTEGER NOT NULL REFERENCES apps(id),
                focus_ms INTEGER NOT NULL CHECK(focus_ms >= 0),
                open_ms INTEGER NOT NULL CHECK(open_ms >= focus_ms),
                PRIMARY KEY(local_date, hour, app_id)
            );
            CREATE TABLE usage_day (
                local_date TEXT NOT NULL CHECK(local_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
                app_id INTEGER NOT NULL REFERENCES apps(id),
                focus_ms INTEGER NOT NULL CHECK(focus_ms >= 0),
                open_ms INTEGER NOT NULL CHECK(open_ms >= focus_ms),
                PRIMARY KEY(local_date, app_id)
            );
            INSERT INTO apps(id, app_key, name) VALUES
                (4, 'exe:chrome.exe', 'Chrome'),
                (9, 'exe:slack.exe', 'Slack');
            INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms) VALUES
                ('2026-12-24', 4, 1000, 1500),
                ('2026-12-24', 9, 0, 2000),
                ('2025-11-30', 4, 7, 11);
            INSERT INTO usage_hour(local_date, hour, app_id, focus_ms, open_ms) VALUES
                ('2026-12-24', 12, 4, 9000, 9500),
                ('2026-12-24', 12, 9, 0, 2000),
                ('2025-11-30', 23, 4, 70, 110);
            "#,
        )
        .unwrap();
    let apps_before = apps(&setup);
    let days_before = days(&setup);
    drop(setup);

    let conn = open(&path).unwrap();
    assert_eq!(version(&conn), 2);
    assert_eq!(table_names(&conn), vec!["apps", "usage_day"]);
    assert_missing(&conn, "usage_hour");
    assert_eq!(apps(&conn), apps_before);
    assert_eq!(days(&conn), days_before);
}

#[test]
fn rolls_back_failed_v1_migration() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("usage.sqlite3");
    let setup = Connection::open(&path).unwrap();
    setup
        .execute_batch(
            r#"
            PRAGMA foreign_keys = ON;
            PRAGMA user_version = 1;
            CREATE TABLE apps (
                id INTEGER PRIMARY KEY,
                app_key TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL
            );
            CREATE TABLE usage_hour (
                local_date TEXT NOT NULL CHECK(local_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
                hour INTEGER NOT NULL CHECK(hour BETWEEN 0 AND 23),
                app_id INTEGER NOT NULL REFERENCES apps(id),
                focus_ms INTEGER NOT NULL CHECK(focus_ms >= 0),
                open_ms INTEGER NOT NULL CHECK(open_ms >= focus_ms),
                PRIMARY KEY(local_date, hour, app_id)
            );
            CREATE TABLE usage_day (
                local_date TEXT NOT NULL CHECK(local_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
                app_id INTEGER NOT NULL REFERENCES apps(id),
                focus_ms INTEGER NOT NULL CHECK(focus_ms >= 0),
                open_ms INTEGER NOT NULL CHECK(open_ms >= focus_ms),
                PRIMARY KEY(local_date, app_id)
            );
            INSERT INTO apps(id, app_key, name) VALUES
                (4, 'exe:chrome.exe', 'Chrome'),
                (9, 'exe:slack.exe', 'Slack');
            INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms) VALUES
                ('2026-12-24', 4, 1000, 1500),
                ('2026-12-24', 9, 0, 2000),
                ('2025-11-30', 4, 7, 11);
            INSERT INTO usage_hour(local_date, hour, app_id, focus_ms, open_ms) VALUES
                ('2026-12-24', 12, 4, 9000, 9500),
                ('2026-12-24', 12, 9, 0, 2000),
                ('2025-11-30', 23, 4, 70, 110);
            "#,
        )
        .unwrap();
    let schema_before: Vec<(String, String)> = setup
        .prepare(
            "SELECT name, sql FROM sqlite_master
             WHERE type = 'table' AND name IN ('apps', 'usage_hour', 'usage_day')
             ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let apps_before = apps(&setup);
    let days_before = days(&setup);
    let hours_before: Vec<(String, i64, i64, i64, i64)> = setup
        .prepare(
            "SELECT local_date, hour, app_id, focus_ms, open_ms
             FROM usage_hour ORDER BY local_date, hour, app_id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    drop(setup);

    FAIL_V1_MIGRATION_AFTER_DROP.with(|hook| hook.set(true));
    let failure = error(open(&path));
    assert_eq!(failure.code, ErrorCode::Storage);
    assert!(failure.retryable);
    assert!(!FAIL_V1_MIGRATION_AFTER_DROP.with(|hook| hook.get()));

    let check = Connection::open(&path).unwrap();
    assert_eq!(version(&check), 1);
    let schema_after: Vec<(String, String)> = check
        .prepare(
            "SELECT name, sql FROM sqlite_master
             WHERE type = 'table' AND name IN ('apps', 'usage_hour', 'usage_day')
             ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let hours_after: Vec<(String, i64, i64, i64, i64)> = check
        .prepare(
            "SELECT local_date, hour, app_id, focus_ms, open_ms
             FROM usage_hour ORDER BY local_date, hour, app_id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(schema_after, schema_before);
    assert_eq!(apps(&check), apps_before);
    assert_eq!(days(&check), days_before);
    assert_eq!(hours_after, hours_before);
}
