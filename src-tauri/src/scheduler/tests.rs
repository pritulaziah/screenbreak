use super::*;
use std::time::UNIX_EPOCH;

fn scheduler() -> Scheduler {
    Scheduler::new(Settings::default())
}

#[test]
fn microbreak_cycle() {
    let mut scheduler = scheduler();
    let now = UNIX_EPOCH + Duration::from_secs(1_000);

    for _ in 0..600 {
        scheduler.tick(now);
    }

    let snapshot = scheduler.snapshot();
    assert_eq!(snapshot.phase, Phase::Break);
    assert_eq!(snapshot.kind, BreakKind::Micro);
    assert_eq!(snapshot.remaining, 20);
    assert_eq!(snapshot.duration, 20);

    for _ in 0..20 {
        scheduler.tick(now);
    }

    assert_eq!(scheduler.snapshot().phase, Phase::Idle);
    assert_eq!(scheduler.snapshot().breaks_done, 1);
}

#[test]
fn every_third_break_is_long() {
    let mut scheduler = scheduler();

    for _ in 0..2 {
        scheduler.show_now();
        scheduler.end_break();
    }

    scheduler.show_now();
    assert_eq!(scheduler.snapshot().kind, BreakKind::Long);
}

#[test]
fn snooze_postpones_without_counting_break() {
    let mut scheduler = scheduler();

    scheduler.show_now();
    scheduler.snooze(5);

    let snapshot = scheduler.snapshot();
    assert_eq!(snapshot.phase, Phase::Idle);
    assert_eq!(snapshot.next_in, 300);
    assert_eq!(snapshot.breaks_done, 0);
}

#[test]
fn show_now_clears_the_pause() {
    let mut scheduler = scheduler();
    let now = SystemTime::now();

    scheduler.toggle_pause(now);
    assert!(scheduler.snapshot().paused);

    scheduler.show_now();

    let snapshot = scheduler.snapshot();
    assert!(!snapshot.paused);
    assert_eq!(snapshot.phase, Phase::Break);
    assert_eq!(snapshot.remaining, 20);
}

#[test]
fn show_now_is_ignored_during_a_break() {
    let mut scheduler = scheduler();

    scheduler.show_now();
    let remaining = scheduler.snapshot().remaining;
    scheduler.show_now();

    assert_eq!(scheduler.snapshot().remaining, remaining);
}

#[test]
fn snooze_clears_a_pause() {
    let mut scheduler = scheduler();
    let now = SystemTime::now();

    scheduler.toggle_pause(now);
    scheduler.snooze(5);

    let snapshot = scheduler.snapshot();
    assert!(!snapshot.paused);
    assert_eq!(snapshot.next_in, 300);
}

#[test]
fn skip_advances_the_long_break_cadence() {
    let mut scheduler = scheduler();

    scheduler.show_now();
    scheduler.skip();
    scheduler.show_now();
    scheduler.skip();
    scheduler.show_now();

    assert_eq!(scheduler.snapshot().kind, BreakKind::Long);
}

#[test]
fn format_clock_uses_minutes_and_seconds() {
    assert_eq!(format_clock(5), "00:05");
    assert_eq!(format_clock(65), "01:05");
    assert_eq!(format_clock(600), "10:00");
}

#[test]
fn pause_stops_the_countdown() {
    let mut scheduler = scheduler();
    let now = SystemTime::now();
    let before = scheduler.snapshot().next_in;

    scheduler.toggle_pause(now);
    for _ in 0..10 {
        scheduler.tick(now + Duration::from_secs(1));
    }

    assert_eq!(scheduler.snapshot().next_in, before);

    scheduler.toggle_pause(now + Duration::from_secs(2));
    scheduler.tick(now + Duration::from_secs(3));

    assert_eq!(scheduler.snapshot().next_in, before - 1);
}

#[test]
fn a_duration_change_does_not_reset_the_interval() {
    let mut scheduler = scheduler();
    let before = scheduler.snapshot().next_in;
    let settings = Settings {
        microbreak_duration_sec: 45,
        ..Settings::default()
    };

    scheduler.update_settings(settings);

    assert_eq!(scheduler.snapshot().next_in, before);
}

#[test]
fn a_longer_duration_extends_the_running_break() {
    let mut scheduler = scheduler();
    scheduler.show_now();
    scheduler.tick(SystemTime::now());

    let before = scheduler.snapshot();
    let settings = Settings {
        microbreak_duration_sec: before.duration + 10,
        ..Settings::default()
    };

    scheduler.update_settings(settings);

    let after = scheduler.snapshot();
    assert_eq!(after.duration, before.duration + 10);
    assert_eq!(after.remaining, before.remaining + 10);
}

#[test]
fn revision_advances_on_tick_and_actions() {
    let mut scheduler = scheduler();
    let start = scheduler.snapshot().revision;

    scheduler.tick(SystemTime::now());
    let after_tick = scheduler.snapshot().revision;
    assert!(after_tick > start);

    scheduler.show_now();
    assert!(scheduler.snapshot().revision > after_tick);
}
