mod clock;
use super::{Delta, Sample, Tracker};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use std::collections::BTreeMap;

fn local(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f").unwrap()
}

fn sample(tick_ms: u64, input_ms: u64, local: NaiveDateTime, focus: Option<&str>) -> Sample {
    let open = BTreeMap::from([
        ("exe:chrome.exe".to_string(), "Chrome".to_string()),
        ("exe:slack.exe".to_string(), "Slack".to_string()),
    ]);
    Sample {
        tick_ms,
        input_ms,
        local,
        open,
        focus: focus.map(str::to_string),
    }
}

fn totals(rows: &[Delta], app_key: &str) -> (i64, i64) {
    rows.iter()
        .filter(|row| row.app_key == app_key)
        .fold((0, 0), |(focus, open), row| {
            (focus + row.focus_ms, open + row.open_ms)
        })
}

fn assert_daily_row(
    tracker: &Tracker,
    app_key: &str,
    date: NaiveDate,
    focus_ms: i64,
    open_ms: i64,
) {
    let rows: Vec<_> = tracker
        .confirmed()
        .iter()
        .filter(|row| row.app_key == app_key && row.date == date)
        .collect();
    assert_eq!(rows.len(), 1, "one daily row for {app_key} on {date}");
    assert_eq!((rows[0].focus_ms, rows[0].open_ms), (focus_ms, open_ms));
}

fn pause_tracker(input_at: u64) -> Tracker {
    let start = local("2026-12-24 12:00:00");
    let mut tracker = Tracker::default();
    tracker.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    let mut tick = 1_000;
    while tick < input_at {
        tracker.observe(sample(
            tick,
            0,
            start + Duration::milliseconds(tick as i64),
            Some("exe:chrome.exe"),
        ));
        tick += 1_000;
    }
    tracker.observe(sample(
        input_at,
        input_at,
        start + Duration::milliseconds(input_at as i64),
        Some("exe:chrome.exe"),
    ));
    tracker
}

#[test]
fn starts_at_first_sample() {
    let start = local("2026-12-24 12:00:00");
    let tick = 1_000_000;
    let mut recent = Tracker::default();
    recent.observe(sample(tick, tick - 59_000, start, Some("exe:chrome.exe")));
    assert!(recent.confirmed().is_empty());
    recent.observe(sample(
        tick + 1_000,
        tick - 59_000,
        start + Duration::seconds(1),
        Some("exe:chrome.exe"),
    ));
    assert_eq!(totals(recent.confirmed(), "exe:chrome.exe"), (1_000, 1_000));

    let mut idle = Tracker::default();
    idle.observe(sample(tick, tick - 301_000, start, Some("exe:chrome.exe")));
    idle.observe(sample(
        tick + 1_000,
        tick - 301_000,
        start + Duration::seconds(1),
        Some("exe:chrome.exe"),
    ));
    assert!(idle.confirmed().is_empty());
    assert!(idle.idle());
}

#[test]
fn counts_each_key_once() {
    let start = local("2026-12-24 12:00:00");
    let mut tracker = Tracker::default();
    tracker.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    for second in 1..=600 {
        let tick = second * 1_000;
        tracker.observe(sample(
            tick,
            tick,
            start + Duration::seconds(second as i64),
            Some("exe:chrome.exe"),
        ));
    }
    assert_eq!(
        totals(tracker.confirmed(), "exe:chrome.exe"),
        (600_000, 600_000)
    );
    assert_eq!(totals(tracker.confirmed(), "exe:slack.exe"), (0, 600_000));

    let mut unknown = Tracker::default();
    unknown.observe(sample(0, 0, start, None));
    unknown.observe(sample(1_000, 1_000, start + Duration::seconds(1), None));
    assert_eq!(totals(unknown.confirmed(), "exe:chrome.exe"), (0, 1_000));
    assert_eq!(totals(unknown.confirmed(), "exe:slack.exe"), (0, 1_000));
}

