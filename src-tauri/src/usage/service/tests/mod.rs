mod shutdown;
mod worker;

use super::{
    ErrorCode, Request, Service, TrackingState, TrackingStatus, Worker, load_enabled, save_enabled,
    spawn_worker,
};
use crate::usage::collector::Observation;
use crate::usage::report::Preset;
use crate::usage::store::{open, reader, write};
use crate::usage::tracker::{Delta, Sample};
use chrono::{Duration as ChronoDuration, NaiveDate, NaiveDateTime};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
}

fn now() -> NaiveDateTime {
    today().and_hms_opt(12, 0, 0).unwrap()
}

fn temp() -> (TempDir, PathBuf) {
    let temp = tempdir().unwrap();
    let path = temp.path().join("data");
    (temp, path)
}

fn active(tick_ms: u64, input_ms: u64) -> Observation {
    let local = NaiveDateTime::parse_from_str("2026-12-24 12:00:00", "%Y-%m-%d %H:%M:%S").unwrap()
        + ChronoDuration::milliseconds(tick_ms as i64);
    Observation::Active(Sample {
        tick_ms,
        input_ms,
        local,
        open: BTreeMap::from([
            ("exe:chrome.exe".to_string(), "Chrome".to_string()),
            ("exe:slack.exe".to_string(), "Slack".to_string()),
        ]),
        focus: Some("exe:chrome.exe".to_string()),
    })
}

fn delta(focus_ms: i64) -> Delta {
    Delta {
        app_key: "exe:old.exe".to_string(),
        name: "Old".to_string(),
        date: today(),
        focus_ms,
        open_ms: focus_ms,
    }
}

fn seed(path: &Path, focus_ms: i64) {
    let mut conn = open(&path.join("usage.sqlite3")).unwrap();
    write(&mut conn, &[delta(focus_ms)]).unwrap();
}

fn focus(path: &Path) -> i64 {
    let mut conn = reader(&path.join("usage.sqlite3")).unwrap();
    crate::usage::report::build(&mut conn, Preset::Days7, now())
        .unwrap()
        .total_focus_ms
}

fn enable(service: &Service) {
    let status = service.set_enabled(true).unwrap();
    assert_eq!(status.error, None);
    assert!(status.enabled);
}

fn observe(service: &Service, observation: Observation) {
    service
        .ensure_worker()
        .unwrap()
        .send(Request::Observe(observation))
        .unwrap();
}

fn sync(service: &Service) -> TrackingStatus {
    service.status().unwrap()
}

fn confirmed(service: &Service, seconds: u64) {
    observe(service, active(0, 0));
    for second in 1..=seconds {
        let tick = second * 1_000;
        observe(service, active(tick, tick));
    }
    sync(service);
}

fn worker(path: &Path, at: Instant) -> Worker {
    Worker::at(
        Some(path.to_path_buf()),
        Arc::new(Mutex::new(None)),
        at,
        today(),
    )
}

#[test]
fn defaults_off_and_restores_choice() {
    let (_temp, path) = temp();
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("settings.json"), b"{\"theme\":\"night\"}").unwrap();
    assert!(!load_enabled(&path));
    save_enabled(&path, true).unwrap();
    assert!(load_enabled(&path));
    fs::write(path.join("tracking.json"), b"broken").unwrap();
    assert!(!load_enabled(&path));
    assert_eq!(
        fs::read_to_string(path.join("settings.json")).unwrap(),
        "{\"theme\":\"night\"}"
    );

    save_enabled(&path, false).unwrap();
    let service = Service::start(Some(path.clone()));
    let status = sync(&service);
    assert!(!status.enabled);
    assert_eq!(status.state, TrackingState::Off);
    assert!(!status.has_history);
    service.shutdown();

    save_enabled(&path, true).unwrap();
    let service = Service::start(Some(path.clone()));
    assert!(sync(&service).enabled);
    for second in 0..=61 {
        observe(&service, active(second * 1_000, 0));
    }
    assert!(sync(&service).pending);
    let status = service.set_enabled(true).unwrap();
    assert!(status.pending);
    service.shutdown();
    let restored = Service::start(Some(path.clone()));
    assert!(sync(&restored).enabled);
    restored.shutdown();
}

#[test]
fn stops_even_when_save_fails() {
    let (_temp, path) = temp();
    let service = Service::start(Some(path.clone()));
    fs::create_dir_all(path.join("tracking.json.tmp")).unwrap();
    let status = service.set_enabled(true).unwrap();
    assert!(!status.enabled);
    assert_eq!(status.error.unwrap().code, ErrorCode::Storage);
    observe(&service, active(0, 0));
    observe(&service, active(1_000, 1_000));
    fs::remove_dir(path.join("tracking.json.tmp")).unwrap();
    enable(&service);
    confirmed(&service, 2);

    fs::create_dir_all(path.join("tracking.json.tmp")).unwrap();
    let status = service.set_enabled(false).unwrap();
    assert!(status.enabled);
    assert_eq!(status.state, TrackingState::Error);
    assert_eq!(status.error.unwrap().code, ErrorCode::Storage);
    observe(&service, active(10_000, 10_000));
    observe(&service, active(11_000, 11_000));
    assert_eq!(focus(&path), 2_000);
    fs::remove_dir(path.join("tracking.json.tmp")).unwrap();
    service.shutdown();
    assert_eq!(focus(&path), 2_000);
    assert!(load_enabled(&path));
}

