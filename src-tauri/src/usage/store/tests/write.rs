use super::super::{has_history, open, reader, write};
use super::{count, days, delta, error, sums, version};
use crate::usage::{ErrorCode, UsageError};
use rusqlite::{Connection, TransactionBehavior};
use std::fs;
use tempfile::tempdir;

#[test]
fn retries_daily_transaction_once() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("usage.sqlite3");
    let mut conn = open(&path).unwrap();
    let journal: String = conn
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    conn.execute_batch(
        "CREATE TRIGGER reject_day BEFORE INSERT ON usage_day
         BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
    )
    .unwrap();
    let rows = vec![
        delta("2026-12-24", 1_000, 1_500),
        delta("2026-12-24", 500, 700),
        delta("2026-12-24", 250, 400),
    ];
    assert!(write(&mut conn, &rows).is_err());
    assert_eq!(count(&conn, "apps"), 0);
    assert_eq!(count(&conn, "usage_day"), 0);

    conn.execute("DROP TRIGGER reject_day", []).unwrap();
    write(&mut conn, &rows).unwrap();
    assert_eq!(sums(&conn, "usage_day"), (1_750, 2_600));
    let read = reader(&path).unwrap();
    assert_eq!(sums(&read, "usage_day"), (1_750, 2_600));
    assert!(has_history(&read).unwrap());

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let app_id: i64 = tx
        .query_row(
            "INSERT INTO apps(app_key, name) VALUES ('exe:slack', 'Slack') RETURNING id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    tx.execute(
        "INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms)
         VALUES ('2026-12-24', ?1, 50, 80)",
        [app_id],
    )
    .unwrap();
    assert_eq!(sums(&read, "usage_day"), (1_750, 2_600));
    tx.commit().unwrap();
    assert_eq!(sums(&read, "usage_day"), (1_800, 2_680));

    write(&mut conn, &rows[..1]).unwrap();
    assert_eq!(sums(&conn, "usage_day"), (2_800, 4_180));
}

#[test]
fn keeps_daily_history_indefinitely() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("usage.sqlite3");
    let mut conn = open(&path).unwrap();
    let rows = vec![
        delta("2025-11-30", 1, 2),
        delta("2025-12-01", 3, 4),
        delta("2026-12-24", 5, 6),
    ];
    write(&mut conn, &rows).unwrap();
    let expected = days(&conn);
    drop(conn);

    for _ in 0..2 {
        let mut conn = open(&path).unwrap();
        write(&mut conn, &[]).unwrap();
        assert_eq!(days(&conn), expected);
        assert!(has_history(&conn).unwrap());
        for date in ["2025-11-30", "2025-12-01", "2026-12-24"] {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM usage_day WHERE local_date = ?1",
                    [date],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "daily history for {date}");
        }
    }
}

#[test]
fn preserves_unknown_and_corrupt_files() {
    let temp = tempdir().unwrap();
    let unknown_path = temp.path().join("unknown.sqlite3");
    let setup = Connection::open(&unknown_path).unwrap();
    setup
        .execute("CREATE TABLE marker(value TEXT)", [])
        .unwrap();
    setup.pragma_update(None, "user_version", 3).unwrap();
    drop(setup);
    let before = fs::read(&unknown_path).unwrap();
    assert_eq!(error(open(&unknown_path)).code, ErrorCode::Schema);
    assert_eq!(error(reader(&unknown_path)).code, ErrorCode::Schema);
    assert_eq!(fs::read(&unknown_path).unwrap(), before);

    let corrupt_path = temp.path().join("corrupt.sqlite3");
    fs::write(&corrupt_path, b"this is not a sqlite database").unwrap();
    let before = fs::read(&corrupt_path).unwrap();
    assert_eq!(error(open(&corrupt_path)).code, ErrorCode::Corrupt);
    assert_eq!(error(reader(&corrupt_path)).code, ErrorCode::Corrupt);
    assert_eq!(fs::read(&corrupt_path).unwrap(), before);

    let changed_path = temp.path().join("changed.sqlite3");
    let mut first = open(&changed_path).unwrap();
    assert_eq!(version(&first), 2);
    let second = Connection::open(&changed_path).unwrap();
    second.pragma_update(None, "user_version", 3).unwrap();
    let err = error(write(&mut first, &[delta("2026-12-24", 10, 20)]));
    assert_eq!(err.code, ErrorCode::Schema);
    assert!(!err.retryable);
    assert_eq!(count(&first, "apps"), 0);
    assert_eq!(count(&first, "usage_day"), 0);
    assert_eq!(error(reader(&changed_path)).code, ErrorCode::Schema);
}

#[test]
fn classifies_sqlite_errors() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("usage.sqlite3");
    let mut first = open(&path).unwrap();
    let mut second = open(&path).unwrap();
    let tx = second
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let busy = error(write(&mut first, &[delta("2026-12-24", 10, 20)]));
    assert_eq!(busy.code, ErrorCode::Busy);
    assert!(busy.retryable);
    tx.rollback().unwrap();

    let full = UsageError::from(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
        None,
    ));
    assert_eq!(full.code, ErrorCode::Storage);
    assert!(full.retryable);
    let rendered = format!("{busy:?} {full:?}");
    assert!(!rendered.contains("usage.sqlite3"));
    assert!(!rendered.contains("INSERT"));
    assert!(!rendered.contains("SQL"));

    let schema = UsageError::new(ErrorCode::Schema);
    let corrupt = UsageError::new(ErrorCode::Corrupt);
    let invalid = UsageError::new(ErrorCode::InvalidPeriod);
    assert!(!schema.retryable);
    assert!(!corrupt.retryable);
    assert!(!invalid.retryable);
    assert!(UsageError::new(ErrorCode::Collector).retryable);
    let cloned = busy.clone();
    assert_eq!(cloned.code, ErrorCode::Busy);
}
