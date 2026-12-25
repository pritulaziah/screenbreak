use super::super::super::collector::{Collector, Observation};
use super::super::super::store;
use super::super::super::{ErrorCode, UsageError, UsageResult};
use super::super::{BUSY_LIMIT, FLUSH_INTERVAL, POLL_INTERVAL, Request, TrackingState, is_fatal};
use super::Worker;
use chrono::{Local, NaiveDate};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

impl Worker {
    pub(in crate::usage::service) fn flush(
        &mut self,
        now: Instant,
        today: NaiveDate,
    ) -> UsageResult<()> {
        self.last_flush = now;
        if let Some(error) = self.fatal() {
            self.stop_storage(error.clone());
            return Err(error);
        }
        if self.tracker.confirmed().is_empty() {
            self.date = today;
            return Ok(());
        }
        let result = match self.store.as_mut() {
            Some(conn) => store::write(conn, self.tracker.confirmed()),
            None => Err(self
                .error
                .clone()
                .unwrap_or_else(|| UsageError::new(ErrorCode::Storage))),
        };
        if let Err(error) = result {
            return Err(self.write_failed(error, now));
        }

        self.tracker.committed();
        self.date = today;
        self.busy_since = None;
        if let Some(conn) = self.store.as_ref() {
            match store::has_history(conn) {
                Ok(has_history) => self.has_history = has_history,
                Err(error) => return Err(self.write_failed(error, now)),
            }
        }
        if self
            .error
            .as_ref()
            .is_some_and(|error| error.code == ErrorCode::Busy)
        {
            self.error = None;
            if self.collecting() {
                self.state = if self.tracker.idle() {
                    TrackingState::Idle
                } else {
                    TrackingState::Tracking
                };
            }
        }
        Ok(())
    }

    fn write_failed(&mut self, error: UsageError, now: Instant) -> UsageError {
        if error.code == ErrorCode::Busy {
            let first = *self.busy_since.get_or_insert(now);
            self.error = Some(error.clone());
            self.state = TrackingState::Error;
            if now.saturating_duration_since(first) >= BUSY_LIMIT {
                self.stop_with_error(error.clone());
            }
            return error;
        }
        if is_fatal(&error) {
            self.stop_storage(error.clone());
        } else {
            self.stop_with_error(error.clone());
        }
        error
    }

    pub(in crate::usage::service) fn accept(&mut self, observation: Observation) {
        if let Some(error) = self.fatal() {
            self.stop_storage(error);
            return;
        }
        if !self.collecting() {
            return;
        }
        let busy = self
            .error
            .as_ref()
            .is_some_and(|error| error.code == ErrorCode::Busy);
        match observation {
            Observation::Active(sample) => {
                self.tracker.observe(sample);
                if !busy {
                    self.state = if self.tracker.idle() {
                        TrackingState::Idle
                    } else {
                        TrackingState::Tracking
                    };
                }
            }
            Observation::Idle => {
                self.tracker.interrupt();
                if !busy {
                    self.state = TrackingState::Idle;
                }
            }
            Observation::Gap => {
                self.tracker.interrupt();
                if !busy {
                    self.state = TrackingState::Tracking;
                }
            }
        }
    }

    pub(in crate::usage::service) fn poll_collector(&mut self) {
        if let Some(error) = self.fatal() {
            self.stop_storage(error);
            return;
        }
        let result = self
            .collector
            .as_mut()
            .ok_or_else(|| UsageError::new(ErrorCode::Collector))
            .and_then(Collector::poll);
        match result {
            Ok(observation) => self.accept(observation),
            Err(_) => self.stop_with_error(UsageError::new(ErrorCode::Collector)),
        }
    }

    pub(in crate::usage::service) fn tick(&mut self, now: Instant, today: NaiveDate) {
        if let Some(error) = self.fatal() {
            self.stop_storage(error);
            return;
        }
        if self.date != today {
            let _ = self.flush(now, today);
        }
        if !cfg!(test)
            && self.collecting()
            && now.saturating_duration_since(self.last_poll) >= POLL_INTERVAL
        {
            self.last_poll = now;
            self.poll_collector();
        }
        if self.store.is_some()
            && (!self.tracker.confirmed().is_empty() || self.date != today)
            && now.saturating_duration_since(self.last_flush) >= FLUSH_INTERVAL
        {
            let _ = self.flush(now, today);
        }
    }

    fn next_timeout(&self, now: Instant) -> Duration {
        let mut timeout = POLL_INTERVAL;
        if !cfg!(test) && self.collecting() {
            timeout = timeout.min((self.last_poll + POLL_INTERVAL).saturating_duration_since(now));
        }
        if self.store.is_some() && !self.tracker.confirmed().is_empty() {
            timeout =
                timeout.min((self.last_flush + FLUSH_INTERVAL).saturating_duration_since(now));
        }
        timeout
    }

    pub(in crate::usage::service) fn shutdown(&mut self, now: Instant, today: NaiveDate) {
        self.stop_collecting();
        #[cfg(test)]
        if let Some(hook) = &self.shutdown_hook {
            hook.entered.wait();
            hook.resume.wait();
        }
        if let Some(error) = self.fatal() {
            self.stop_storage(error);
            return;
        }
        if self.store.is_none() && !self.tracker.confirmed().is_empty() {
            let opened = self
                .dir
                .as_deref()
                .ok_or_else(|| UsageError::new(ErrorCode::Storage))
                .and_then(|dir| store::open(&dir.join("usage.sqlite3")));
            match opened {
                Ok(conn) => self.store = Some(conn),
                Err(error) if is_fatal(&error) => {
                    self.stop_storage(error);
                    return;
                }
                Err(error) => {
                    self.stop_with_error(error);
                    return;
                }
            }
        }
        if self.store.is_some() {
            let _ = self.flush(now, today);
        }
    }

    fn handle_request(&mut self, request: Request) -> bool {
        match request {
            Request::Status(reply) => {
                if let Some(error) = self.fatal() {
                    self.stop_storage(error.clone());
                    let _ = reply.send(Err(error));
                } else {
                    let _ = reply.send(Ok(self.status()));
                }
            }
            Request::SetEnabled(desired, reply) => {
                if let Some(error) = self.fatal() {
                    self.stop_storage(error.clone());
                    let _ = reply.send(Err(error));
                } else {
                    let status =
                        self.change_enabled(desired, Instant::now(), Local::now().date_naive());
                    let _ = reply.send(Ok(status));
                }
            }
            Request::FatalRead(error) => self.stop_storage(error),
            Request::Shutdown => {
                self.shutdown(Instant::now(), Local::now().date_naive());
                return true;
            }
            #[cfg(test)]
            Request::Observe(observation) => self.accept(observation),
        }
        false
    }

    pub(in crate::usage::service) fn run(mut self, receiver: Receiver<Request>) {
        loop {
            let now = Instant::now();
            self.tick(now, Local::now().date_naive());
            match receiver.recv_timeout(self.next_timeout(now)) {
                Ok(request) => {
                    if self.handle_request(request) {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.shutdown(Instant::now(), Local::now().date_naive());
                    break;
                }
            }
        }
    }
}
