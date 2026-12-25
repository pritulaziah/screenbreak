mod snapshot;
use super::{Preset, build};
use crate::usage::ErrorCode;
use crate::usage::store::{open, write};
use crate::usage::tracker::Delta;
use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::Connection;
use std::path::PathBuf;
use tempfile::{TempDir, tempdir};

fn now(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S").unwrap()
}

fn presets() -> [Preset; 6] {
    [
        Preset::Today,
        Preset::Days7,
        Preset::Days30,
        Preset::Months2,
        Preset::Days90,
        Preset::Months12,
    ]
}

fn database() -> (TempDir, PathBuf, Connection) {
    let temp = tempdir().unwrap();
    let path = temp.path().join("usage.sqlite3");
    let conn = open(&path).unwrap();
    (temp, path, conn)
}

fn delta(key: &str, name: &str, date: &str, focus_ms: i64, open_ms: i64) -> Delta {
    Delta {
        app_key: key.to_string(),
        name: name.to_string(),
        date: NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap(),
        focus_ms,
        open_ms,
    }
}

#[test]
fn includes_today_in_all_presets() {
    let (_temp, _path, mut conn) = database();
    let current = now("2026-12-24 15:30:00");
    for (preset, start) in [
        (Preset::Today, "2026-12-24"),
        (Preset::Days7, "2026-12-18"),
        (Preset::Days30, "2026-11-25"),
        (Preset::Months2, "2026-11-01"),
        (Preset::Days90, "2026-09-26"),
        (Preset::Months12, "2026-01-01"),
    ] {
        let report = build(&mut conn, preset, current).unwrap();
        assert_eq!(report.preset, preset);
        assert_eq!(report.start_date, start);
        assert_eq!(report.end_date, "2026-12-24");
        assert!(report.apps.is_empty());
        assert_eq!(report.total_focus_ms, 0);
    }

    let january = build(&mut conn, Preset::Months12, now("2026-01-15 12:00:00")).unwrap();
    assert_eq!(january.start_date, "2025-02-01");
    assert_eq!(january.end_date, "2026-01-15");
    let leap = build(&mut conn, Preset::Days90, now("2024-02-29 12:00:00")).unwrap();
    assert_eq!(leap.start_date, "2023-12-02");
    assert_eq!(leap.end_date, "2024-02-29");
    let leap_months = build(&mut conn, Preset::Months2, now("2024-02-29 12:00:00")).unwrap();
    assert_eq!(leap_months.start_date, "2024-01-01");
    assert_eq!(leap_months.end_date, "2024-02-29");

    for (value, preset) in [
        ("today", Preset::Today),
        ("days7", Preset::Days7),
        ("days30", Preset::Days30),
        ("months2", Preset::Months2),
        ("days90", Preset::Days90),
        ("months12", Preset::Months12),
    ] {
        assert_eq!(Preset::parse(value).unwrap(), preset);
    }
    let error = Preset::parse("years").unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidPeriod);
    assert!(!error.retryable);
}

#[test]
fn ranks_apps_without_grouping() {
    let (_temp, _path, mut conn) = database();
    let specs = [
        ("exe:a", "Alpha", 100),
        ("exe:b", "Beta", 100),
        ("exe:c", "Alpha", 100),
        ("exe:d", "Delta", 80),
        ("exe:e", "Echo", 60),
        ("exe:f", "Foxtrot", 40),
        ("exe:g", "Golf", 20),
        ("exe:h", "Background", 0),
    ];
    let mut rows = Vec::new();
    for (index, (key, name, focus)) in specs.iter().enumerate() {
        let first = focus / 2;
        let second = focus - first;
        let background = (index as i64 + 1) * 2;
        rows.push(delta(
            key,
            name,
            "2026-12-23",
            first,
            first + background / 2,
        ));
        rows.push(delta(
            key,
            name,
            "2026-12-24",
            second,
            second + background / 2,
        ));
    }
    write(&mut conn, &rows).unwrap();
    let report = build(&mut conn, Preset::Days7, now("2026-12-24 12:00:00")).unwrap();

    assert_eq!(report.total_focus_ms, 500);
    assert_eq!(report.apps.len(), 7);
    assert_eq!(
        report.apps.iter().map(|app| app.app_id).collect::<Vec<_>>(),
        vec![1, 3, 2, 4, 5, 6, 7]
    );
    assert_eq!(
        report
            .apps
            .iter()
            .map(|app| app.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Alpha", "Alpha", "Beta", "Delta", "Echo", "Foxtrot", "Golf"]
    );
    assert!(report.apps.iter().all(|app| app.focus_ms > 0));
    assert!(report.apps.iter().all(|app| app.name != "Other"));
    for app in &report.apps {
        let index = app.app_id - 1;
        assert_eq!(app.background_ms, (index + 1) * 2);
    }
    assert_eq!(report.apps.iter().map(|app| app.focus_ms).sum::<i64>(), 500);
    assert_eq!(
        report.apps.iter().map(|app| app.background_ms).sum::<i64>(),
        56
    );
    assert_eq!(
        report.total_focus_ms,
        report.apps.iter().map(|app| app.focus_ms).sum::<i64>()
    );
}

#[test]
fn filters_background_only_and_preserves_history() {
    let (_temp, _path, mut conn) = database();
    let current = now("2026-12-24 12:00:00");
    for preset in presets() {
        let empty = build(&mut conn, preset, current).unwrap();
        assert!(empty.apps.is_empty());
        assert_eq!(empty.total_focus_ms, 0);
    }

    write(
        &mut conn,
        &[delta("exe:slack", "Slack", "2026-12-24", 0, 5_000)],
    )
    .unwrap();
    for preset in presets() {
        let report = build(&mut conn, preset, current).unwrap();
        assert_eq!(report.total_focus_ms, 0);
        assert!(report.apps.is_empty());
    }
    let stored: (i64, i64) = conn
        .query_row(
            "SELECT focus_ms, open_ms FROM usage_day
             WHERE app_id = (SELECT id FROM apps WHERE app_key = 'exe:slack')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, (0, 5_000));
}
