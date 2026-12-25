mod runtime;

use super::super::collector::Collector;
use super::super::store;
use super::super::tracker::Tracker;
use super::super::{ErrorCode, UsageError, UsageResult};
#[cfg(test)]
use super::ShutdownHook;
use super::{TrackingState, TrackingStatus, is_fatal, load_enabled, save_enabled};
use chrono::{Local, NaiveDate};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub(super) struct Worker {
    dir: Option<PathBuf>,
    fatal_read: Arc<Mutex<Option<UsageError>>>,
    pub(super) tracker: Tracker,
    pub(super) store: Option<Connection>,
    collector: Option<Collector>,
    enabled: bool,
    state: TrackingState,
    error: Option<UsageError>,
    has_history: bool,
    last_poll: Instant,
    last_flush: Instant,
    date: NaiveDate,
    busy_since: Option<Instant>,
    #[cfg(test)]
    pub(super) manual_active: bool,
    #[cfg(test)]
    pub(super) fail_collector: bool,
    #[cfg(test)]
    pub(super) shutdown_hook: Option<Arc<ShutdownHook>>,
}

impl Worker {
    pub(super) fn new(dir: Option<PathBuf>, fatal_read: Arc<Mutex<Option<UsageError>>>) -> Self {
        let now = Instant::now();
        let today = Local::now().date_naive();
        let mut worker = Self::base(dir, fatal_read, now, today);
        let _ = worker.reopen(today);
        worker
    }

    #[cfg(test)]
    pub(super) fn at(
        dir: Option<PathBuf>,
        fatal_read: Arc<Mutex<Option<UsageError>>>,
        now: Instant,
        today: NaiveDate,
    ) -> Self {
        let mut worker = Self::base(dir, fatal_read, now, today);
        let _ = worker.reopen_at(now, today);
        worker
    }

    fn base(
        dir: Option<PathBuf>,
        fatal_read: Arc<Mutex<Option<UsageError>>>,
        now: Instant,
        today: NaiveDate,
    ) -> Self {
        let enabled = dir.as_deref().is_some_and(load_enabled);
        Self {
            dir,
            fatal_read,
            tracker: Tracker::default(),
            store: None,
            collector: None,
            enabled,
            state: if enabled {
                TrackingState::Tracking
            } else {
                TrackingState::Off
            },
            error: None,
            has_history: false,
            last_poll: now,
            last_flush: now,
            date: today,
            busy_since: None,
            #[cfg(test)]
            manual_active: false,
            #[cfg(test)]
            fail_collector: false,
            #[cfg(test)]
            shutdown_hook: None,
        }
    }

    pub(super) fn status(&self) -> TrackingStatus {
        TrackingStatus {
            enabled: self.enabled,
            state: self.state,
            pending: self.tracker.pending(),
            has_history: self.has_history,
            error: self.error.clone(),
        }
    }

    fn fatal(&self) -> Option<UsageError> {
        self.fatal_read.lock().unwrap().clone()
    }

    #[cfg(test)]
    fn manual_collecting(&self) -> bool {
        self.manual_active
    }

    #[cfg(not(test))]
    fn manual_collecting(&self) -> bool {
        false
    }

    fn collecting(&self) -> bool {
        self.enabled && (self.collector.is_some() || self.manual_collecting())
    }

    fn stop_collecting(&mut self) {
        self.collector = None;
        self.tracker.interrupt();
        self.busy_since = None;
        #[cfg(test)]
        {
            self.manual_active = false;
        }
    }

    pub(super) fn stop_with_error(&mut self, error: UsageError) {
        if is_fatal(&error) {
            self.stop_storage(error);
            return;
        }
        self.stop_collecting();
        self.store = None;
        self.error = Some(error);
        self.state = TrackingState::Error;
    }

    pub(super) fn stop_storage(&mut self, error: UsageError) {
        if is_fatal(&error) {
            let mut fatal = self.fatal_read.lock().unwrap();
            if fatal.is_none() {
                *fatal = Some(error.clone());
            }
        }
        self.stop_collecting();
        self.store = None;
        self.error = Some(error);
        self.state = TrackingState::Error;
    }

    #[cfg(test)]
    fn create_collector(&mut self) -> UsageResult<()> {
        if self.fail_collector {
            Err(UsageError::new(ErrorCode::Collector))
        } else {
            self.manual_active = true;
            Ok(())
        }
    }

    #[cfg(not(test))]
    fn create_collector(&mut self) -> UsageResult<()> {
        self.collector = Some(Collector::new()?);
        Ok(())
    }

    fn apply_mode(&mut self, now: Instant) -> UsageResult<()> {
        if !self.enabled {
            self.stop_collecting();
            self.error = None;
            self.state = TrackingState::Off;
            return Ok(());
        }
        if let Err(error) = self.create_collector() {
            self.stop_collecting();
            self.error = Some(error.clone());
            self.state = TrackingState::Error;
            return Err(error);
        }
        self.error = None;
        self.state = TrackingState::Tracking;
        self.last_poll = now;
        self.busy_since = None;
        Ok(())
    }

    fn reopen(&mut self, today: NaiveDate) -> UsageResult<()> {
        self.reopen_at(Instant::now(), today)
    }

    fn reopen_at(&mut self, now: Instant, today: NaiveDate) -> UsageResult<()> {
        if let Some(error) = self.fatal() {
            self.stop_storage(error.clone());
            return Err(error);
        }
        self.stop_collecting();
        self.store = None;
        let result = (|| {
            let dir = self
                .dir
                .as_deref()
                .ok_or_else(|| UsageError::new(ErrorCode::Storage))?;
            let mut conn = store::open(&dir.join("usage.sqlite3"))?;
            if !self.tracker.confirmed().is_empty() {
                store::write(&mut conn, self.tracker.confirmed())?;
                self.tracker.committed();
            }
            let has_history = store::has_history(&conn)?;
            self.store = Some(conn);
            self.has_history = has_history;
            self.date = today;
            self.last_flush = now;
            self.error = None;
            Ok(())
        })();
        if let Err(error) = &result {
            if is_fatal(error) {
                self.stop_storage(error.clone());
            } else {
                self.stop_with_error(error.clone());
            }
            return result;
        }
        self.apply_mode(now)
    }

    pub(super) fn change_enabled(
        &mut self,
        desired: bool,
        now: Instant,
        today: NaiveDate,
    ) -> TrackingStatus {
        if let Some(error) = self.fatal() {
            self.stop_storage(error);
            return self.status();
        }
        let healthy =
            self.store.is_some() && self.error.is_none() && (!self.enabled || self.collecting());
        if desired == self.enabled {
            if healthy {
                return self.status();
            }
            let _ = self.reopen_at(now, today);
            return self.status();
        }

        self.stop_collecting();
        let saved = self.dir.as_deref().map_or_else(
            || Err(UsageError::new(ErrorCode::Storage)),
            |dir| save_enabled(dir, desired),
        );
        if let Err(error) = saved {
            if !desired && self.store.is_some() {
                let _ = self.flush(now, today);
            }
            if self.fatal().is_some() {
                return self.status();
            }
            self.error = Some(error);
            self.state = TrackingState::Error;
            return self.status();
        }
        self.enabled = desired;
        let _ = self.reopen_at(now, today);
        self.status()
    }
}
