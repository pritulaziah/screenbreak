use super::super::{
    ErrorCode, Service, ShutdownHook, UsageError, load_enabled, register, spawn_worker_hook,
};
use super::{active, confirmed, enable, focus, observe, seed, sync, temp, today, worker};
use crate::usage::store::open;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn fatal_read_during_shutdown_skips_flush() {
    let (_temp, path) = temp();
    seed(&path, 1_000);
    let hook = Arc::new(ShutdownHook {
        entered: Barrier::new(2),
        resume: Barrier::new(2),
    });
    let spawn_hook = hook.clone();
    let service = Arc::new(Service::with_spawn(
        Some(path.clone()),
        Arc::new(move |dir, fatal| spawn_worker_hook(dir, fatal, spawn_hook.clone())),
    ));
    enable(&service);
    confirmed(&service, 1);
    let shutting_down = service.clone();
    let thread = thread::spawn(move || shutting_down.shutdown());
    hook.entered.wait();
    let schema = UsageError::new(ErrorCode::Schema);
    let started = Instant::now();
    assert_eq!(service.finish_report(Err(schema.clone())), Err(schema));
    assert!(started.elapsed() < Duration::from_secs(1));
    hook.resume.wait();
    thread.join().unwrap();
    assert_eq!(focus(&path), 1_000);
    service.shutdown();
    assert_eq!(focus(&path), 1_000);
}

#[test]
fn shutdown_flushes_confirmed_data_after_collector_failure() {
    let (_temp, path) = temp();
    let start = Instant::now();
    let mut worker = worker(&path, start);
    worker.change_enabled(true, start, today());
    worker.accept(active(0, 0));
    worker.accept(active(1_000, 1_000));
    assert!(!worker.tracker.confirmed().is_empty());

    worker.poll_collector();
    assert_eq!(worker.status().error.unwrap().code, ErrorCode::Collector);
    assert!(worker.store.is_none());
    assert!(!worker.tracker.confirmed().is_empty());

    worker.shutdown(start + Duration::from_secs(1), today());
    assert_eq!(focus(&path), 1_000);
    assert!(!worker.manual_active);
    assert!(worker.tracker.confirmed().is_empty());
}

#[test]
fn shutdown_flushes_confirmed_data_after_storage_failure() {
    let (_temp, path) = temp();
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
    assert!(worker.store.is_none());
    assert!(!worker.tracker.confirmed().is_empty());

    let conn = open(&path.join("usage.sqlite3")).unwrap();
    conn.execute("DROP TRIGGER reject_day", []).unwrap();
    drop(conn);
    worker.shutdown(start + Duration::from_secs(1), today());
    assert_eq!(focus(&path), 1_000);
    assert!(!worker.manual_active);
    assert!(worker.tracker.confirmed().is_empty());
}

#[test]
fn shutdown_does_not_reopen_after_fatal_storage_errors() {
    for code in [ErrorCode::Schema, ErrorCode::Corrupt] {
        let (_temp, path) = temp();
        seed(&path, 1_000);
        let start = Instant::now();
        let mut worker = worker(&path, start);
        worker.change_enabled(true, start, today());
        worker.accept(active(0, 0));
        worker.accept(active(1_000, 1_000));
        assert!(!worker.tracker.confirmed().is_empty());

        worker.stop_storage(UsageError::new(code));
        worker.shutdown(start + Duration::from_secs(1), today());
        assert_eq!(focus(&path), 1_000);
        assert!(worker.store.is_none());
        assert!(!worker.tracker.confirmed().is_empty());
    }
}

#[test]
fn shutdown_flushes_once() {
    let (_temp, path) = temp();
    let service = Arc::new(Service::start(Some(path.clone())));
    enable(&service);
    for second in 0..=61 {
        observe(&service, active(second * 1_000, 0));
    }
    sync(&service);
    let barrier = Arc::new(Barrier::new(3));
    let one = {
        let service = service.clone();
        let barrier = barrier.clone();
        thread::spawn(move || {
            barrier.wait();
            service.shutdown();
        })
    };
    let two = {
        let service = service.clone();
        let barrier = barrier.clone();
        thread::spawn(move || {
            barrier.wait();
            service.shutdown();
        })
    };
    barrier.wait();
    one.join().unwrap();
    two.join().unwrap();
    assert_eq!(focus(&path), 60_000);
    service.shutdown();
    assert_eq!(focus(&path), 60_000);
    assert!(load_enabled(&path));
}

#[test]
fn updater_cleanup_and_exit_share_shutdown() {
    let (_first_temp, first_path) = temp();
    let first_app = tauri::test::mock_app();
    let first = Arc::new(Service::start(Some(first_path.clone())));
    register(first_app.handle(), first.clone());
    enable(&first);
    for second in 0..=61 {
        observe(&first, active(second * 1_000, 0));
    }
    sync(&first);
    first_app.handle().cleanup_before_exit();
    assert!(first.status().is_err());
    assert_eq!(focus(&first_path), 60_000);
    first_app.handle().cleanup_before_exit();
    assert_eq!(focus(&first_path), 60_000);

    let (_second_temp, second_path) = temp();
    let second_app = tauri::test::mock_app();
    let second = Arc::new(Service::start(Some(second_path.clone())));
    register(second_app.handle(), second.clone());
    enable(&second);
    for second_index in 0..=61 {
        observe(&second, active(second_index * 1_000, 0));
    }
    sync(&second);
    second.shutdown();
    second_app.handle().cleanup_before_exit();
    assert!(second.status().is_err());
    assert_eq!(focus(&second_path), 60_000);
}
