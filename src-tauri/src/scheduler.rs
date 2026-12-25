use crate::settings::Settings;
use serde::Serialize;
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Idle,
    Break,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BreakKind {
    Micro,
    Long,
}

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub phase: Phase,
    pub kind: BreakKind,
    pub remaining: u64,
    pub duration: u64,
    pub next_in: u64,
    pub breaks_done: u64,
    pub paused: bool,
    pub break_paused: bool,
    pub revision: u64,
    pub settings: Settings,
}

pub struct Scheduler {
    pub settings: Settings,
    phase: Phase,
    kind: BreakKind,
    remaining: u64,
    duration: u64,
    next_in: u64,
    breaks_done: u64,
    break_paused: bool,
    paused_until: Option<SystemTime>,
    revision: u64,
}

impl Scheduler {
    pub fn new(settings: Settings) -> Self {
        let next_in = settings.microbreak_interval_min * 60;

        Self {
            settings,
            phase: Phase::Idle,
            kind: BreakKind::Micro,
            remaining: 0,
            duration: 0,
            next_in,
            breaks_done: 0,
            break_paused: false,
            paused_until: None,
            revision: 0,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let now = SystemTime::now();

        Snapshot {
            phase: self.phase,
            kind: self.kind,
            remaining: self.remaining,
            duration: self.duration,
            next_in: self.next_in,
            breaks_done: self.breaks_done,
            paused: self.is_paused(now),
            break_paused: self.break_paused,
            revision: self.revision,
            settings: self.settings.clone(),
        }
    }

    fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn is_paused(&self, now: SystemTime) -> bool {
        self.paused_until.map(|until| until > now).unwrap_or(false)
    }

    pub fn tick(&mut self, now: SystemTime) {
        if self.is_paused(now) {
            return;
        }

        if self.paused_until.is_some() {
            self.paused_until = None;
        }

        match self.phase {
            Phase::Idle => {
                if self.next_in > 0 {
                    self.next_in -= 1;
                }
                if self.next_in == 0 {
                    self.begin_break();
                }
            }
            Phase::Break => {
                if !self.break_paused && self.remaining > 0 {
                    self.remaining -= 1;
                }
                if self.remaining == 0 {
                    self.finish_break();
                }
            }
        }

        self.bump();
    }

    fn begin_break(&mut self) {
        self.phase = Phase::Break;
        let every = self.settings.long_break_every.max(1);
        self.kind = if (self.breaks_done + 1).is_multiple_of(every) {
            BreakKind::Long
        } else {
            BreakKind::Micro
        };
        self.duration = match self.kind {
            BreakKind::Micro => self.settings.microbreak_duration_sec,
            BreakKind::Long => self.settings.long_break_duration_min * 60,
        };
        self.remaining = self.duration;
        self.next_in = 0;
        self.break_paused = false;
    }

    pub fn snooze(&mut self, minutes: u64) {
        self.phase = Phase::Idle;
        self.next_in = minutes.max(1) * 60;
        self.remaining = 0;
        self.duration = 0;
        self.break_paused = false;
        self.paused_until = None;
        self.bump();
    }

    pub fn end_break(&mut self) {
        if self.phase == Phase::Break {
            self.finish_break();
            self.bump();
        }
    }

    fn finish_break(&mut self) {
        self.phase = Phase::Idle;
        self.next_in = self.settings.microbreak_interval_min * 60;
        self.remaining = 0;
        self.duration = 0;
        self.breaks_done += 1;
        self.break_paused = false;
    }

    pub fn skip(&mut self) {
        if self.phase != Phase::Idle {
            self.phase = Phase::Idle;
            self.next_in = self.settings.microbreak_interval_min * 60;
            self.remaining = 0;
            self.duration = 0;
            self.breaks_done += 1;
            self.break_paused = false;
            self.bump();
        }
    }

    pub fn toggle_break_pause(&mut self) {
        if self.phase == Phase::Break {
            self.break_paused = !self.break_paused;
            self.bump();
        }
    }

    pub fn toggle_pause(&mut self, now: SystemTime) {
        if self.is_paused(now) {
            self.paused_until = None;
        } else {
            self.paused_until = Some(now + Duration::from_secs(60 * 60));
        }
        self.bump();
    }

    pub fn show_now(&mut self) {
        if self.phase == Phase::Break {
            return;
        }

        self.paused_until = None;
        self.phase = Phase::Idle;
        self.next_in = 0;
        self.begin_break();
        self.bump();
    }

    pub fn update_settings(&mut self, settings: Settings) {
        let interval_changed =
            settings.microbreak_interval_min != self.settings.microbreak_interval_min;

        self.settings = settings;

        if interval_changed && self.phase == Phase::Idle {
            self.next_in = self.settings.microbreak_interval_min * 60;
        }

        if self.phase == Phase::Break {
            let new_duration = match self.kind {
                BreakKind::Micro => self.settings.microbreak_duration_sec,
                BreakKind::Long => self.settings.long_break_duration_min * 60,
            };

            if new_duration > self.duration {
                self.remaining = self.remaining.saturating_add(new_duration - self.duration);
            } else {
                self.remaining = self.remaining.min(new_duration);
            }

            self.duration = new_duration;
        }

        self.bump();
    }
}

pub fn format_clock(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests;
