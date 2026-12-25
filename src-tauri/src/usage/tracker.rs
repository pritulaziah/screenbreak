use chrono::{Duration, NaiveDate, NaiveDateTime};
use std::collections::BTreeMap;

const MAX_GAP_MS: u64 = 3_000;
const CONFIRM_MS: u64 = 60_000;
const IDLE_MS: u64 = 300_000;

#[derive(Clone, Debug)]
pub(crate) struct Sample {
    pub(crate) tick_ms: u64,
    pub(crate) input_ms: u64,
    pub(crate) local: NaiveDateTime,
    pub(crate) open: BTreeMap<String, String>,
    pub(crate) focus: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Delta {
    pub(crate) app_key: String,
    pub(crate) name: String,
    pub(crate) date: NaiveDate,
    pub(crate) focus_ms: i64,
    pub(crate) open_ms: i64,
}

#[derive(Default)]
pub(crate) struct Tracker {
    previous: Option<Sample>,
    confirmed: Vec<Delta>,
    pending: Vec<Delta>,
}

impl Tracker {
    pub(crate) fn observe(&mut self, sample: Sample) {
        let Some(previous) = self.previous.take() else {
            self.previous = Some(sample);
            return;
        };

        let valid = sample
            .tick_ms
            .checked_sub(previous.tick_ms)
            .is_some_and(|elapsed| elapsed <= MAX_GAP_MS)
            && sample.input_ms >= previous.input_ms
            && sample.input_ms <= sample.tick_ms;
        if !valid {
            self.pending.clear();
            self.previous = Some(sample);
            return;
        }

        let elapsed = sample.tick_ms - previous.tick_ms;
        let continuous_local =
            sample.local == previous.local + Duration::milliseconds(elapsed as i64);
        let input_changed = sample.input_ms > previous.input_ms;

        if input_changed {
            let input_offset = Self::offset(sample.input_ms, previous.tick_ms, elapsed);
            let pause_ms = sample.input_ms.saturating_sub(previous.input_ms);
            if pause_ms < IDLE_MS {
                self.confirm_pending();
                self.add_piece(&previous, 0, input_offset, continuous_local, true);
            } else {
                self.pending.clear();
                let confirmed_end = Self::offset(
                    previous.input_ms.saturating_add(CONFIRM_MS),
                    previous.tick_ms,
                    input_offset,
                );
                self.add_piece(&previous, 0, confirmed_end, continuous_local, true);
            }
            self.add_after_input(
                &previous,
                input_offset,
                elapsed,
                input_offset,
                continuous_local,
            );
        } else {
            let confirmed_end = Self::offset(
                previous.input_ms.saturating_add(CONFIRM_MS),
                previous.tick_ms,
                elapsed,
            );
            self.add_piece(&previous, 0, confirmed_end, continuous_local, true);

            if sample.tick_ms < previous.input_ms.saturating_add(IDLE_MS) {
                let pending_start = Self::offset(
                    previous.input_ms.saturating_add(CONFIRM_MS),
                    previous.tick_ms,
                    elapsed,
                );
                self.add_piece(&previous, pending_start, elapsed, continuous_local, false);
            } else {
                self.pending.clear();
            }
        }

        self.previous = Some(sample);
    }

    pub(crate) fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn idle(&self) -> bool {
        self.previous
            .as_ref()
            .is_some_and(|sample| sample.tick_ms.saturating_sub(sample.input_ms) >= IDLE_MS)
    }

    pub(crate) fn interrupt(&mut self) {
        self.previous = None;
        self.pending.clear();
    }

    pub(crate) fn confirmed(&self) -> &[Delta] {
        &self.confirmed
    }

    pub(crate) fn committed(&mut self) {
        self.confirmed.clear();
    }

    fn offset(timestamp: u64, start: u64, elapsed: u64) -> u64 {
        timestamp.saturating_sub(start).min(elapsed)
    }

    fn confirm_pending(&mut self) {
        for row in std::mem::take(&mut self.pending) {
            Self::upsert(&mut self.confirmed, row);
        }
    }

    fn add_after_input(
        &mut self,
        previous: &Sample,
        start: u64,
        end: u64,
        input_offset: u64,
        continuous_local: bool,
    ) {
        let confirmed_end = input_offset.saturating_add(CONFIRM_MS).min(end);
        self.add_piece(previous, start, confirmed_end, continuous_local, true);

        if end < input_offset.saturating_add(IDLE_MS) {
            let pending_start = start.max(input_offset.saturating_add(CONFIRM_MS));
            self.add_piece(previous, pending_start, end, continuous_local, false);
        } else {
            self.pending.clear();
        }
    }

    fn add_piece(
        &mut self,
        previous: &Sample,
        start: u64,
        end: u64,
        continuous_local: bool,
        confirmed: bool,
    ) {
        if start >= end {
            return;
        }

        let mut offset = start;
        while offset < end {
            let local = previous.local + Duration::milliseconds(offset as i64);
            let piece_end = if continuous_local {
                let next_midnight = local
                    .date()
                    .succ_opt()
                    .and_then(|next| next.and_hms_opt(0, 0, 0))
                    .expect("a local date has a next midnight");
                let boundary = (next_midnight - previous.local).num_milliseconds();
                if boundary <= offset as i64 {
                    end
                } else {
                    end.min(boundary as u64)
                }
            } else {
                end
            };
            let duration = (piece_end - offset) as i64;
            self.add_local_delta(previous, local, duration, confirmed);
            offset = piece_end;
        }
    }

    fn add_local_delta(
        &mut self,
        previous: &Sample,
        local: NaiveDateTime,
        duration: i64,
        confirmed: bool,
    ) {
        if duration == 0 {
            return;
        }

        for (app_key, name) in &previous.open {
            let focused = previous.focus.as_ref() == Some(app_key);
            let row = Delta {
                app_key: app_key.clone(),
                name: name.clone(),
                date: local.date(),
                focus_ms: if focused { duration } else { 0 },
                open_ms: duration,
            };
            if confirmed {
                Self::upsert(&mut self.confirmed, row);
            } else {
                Self::upsert(&mut self.pending, row);
            }
        }
    }

    fn upsert(rows: &mut Vec<Delta>, row: Delta) {
        if let Some(existing) = rows
            .iter_mut()
            .find(|existing| existing.app_key == row.app_key && existing.date == row.date)
        {
            existing.focus_ms += row.focus_ms;
            existing.open_ms += row.open_ms;
        } else {
            rows.push(row);
        }
    }
}

#[cfg(test)]
mod tests;
