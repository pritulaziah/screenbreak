use super::super::{ErrorCode, Request, Running, Service, TrackingState, UsageError};
use super::{active, focus, seed, sync, temp, today, worker};
use crate::usage::collector::Observation;
use crate::usage::report::Preset;
use crate::usage::store::open;
use rusqlite::{Connection, TransactionBehavior};
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn flushes_only_confirmed_time() {
    let (_temp, path) = temp();
    let start = Instant::now();
    let mut worker = worker(&path, start);
    worker.change_enabled(true, start, today());
    for second in 0..=61 {
        worker.accept(active(second * 1_000, 0));
    }
    assert!(worker.tracker.pending());
    worker.tick(start + Duration::from_secs(5), today());
    assert_eq!(focus(&path), 60_000);
    assert!(worker.status().pending);
    assert!(worker.status().has_history);

    worker.accept(Observation::Idle);
    assert!(!worker.tracker.pending());
    worker.accept(active(100_000, 100_000));
    worker.accept(active(101_000, 101_000));
    worker.change_enabled(false, start + Duration::from_secs(6), today());
    assert_eq!(focus(&path), 61_000);
    assert!(!worker.status().pending);
    worker.accept(active(102_000, 102_000));
    worker.shutdown(start + Duration::from_secs(7), today());
    assert_eq!(focus(&path), 61_000);
}

#[test]
fn interrupts_without_backfill() {
    let (_temp, path) = temp();
    let start = Instant::now();
    let mut worker = worker(&path, start);
    worker.change_enabled(true, start, today());
    worker.accept(active(0, 0));
    worker.accept(active(1_000, 0));
    worker.accept(Observation::Gap);
    assert_eq!(worker.status().state, TrackingState::Tracking);
    worker.accept(active(5_000, 5_000));
    worker.accept(active(6_000, 6_000));
    worker
        .flush(start + Duration::from_secs(5), today())
        .unwrap();
    assert_eq!(focus(&path), 2_000);

    for second in 7..=67 {
        worker.accept(active(second * 1_000, 6_000));
    }
    assert!(worker.tracker.pending());
    worker.accept(Observation::Idle);
    assert_eq!(worker.status().state, TrackingState::Idle);
    assert!(!worker.tracker.pending());
    worker.accept(active(400_000, 0));
    assert_eq!(worker.status().state, TrackingState::Idle);
    worker.accept(active(401_000, 401_000));
    worker.accept(active(402_000, 402_000));
    worker
        .flush(start + Duration::from_secs(6), today())
        .unwrap();
    assert_eq!(focus(&path), 63_000);
}

#[test]
fn retries_busy_then_pauses() {
    let (_temp, path) = temp();
    let start = Instant::now();
    let mut worker = worker(&path, start);
    worker.change_enabled(true, start, today());
    worker.accept(active(0, 0));
    worker.accept(active(1_000, 1_000));
    let mut blocker = open(&path.join("usage.sqlite3")).unwrap();
    let tx = blocker
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    assert_eq!(
        worker.flush(start, today()).unwrap_err().code,
        ErrorCode::Busy
    );
    assert!(worker.manual_active);
    assert_eq!(worker.tracker.confirmed().len(), 2);
    worker.tick(start + Duration::from_secs(4), today());
    worker.tick(start + Duration::from_secs(5), today());
    tx.rollback().unwrap();
    worker
        .flush(start + Duration::from_secs(10), today())
        .unwrap();
    assert_eq!(focus(&path), 1_000);
    assert!(worker.manual_active);
    assert!(worker.tracker.confirmed().is_empty());

    worker.accept(active(2_000, 2_000));
    worker.accept(active(3_000, 2_000));
    assert_eq!(
        worker
            .tracker
            .confirmed()
            .iter()
            .map(|row| row.focus_ms)
            .sum::<i64>(),
        2_000
    );
    let tx = blocker
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let first = start + Duration::from_secs(20);
    assert_eq!(
        worker.flush(first, today()).unwrap_err().code,
        ErrorCode::Busy
    );
    assert_eq!(
        worker
            .flush(first + Duration::from_secs(59), today())
            .unwrap_err()
            .code,
        ErrorCode::Busy
    );
    assert!(worker.manual_active);
    assert_eq!(
        worker
            .flush(first + Duration::from_secs(60), today())
            .unwrap_err()
            .code,
        ErrorCode::Busy
    );
    assert!(!worker.manual_active);
    assert_eq!(worker.status().state, TrackingState::Error);
    assert!(!worker.tracker.confirmed().is_empty());
    tx.rollback().unwrap();
    worker.change_enabled(true, first + Duration::from_secs(61), today());
    assert!(worker.manual_active);
    assert_eq!(focus(&path), 3_000);
}

