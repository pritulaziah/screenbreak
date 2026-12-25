#[cfg(test)]
use super::collector::Observation;
use super::report::{Preset, UsageReport};
use super::store;
use super::{ErrorCode, UsageError, UsageResult};
use crate::settings;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tauri::Manager;
use worker::Worker;

#[cfg(test)]
mod tests;
mod worker;

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const FLUSH_INTERVAL: Duration = Duration::from_secs(5);
const BUSY_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TrackingState {
    Off,
    Tracking,
    Idle,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrackingStatus {
    pub(crate) enabled: bool,
    pub(crate) state: TrackingState,
    pub(crate) pending: bool,
    pub(crate) has_history: bool,
    pub(crate) error: Option<UsageError>,
}

#[derive(Deserialize)]
struct TrackingChoice {
    enabled: bool,
}

pub(crate) fn load_enabled(dir: &Path) -> bool {
    fs::read_to_string(dir.join("tracking.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<TrackingChoice>(&raw).ok())
        .is_some_and(|choice| choice.enabled)
}

pub(crate) fn save_enabled(dir: &Path, enabled: bool) -> UsageResult<()> {
    let raw = serde_json::to_vec_pretty(&serde_json::json!({ "enabled": enabled }))
        .map_err(|_| UsageError::new(ErrorCode::Storage))?;
    settings::atomic_write(&dir.join("tracking.json"), &raw)
        .map_err(|_| UsageError::new(ErrorCode::Storage))
}

enum Request {
    Status(Sender<UsageResult<TrackingStatus>>),
    SetEnabled(bool, Sender<UsageResult<TrackingStatus>>),
    FatalRead(UsageError),
    Shutdown,
    #[cfg(test)]
    Observe(Observation),
}

struct Running {
    sender: Sender<Request>,
    handle: JoinHandle<()>,
}

enum WorkerState {
    Missing,
    Running(Running),
    Stopped,
}

type SpawnFunction = dyn Fn(Option<PathBuf>, Arc<Mutex<Option<UsageError>>>) -> io::Result<Running>
    + Send
    + Sync
    + 'static;

pub(crate) struct Service {
    dir: Option<PathBuf>,
    state: Mutex<WorkerState>,
    fatal_read: Arc<Mutex<Option<UsageError>>>,
    spawn: Arc<SpawnFunction>,
}

impl Service {
    pub(crate) fn start(dir: Option<PathBuf>) -> Self {
        Self::with_spawn_function(dir, Arc::new(spawn_worker))
    }

    fn with_spawn_function(dir: Option<PathBuf>, spawn: Arc<SpawnFunction>) -> Self {
        let service = Self {
            dir,
            state: Mutex::new(WorkerState::Missing),
            fatal_read: Arc::new(Mutex::new(None)),
            spawn,
        };
        let _ = service.ensure_worker();
        service
    }

    #[cfg(test)]
    fn with_spawn(dir: Option<PathBuf>, spawn: Arc<SpawnFunction>) -> Self {
        Self::with_spawn_function(dir, spawn)
    }

    fn ensure_worker(&self) -> UsageResult<Sender<Request>> {
        let mut state = self.state.lock().unwrap();
        let fatal = self.fatal_read.lock().unwrap();
        if let Some(error) = fatal.as_ref() {
            return Err(error.clone());
        }
        match &mut *state {
            WorkerState::Missing => {
                let running = (self.spawn)(self.dir.clone(), self.fatal_read.clone())
                    .map_err(|_| UsageError::new(ErrorCode::Collector))?;
                let sender = running.sender.clone();
                *state = WorkerState::Running(running);
                Ok(sender)
            }
            WorkerState::Running(running) => Ok(running.sender.clone()),
            WorkerState::Stopped => Err(UsageError::new(ErrorCode::Collector)),
        }
    }

    pub(crate) fn status(&self) -> UsageResult<TrackingStatus> {
        let sender = self.ensure_worker()?;
        let (reply, response) = channel();
        sender
            .send(Request::Status(reply))
            .map_err(|_| UsageError::new(ErrorCode::Collector))?;
        response
            .recv()
            .map_err(|_| UsageError::new(ErrorCode::Collector))?
    }

    pub(crate) fn set_enabled(&self, enabled: bool) -> UsageResult<TrackingStatus> {
        let sender = self.ensure_worker()?;
        let (reply, response) = channel();
        sender
            .send(Request::SetEnabled(enabled, reply))
            .map_err(|_| UsageError::new(ErrorCode::Collector))?;
        response
            .recv()
            .map_err(|_| UsageError::new(ErrorCode::Collector))?
    }

    pub(crate) fn report(&self, preset: Preset) -> UsageResult<UsageReport> {
        match self.status() {
            Err(error) if is_fatal(&error) => return self.finish_report(Err(error)),
            Err(_) => {}
            Ok(status) => {
                if let Some(error) = status.error.filter(is_fatal) {
                    return self.finish_report(Err(error));
                }
            }
        }

        let result = (|| {
            let dir = self
                .dir
                .as_deref()
                .ok_or_else(|| UsageError::new(ErrorCode::Storage))?;
            let mut conn = store::reader(&dir.join("usage.sqlite3"))?;
            super::report::build(&mut conn, preset, Local::now().naive_local())
        })();
        self.finish_report(result)
    }

    pub(crate) fn finish_report(
        &self,
        result: UsageResult<UsageReport>,
    ) -> UsageResult<UsageReport> {
        let Err(error) = &result else {
            return result;
        };
        if !is_fatal(error) {
            return result;
        }

        {
            let mut fatal = self.fatal_read.lock().unwrap();
            if fatal.is_none() {
                *fatal = Some(error.clone());
            }
        }
        if let Ok(state) = self.state.try_lock() {
            if let WorkerState::Running(running) = &*state {
                let _ = running.sender.send(Request::FatalRead(error.clone()));
            }
        }
        result
    }

    pub(crate) fn shutdown(&self) {
        let mut state = self.state.lock().unwrap();
        let previous = std::mem::replace(&mut *state, WorkerState::Stopped);
        if let WorkerState::Running(running) = previous {
            let _ = running.sender.send(Request::Shutdown);
            let _ = running.handle.join();
        }
    }
}

fn is_fatal(error: &UsageError) -> bool {
    matches!(error.code, ErrorCode::Schema | ErrorCode::Corrupt)
}

fn spawn_worker(
    dir: Option<PathBuf>,
    fatal_read: Arc<Mutex<Option<UsageError>>>,
) -> io::Result<Running> {
    let (sender, receiver) = channel();
    let handle = thread::Builder::new()
        .name("screenbreak-usage".to_string())
        .spawn(move || Worker::new(dir, fatal_read).run(receiver))?;
    Ok(Running { sender, handle })
}

#[cfg(test)]
struct ShutdownHook {
    entered: std::sync::Barrier,
    resume: std::sync::Barrier,
}

#[cfg(test)]
fn spawn_worker_hook(
    dir: Option<PathBuf>,
    fatal_read: Arc<Mutex<Option<UsageError>>>,
    hook: Arc<ShutdownHook>,
) -> io::Result<Running> {
    let (sender, receiver) = channel();
    let handle = thread::Builder::new()
        .name("screenbreak-usage-test".to_string())
        .spawn(move || {
            let mut worker = Worker::new(dir, fatal_read);
            worker.shutdown_hook = Some(hook);
            worker.run(receiver);
        })?;
    Ok(Running { sender, handle })
}

struct UsageExit(Arc<Service>);

impl tauri::Resource for UsageExit {}

impl Drop for UsageExit {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

pub(crate) fn register<R: tauri::Runtime>(app: &tauri::AppHandle<R>, service: Arc<Service>) {
    app.manage(service.clone());
    app.resources_table().add(UsageExit(service));
}
