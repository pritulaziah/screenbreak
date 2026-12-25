#[cfg(not(windows))]
use super::UsageResult;
use super::{ErrorCode, UsageError};
use crate::usage::tracker::Sample;
use std::collections::BTreeMap;

#[cfg(windows)]
mod session;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(crate) use windows::Collector;

#[derive(Clone, Debug)]
pub(crate) enum Observation {
    Active(Sample),
    Idle,
    Gap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionState {
    Active,
    Locked,
    Disconnected,
    Unknown,
}

#[derive(Clone, Debug)]
pub(crate) struct WindowFacts {
    pub(crate) visible: bool,
    pub(crate) minimized: bool,
    pub(crate) cloaked: bool,
    pub(crate) current_desktop: bool,
    pub(crate) tool: bool,
    pub(crate) no_activate: bool,
    pub(crate) shell: bool,
    pub(crate) own: bool,
}

#[derive(Default)]
pub(crate) struct WindowSet {
    pub(crate) open: BTreeMap<String, String>,
    pub(crate) focus: Option<String>,
}

impl WindowSet {
    pub(crate) fn add(&mut self, key: String, name: String, front: bool) {
        self.open.entry(key.clone()).or_insert(name);
        if front {
            self.focus = Some(key);
        }
    }
}

pub(crate) fn eligible(facts: &WindowFacts) -> bool {
    facts.visible
        && !facts.minimized
        && !facts.cloaked
        && facts.current_desktop
        && !facts.tool
        && !facts.no_activate
        && !facts.shell
        && !facts.own
}

fn add_fact(windows: &mut WindowSet, facts: &WindowFacts, key: &str, name: &str, front: bool) {
    if eligible(facts) {
        windows.add(key.to_string(), name.to_string(), front);
    }
}

pub(crate) fn app_key(aumid: Option<&str>, exe: &str) -> String {
    if let Some(aumid) = aumid.filter(|aumid| !aumid.is_empty()) {
        return format!("package:{aumid}");
    }
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    format!("exe:{}", name.to_lowercase())
}

pub(crate) fn extend_input(now: u64, raw: u32, prev: Option<u64>) -> Option<u64> {
    const WRAP: u64 = 1_u64 << 32;
    const MAX_AGE: u64 = WRAP / 2;

    if prev.is_some_and(|previous| previous > now || now - previous > MAX_AGE) {
        return None;
    }
    if let Some(previous) = prev.filter(|previous| raw == *previous as u32) {
        return Some(previous);
    }

    let high = now & !(WRAP - 1);
    let candidate = high | u64::from(raw);
    let candidate = if candidate <= now {
        candidate
    } else {
        candidate.checked_sub(WRAP)?
    };
    if candidate > now || now - candidate > MAX_AGE {
        return None;
    }
    if prev.is_some_and(|previous| candidate < previous) {
        return None;
    }
    Some(candidate)
}

fn require_input(input: Option<u64>) -> Result<u64, Observation> {
    input.ok_or(Observation::Gap)
}

fn session_observation(
    state: SessionState,
    session_changed: bool,
    power_changed: bool,
) -> Option<Observation> {
    match state {
        SessionState::Locked | SessionState::Disconnected => Some(Observation::Idle),
        SessionState::Unknown => Some(Observation::Gap),
        SessionState::Active if session_changed || power_changed => Some(Observation::Gap),
        SessionState::Active => None,
    }
}

fn collector_error() -> UsageError {
    UsageError::new(ErrorCode::Collector)
}

#[cfg(not(windows))]
pub(crate) struct Collector;

#[cfg(not(windows))]
impl Collector {
    pub(crate) fn new() -> UsageResult<Self> {
        Err(collector_error())
    }

    pub(crate) fn poll(&mut self) -> UsageResult<Observation> {
        Err(collector_error())
    }

    pub(crate) fn collect_windows(&self) -> UsageResult<WindowSet> {
        Err(collector_error())
    }
}