#[test]
fn keeps_history_readable_after_storage_or_collector_failure() {
    let (_temp, path) = temp();
    seed(&path, 1_000);
    let start = Instant::now();
    let mut worker = worker(&path, start);
    worker.change_enabled(true, start, today());
    worker.accept(active(0, 0));
    worker.accept(active(1_000, 1_000));
    worker
        .store
        .as_ref()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_day BEFORE INSERT ON usage_day
         BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
        )
        .unwrap();
    assert_eq!(
        worker.flush(start, today()).unwrap_err().code,
        ErrorCode::Storage
    );
    assert!(!worker.manual_active);
    assert!(!worker.tracker.confirmed().is_empty());
    let conn = open(&path.join("usage.sqlite3")).unwrap();
    conn.execute("DROP TRIGGER reject_day", []).unwrap();
    drop(conn);
    worker.change_enabled(true, start + Duration::from_secs(1), today());
    assert!(worker.manual_active);
    assert_eq!(focus(&path), 2_000);

    worker.stop_with_error(UsageError::new(ErrorCode::Collector));
    assert!(!worker.manual_active);
    worker.fail_collector = true;
    worker.change_enabled(true, start + Duration::from_secs(2), today());
    assert_eq!(worker.status().error.unwrap().code, ErrorCode::Collector);
    worker.fail_collector = false;
    worker.change_enabled(true, start + Duration::from_secs(3), today());
    assert!(worker.manual_active);
    assert_eq!(focus(&path), 2_000);

    let (sender, receiver) = mpsc::channel();
    drop(receiver);
    let service = Service::with_spawn(
        Some(path.clone()),
        Arc::new(move |_, _| {
            Ok(Running {
                sender: sender.clone(),
                handle: thread::spawn(|| {}),
            })
        }),
    );
    let report = service.report(Preset::Days7).unwrap();
    assert_eq!(report.total_focus_ms, 2_000);
    service.shutdown();
}

#[test]
fn returns_fatal_read_errors_and_stops_writes() {
    let (_temp, path) = temp();
    seed(&path, 1_000);
    let service = Service::start(Some(path.clone()));
    sync(&service);
    let second = Connection::open(path.join("usage.sqlite3")).unwrap();
    second.pragma_update(None, "user_version", 3).unwrap();
    let error = service.report(Preset::Days7).unwrap_err();
    assert_eq!(error.code, ErrorCode::Schema);
    assert_eq!(service.status().unwrap_err().code, ErrorCode::Schema);
    assert_eq!(
        service.set_enabled(true).unwrap_err().code,
        ErrorCode::Schema
    );
    second.pragma_update(None, "user_version", 2).unwrap();
    service.shutdown();
    assert_eq!(focus(&path), 1_000);

    let start = Instant::now();
    let mut worker = worker(&path, start);
    worker.change_enabled(true, start, today());
    for second in 0..=61 {
        worker.accept(active(second * 1_000, 0));
    }
    let confirmed = worker.tracker.confirmed().len();
    worker.stop_storage(UsageError::new(ErrorCode::Schema));
    assert!(!worker.manual_active);
    assert!(!worker.tracker.pending());
    assert_eq!(worker.tracker.confirmed().len(), confirmed);
    assert!(worker.store.is_none());
    assert!(worker.flush(start, today()).is_err());
    worker.tick(
        start + Duration::from_secs(86_400),
        today().succ_opt().unwrap(),
    );
    worker.change_enabled(true, start, today());
    worker.shutdown(start, today());
    assert_eq!(focus(&path), 1_000);

    let other = Service::start(Some(path.clone()));
    let corrupt = UsageError::new(ErrorCode::Corrupt);
    assert_eq!(
        other.finish_report(Err(corrupt.clone())),
        Err(corrupt.clone())
    );
    assert_eq!(other.status().unwrap_err().code, ErrorCode::Corrupt);
    assert_eq!(
        other
            .finish_report(Err(UsageError::new(ErrorCode::Busy)))
            .unwrap_err()
            .code,
        ErrorCode::Busy
    );
    other.shutdown();
}

#[test]
fn returns_original_fatal_read_without_worker() {
    let (_temp, path) = temp();
    let calls = Arc::new(AtomicUsize::new(0));
    let spawn_calls = calls.clone();
    let missing = Service::with_spawn(
        Some(path.clone()),
        Arc::new(move |_, _| {
            spawn_calls.fetch_add(1, Ordering::SeqCst);
            Err(io::Error::other("spawn"))
        }),
    );
    let schema = UsageError::new(ErrorCode::Schema);
    let started = Instant::now();
    assert_eq!(missing.finish_report(Err(schema.clone())), Err(schema));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    missing.shutdown();

    let (sender, receiver) = mpsc::channel::<Request>();
    drop(receiver);
    let disconnected = Service::with_spawn(
        Some(path.clone()),
        Arc::new(move |_, _| {
            Ok(Running {
                sender: sender.clone(),
                handle: thread::spawn(|| {}),
            })
        }),
    );
    let corrupt = UsageError::new(ErrorCode::Corrupt);
    assert_eq!(
        disconnected.finish_report(Err(corrupt.clone())),
        Err(corrupt)
    );
    disconnected.shutdown();
}