#[test]
fn reopens_history_while_off() {
    let (_temp, path) = temp();
    seed(&path, 1_000);
    save_enabled(&path, false).unwrap();
    let offline = path.with_extension("offline");
    fs::rename(&path, &offline).unwrap();
    fs::write(&path, b"blocked").unwrap();
    let service = Service::start(Some(path.clone()));
    assert_eq!(sync(&service).error.unwrap().code, ErrorCode::Storage);
    fs::remove_file(&path).unwrap();
    fs::rename(&offline, &path).unwrap();
    let before = fs::read(path.join("tracking.json")).unwrap();
    let status = service.set_enabled(false).unwrap();
    assert!(!status.enabled);
    assert_eq!(status.state, TrackingState::Off);
    assert_eq!(status.error, None);
    assert!(status.has_history);
    assert_eq!(service.report(Preset::Days7).unwrap().total_focus_ms, 1_000);
    assert_eq!(fs::read(path.join("tracking.json")).unwrap(), before);
    service.shutdown();

    let (_empty_temp, empty) = temp();
    let empty_service = Service::start(Some(empty.clone()));
    assert!(!sync(&empty_service).has_history);
    empty_service.shutdown();
}

#[test]
fn retries_failed_spawn_once() {
    let (_temp, path) = temp();
    let calls = Arc::new(AtomicUsize::new(0));
    let fail = Arc::new(AtomicBool::new(true));
    let spawn_calls = calls.clone();
    let spawn_fail = fail.clone();
    let service = Arc::new(Service::with_spawn(
        Some(path.clone()),
        Arc::new(move |dir, fatal| {
            spawn_calls.fetch_add(1, Ordering::SeqCst);
            if spawn_fail.load(Ordering::SeqCst) {
                Err(io::Error::other("spawn"))
            } else {
                thread::sleep(Duration::from_millis(100));
                spawn_worker(dir, fatal)
            }
        }),
    ));
    assert_eq!(service.status().unwrap_err().code, ErrorCode::Collector);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    fail.store(false, Ordering::SeqCst);
    let first = service.clone();
    let second = service.clone();
    let one = thread::spawn(move || first.status());
    let two = thread::spawn(move || second.status());
    one.join().unwrap().unwrap();
    two.join().unwrap().unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    service.shutdown();
    let before = calls.load(Ordering::SeqCst);
    assert!(service.status().is_err());
    assert_eq!(calls.load(Ordering::SeqCst), before);

    for enabled in [false, true] {
        let (_temp, path) = temp();
        save_enabled(&path, enabled).unwrap();
        let fail = Arc::new(AtomicBool::new(true));
        let spawn_fail = fail.clone();
        let service = Service::with_spawn(
            Some(path.clone()),
            Arc::new(move |dir, fatal| {
                if spawn_fail.load(Ordering::SeqCst) {
                    Err(io::Error::other("spawn"))
                } else {
                    spawn_worker(dir, fatal)
                }
            }),
        );
        fail.store(false, Ordering::SeqCst);
        let status = service.set_enabled(enabled).unwrap();
        assert_eq!(status.enabled, enabled);
        service.shutdown();
        assert!(service.set_enabled(enabled).is_err());
    }
}

#[test]
fn preserves_daily_history_on_start_and_date_change() {
    let (_temp, path) = temp();
    let mut conn = open(&path.join("usage.sqlite3")).unwrap();
    for date in ["2025-11-30", "2025-12-01"] {
        write(
            &mut conn,
            &[Delta {
                date: NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap(),
                ..delta(1_000)
            }],
        )
        .unwrap();
    }
    let apps_before: Vec<(i64, String, String)> = conn
        .prepare("SELECT id, app_key, name FROM apps ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let days_before: Vec<(String, i64, i64, i64)> = conn
        .prepare(
            "SELECT local_date, app_id, focus_ms, open_ms
             FROM usage_day ORDER BY local_date, app_id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    drop(conn);

    let start = Instant::now();
    let mut worker = worker(&path, start);
    let next_day = today().succ_opt().unwrap();
    worker.tick(start + Duration::from_secs(1), next_day);
    worker
        .flush(start + Duration::from_secs(2), next_day)
        .unwrap();

    let conn = worker.store.as_ref().unwrap();
    let version: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
    let apps_after: Vec<(i64, String, String)> = conn
        .prepare("SELECT id, app_key, name FROM apps ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let days_after: Vec<(String, i64, i64, i64)> = conn
        .prepare(
            "SELECT local_date, app_id, focus_ms, open_ms
             FROM usage_day ORDER BY local_date, app_id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(apps_after, apps_before);
    assert_eq!(days_after, days_before);
    let missed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM usage_day WHERE local_date = ?1",
            [next_day.format("%Y-%m-%d").to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(missed, 0);
}
