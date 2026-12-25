use super::super::Tracker;
use super::{assert_daily_row, local, sample, totals};
use chrono::{Duration, NaiveDate};

#[test]
fn splits_pending_at_midnight() {
    let start = local("2026-12-24 23:58:00");
    let mut tracker = Tracker::default();
    tracker.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    for second in 1..240 {
        let tick = second * 1_000;
        tracker.observe(sample(
            tick,
            0,
            start + Duration::seconds(second as i64),
            Some("exe:chrome.exe"),
        ));
    }
    tracker.observe(sample(
        240_000,
        240_000,
        start + Duration::seconds(240),
        Some("exe:chrome.exe"),
    ));
    for date in [
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
        NaiveDate::from_ymd_opt(2026, 12, 25).unwrap(),
    ] {
        assert_daily_row(&tracker, "exe:chrome.exe", date, 120_000, 120_000);
        assert_daily_row(&tracker, "exe:slack.exe", date, 0, 120_000);
    }

    let start = local("2026-12-24 23:59:59.750");
    let mut fractional = Tracker::default();
    fractional.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    fractional.observe(sample(
        1_000,
        500,
        local("2026-12-25 00:00:00.750"),
        Some("exe:chrome.exe"),
    ));
    for (date, focus_ms, open_ms) in [
        (NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(), 250, 250),
        (NaiveDate::from_ymd_opt(2026, 12, 25).unwrap(), 750, 750),
    ] {
        assert_daily_row(&fractional, "exe:chrome.exe", date, focus_ms, open_ms);
        assert_daily_row(&fractional, "exe:slack.exe", date, 0, open_ms);
    }
}

#[test]
fn does_not_split_at_hour_boundaries() {
    let start = local("2026-12-24 12:59:59.500");
    let date = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    let mut tracker = Tracker::default();
    tracker.observe(sample(0, 0, start, Some("exe:chrome.exe")));
    tracker.observe(sample(
        1_000,
        1_000,
        local("2026-12-24 13:00:00.500"),
        Some("exe:chrome.exe"),
    ));

    assert_daily_row(&tracker, "exe:chrome.exe", date, 1_000, 1_000);
    assert_daily_row(&tracker, "exe:slack.exe", date, 0, 1_000);
}

#[test]
fn uses_elapsed_time_across_clock_changes() {
    let mut repeated = Tracker::default();
    repeated.observe(sample(
        0,
        0,
        local("2026-11-01 01:59:59"),
        Some("exe:chrome.exe"),
    ));
    repeated.observe(sample(
        1_000,
        1_000,
        local("2026-11-01 01:00:00"),
        Some("exe:chrome.exe"),
    ));
    repeated.observe(sample(
        2_000,
        2_000,
        local("2026-11-01 01:00:01"),
        Some("exe:chrome.exe"),
    ));
    assert_eq!(
        totals(repeated.confirmed(), "exe:chrome.exe"),
        (2_000, 2_000)
    );
    let repeated_date = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    assert_daily_row(&repeated, "exe:chrome.exe", repeated_date, 2_000, 2_000);
    assert_daily_row(&repeated, "exe:slack.exe", repeated_date, 0, 2_000);

    let mut jumped = Tracker::default();
    jumped.observe(sample(
        0,
        0,
        local("2026-12-24 12:00:00"),
        Some("exe:chrome.exe"),
    ));
    jumped.observe(sample(
        1_000,
        1_000,
        local("2026-12-24 13:00:00"),
        Some("exe:chrome.exe"),
    ));
    jumped.observe(sample(
        2_000,
        2_000,
        local("2026-12-24 13:00:01"),
        Some("exe:chrome.exe"),
    ));
    assert_eq!(totals(jumped.confirmed(), "exe:chrome.exe"), (2_000, 2_000));
    let jumped_date = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    assert_daily_row(&jumped, "exe:chrome.exe", jumped_date, 2_000, 2_000);
    assert_daily_row(&jumped, "exe:slack.exe", jumped_date, 0, 2_000);

    let mut zone = Tracker::default();
    zone.observe(sample(
        0,
        0,
        local("2026-12-24 12:00:00"),
        Some("exe:chrome.exe"),
    ));
    zone.observe(sample(
        1_000,
        1_000,
        local("2026-12-24 11:00:00"),
        Some("exe:chrome.exe"),
    ));
    zone.observe(sample(
        2_000,
        2_000,
        local("2026-12-24 11:00:01"),
        Some("exe:chrome.exe"),
    ));
    assert_eq!(totals(zone.confirmed(), "exe:chrome.exe"), (2_000, 2_000));
    let zone_date = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    assert_daily_row(&zone, "exe:chrome.exe", zone_date, 2_000, 2_000);
    assert_daily_row(&zone, "exe:slack.exe", zone_date, 0, 2_000);
}
