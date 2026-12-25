use super::super::{Preset, build, read};
use super::{database, delta, now, presets};
use crate::usage::store::{open, reader, write};
use chrono::NaiveDate;
use rusqlite::TransactionBehavior;
use tempfile::tempdir;

#[test]
fn includes_both_period_boundaries() {
    let (_temp, _path, mut conn) = database();
    let current = now("2026-12-24 12:00:00");
    for preset in presets() {
        let empty = build(&mut conn, preset, current).unwrap();
        let start = NaiveDate::parse_from_str(&empty.start_date, "%Y-%m-%d").unwrap();
        let end = NaiveDate::parse_from_str(&empty.end_date, "%Y-%m-%d").unwrap();
        let before = start.pred_opt().unwrap();
        let after = end.succ_opt().unwrap();
        let mut rows = vec![
            delta(
                "exe:boundary",
                "Boundary",
                &before.format("%Y-%m-%d").to_string(),
                1,
                1,
            ),
            delta(
                "exe:boundary",
                "Boundary",
                &after.format("%Y-%m-%d").to_string(),
                8,
                8,
            ),
        ];
        let expected = if start == end {
            rows.push(delta(
                "exe:boundary",
                "Boundary",
                &start.format("%Y-%m-%d").to_string(),
                2,
                2,
            ));
            2
        } else {
            rows.push(delta(
                "exe:boundary",
                "Boundary",
                &start.format("%Y-%m-%d").to_string(),
                2,
                2,
            ));
            rows.push(delta(
                "exe:boundary",
                "Boundary",
                &end.format("%Y-%m-%d").to_string(),
                4,
                4,
            ));
            6
        };
        write(&mut conn, &rows).unwrap();

        let report = build(&mut conn, preset, current).unwrap();
        assert_eq!(report.total_focus_ms, expected, "preset {preset:?}");
        assert_eq!(report.apps.len(), 1);
        assert_eq!(report.apps[0].focus_ms, expected);
        conn.execute("DELETE FROM usage_day", []).unwrap();
        conn.execute("DELETE FROM apps", []).unwrap();
    }
}

#[test]
fn reads_one_daily_snapshot_for_every_preset() {
    let (_temp, path, mut conn) = database();
    let journal: String = conn
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    let current = now("2026-12-24 12:00:00");
    write(
        &mut conn,
        &[delta("exe:chrome", "Chrome", "2026-12-24", 1_000, 1_500)],
    )
    .unwrap();

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .unwrap();
    let pinned: i64 = tx
        .query_row("SELECT COUNT(*) FROM usage_day", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pinned, 1);

    let mut other = open(&path).unwrap();
    let changed = other
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    changed
        .execute(
            "UPDATE apps SET name = 'Chrome New' WHERE app_key = 'exe:chrome'",
            [],
        )
        .unwrap();
    let chrome_id: i64 = changed
        .query_row(
            "SELECT id FROM apps WHERE app_key = 'exe:chrome'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let slack_id: i64 = changed
        .query_row(
            "INSERT INTO apps(app_key, name) VALUES ('exe:slack', 'Slack') RETURNING id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    changed
        .execute(
            "UPDATE usage_day
             SET focus_ms = focus_ms + 500, open_ms = open_ms + 700
             WHERE local_date = '2026-12-24' AND app_id = ?1",
            [chrome_id],
        )
        .unwrap();
    changed
        .execute(
            "INSERT INTO usage_day(local_date, app_id, focus_ms, open_ms)
             VALUES ('2026-12-24', ?1, 0, 900)",
            [slack_id],
        )
        .unwrap();
    changed.commit().unwrap();

    for preset in presets() {
        let old = read(&tx, preset, current).unwrap();
        assert_eq!(old.total_focus_ms, 1_000, "old preset {preset:?}");
        assert_eq!(old.apps.len(), 1);
        assert_eq!(old.apps[0].name, "Chrome");
        assert_eq!(old.apps[0].focus_ms, 1_000);
        assert_eq!(old.apps[0].background_ms, 500);
    }
    drop(tx);
    drop(other);

    for preset in presets() {
        let new = build(&mut conn, preset, current).unwrap();
        assert_eq!(new.total_focus_ms, 1_500, "new preset {preset:?}");
        assert_eq!(new.apps.len(), 1);
        assert_eq!(new.apps[0].name, "Chrome New");
        assert_eq!(new.apps[0].focus_ms, 1_500);
        assert!(new.apps.iter().all(|app| app.focus_ms > 0));
    }
}

#[test]
fn reopens_daily_history_without_double_counting() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("usage.sqlite3");
    let mut conn = open(&path).unwrap();
    let rows = vec![
        delta("exe:chrome", "Chrome", "2026-11-15", 1_000, 1_500),
        delta("exe:chrome", "Chrome", "2026-12-01", 2_000, 2_500),
        delta("exe:chrome", "Chrome", "2026-12-24", 3_000, 3_500),
        delta("exe:chrome", "Chrome", "2026-12-24", 500, 700),
        delta("exe:chrome", "Chrome", "2026-12-24", 400, 500),
        delta("exe:chrome", "Chrome", "2026-12-24", 100, 150),
    ];
    write(&mut conn, &rows).unwrap();
    drop(conn);

    let current = now("2026-12-24 12:30:00");
    let mut conn = reader(&path).unwrap();
    let today = build(&mut conn, Preset::Today, current).unwrap();
    assert_eq!(today.total_focus_ms, 4_000);
    assert_eq!(today.apps[0].background_ms, 850);
    let months2 = build(&mut conn, Preset::Months2, current).unwrap();
    let months12 = build(&mut conn, Preset::Months12, current).unwrap();
    assert_eq!(months2.start_date, "2026-11-01");
    assert_eq!(months12.start_date, "2026-01-01");
    assert_eq!(months2.total_focus_ms, 7_000);
    assert_eq!(months12.total_focus_ms, 7_000);
    assert_eq!(months2.apps, months12.apps);
    assert_eq!(months2.apps[0].background_ms, 1_850);
    drop(conn);

    let mut conn = open(&path).unwrap();
    let reopened = build(&mut conn, Preset::Months2, current).unwrap();
    assert_eq!(reopened.total_focus_ms, 7_000);
    conn.execute_batch(
        "CREATE TRIGGER reject_day BEFORE INSERT ON usage_day
         BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
    )
    .unwrap();
    let increment = delta("exe:chrome", "Chrome", "2026-12-24", 25, 40);
    assert!(write(&mut conn, std::slice::from_ref(&increment)).is_err());
    conn.execute("DROP TRIGGER reject_day", []).unwrap();
    assert_eq!(
        build(&mut conn, Preset::Today, current)
            .unwrap()
            .total_focus_ms,
        4_000
    );
    write(&mut conn, &[increment]).unwrap();
    assert_eq!(
        build(&mut conn, Preset::Today, current)
            .unwrap()
            .total_focus_ms,
        4_025
    );
    drop(conn);

    let mut conn = reader(&path).unwrap();
    assert_eq!(
        build(&mut conn, Preset::Today, current)
            .unwrap()
            .total_focus_ms,
        4_025
    );
    assert_eq!(
        build(&mut conn, Preset::Months2, current)
            .unwrap()
            .total_focus_ms,
        7_025
    );
}