#[test]
fn resumes_at_input_time() {
    for (input_at, expected) in [
        (59_000, 59_000),
        (60_000, 60_000),
        (299_000, 299_000),
        (300_000, 60_000),
        (301_000, 60_000),
    ] {
        let tracker = pause_tracker(input_at);
        assert_eq!(
            totals(tracker.confirmed(), "exe:chrome.exe"),
            (expected, expected),
            "input at {input_at} ms"
        );
        assert_eq!(
            totals(tracker.confirmed(), "exe:slack.exe"),
            (0, expected),
            "background at {input_at} ms"
        );
    }

    let start = local("2026-12-24 12:00:00");
    let mut tracker = Tracker::default();
    tracker.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    for second in 1..=299 {
        let tick = second * 1_000;
        tracker.observe(sample(
            tick,
            0,
            start + Duration::seconds(second as i64),
            Some("exe:chrome.exe"),
        ));
    }
    tracker.observe(sample(
        300_500,
        299_999,
        start + Duration::milliseconds(300_500),
        Some("exe:chrome.exe"),
    ));
    assert_eq!(
        totals(tracker.confirmed(), "exe:chrome.exe"),
        (300_500, 300_500)
    );
}

#[test]
fn keeps_original_windows() {
    let start = local("2026-12-24 12:00:00");
    let mut tracker = Tracker::default();
    tracker.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    for second in 1..120 {
        let tick = second * 1_000;
        tracker.observe(sample(
            tick,
            0,
            start + Duration::seconds(second as i64),
            Some("exe:chrome.exe"),
        ));
    }
    tracker.observe(sample(
        120_000,
        120_000,
        start + Duration::seconds(120),
        Some("exe:slack.exe"),
    ));
    tracker.observe(sample(
        121_000,
        120_000,
        start + Duration::seconds(121),
        Some("exe:slack.exe"),
    ));
    assert_eq!(
        totals(tracker.confirmed(), "exe:chrome.exe"),
        (120_000, 121_000)
    );
    assert_eq!(
        totals(tracker.confirmed(), "exe:slack.exe"),
        (1_000, 121_000)
    );

    let mut focus_change = Tracker::default();
    focus_change.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    for second in 1..=61 {
        let tick = second * 1_000;
        focus_change.observe(sample(
            tick,
            0,
            start + Duration::seconds(second as i64),
            Some("exe:slack.exe"),
        ));
    }
    assert!(focus_change.pending());
}

#[test]
fn interrupt_discards_only_pending() {
    let start = local("2026-12-24 12:00:00");
    let mut tracker = Tracker::default();
    tracker.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    for second in 1..=61 {
        let tick = second * 1_000;
        tracker.observe(sample(
            tick,
            0,
            start + Duration::seconds(second as i64),
            Some("exe:chrome.exe"),
        ));
    }
    assert_eq!(
        totals(tracker.confirmed(), "exe:chrome.exe"),
        (60_000, 60_000)
    );
    assert!(tracker.pending());

    tracker.observe(sample(
        64_000,
        0,
        start + Duration::seconds(64),
        Some("exe:chrome.exe"),
    ));
    assert!(tracker.pending());
    assert_eq!(
        totals(tracker.confirmed(), "exe:chrome.exe"),
        (60_000, 60_000)
    );

    tracker.observe(sample(
        68_001,
        0,
        start + Duration::milliseconds(68_001),
        Some("exe:chrome.exe"),
    ));
    assert!(!tracker.pending());
    assert_eq!(
        totals(tracker.confirmed(), "exe:chrome.exe"),
        (60_000, 60_000)
    );

    tracker.interrupt();
    assert!(!tracker.pending());
    assert_eq!(
        totals(tracker.confirmed(), "exe:chrome.exe"),
        (60_000, 60_000)
    );
    let confirmed = tracker.confirmed().len();
    tracker.committed();
    assert!(tracker.confirmed().is_empty());
    assert_eq!(confirmed, 2);
}
