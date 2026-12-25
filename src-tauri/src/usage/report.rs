use super::{ErrorCode, UsageError, UsageResult};
use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Preset {
    Today,
    Days7,
    Days30,
    Months2,
    Days90,
    Months12,
}

impl Preset {
    pub(crate) fn parse(value: &str) -> UsageResult<Self> {
        match value {
            "today" => Ok(Self::Today),
            "days7" => Ok(Self::Days7),
            "days30" => Ok(Self::Days30),
            "months2" => Ok(Self::Months2),
            "days90" => Ok(Self::Days90),
            "months12" => Ok(Self::Months12),
            _ => Err(UsageError::new(ErrorCode::InvalidPeriod)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UsageReport {
    pub(crate) preset: Preset,
    pub(crate) start_date: String,
    pub(crate) end_date: String,
    pub(crate) total_focus_ms: i64,
    pub(crate) apps: Vec<AppRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppRow {
    pub(crate) app_id: i64,
    pub(crate) name: String,
    pub(crate) focus_ms: i64,
    pub(crate) background_ms: i64,
}

struct Period {
    start: NaiveDate,
    end: NaiveDate,
}

struct AppTotal {
    app_id: i64,
    name: String,
    focus_ms: i64,
    open_ms: i64,
}

pub(crate) fn build(
    conn: &mut Connection,
    preset: Preset,
    now: NaiveDateTime,
) -> UsageResult<UsageReport> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let report = read(&tx, preset, now)?;
    tx.commit()?;
    Ok(report)
}

pub(crate) fn read(
    tx: &Transaction<'_>,
    preset: Preset,
    now: NaiveDateTime,
) -> UsageResult<UsageReport> {
    let version: u32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version != 2 {
        return Err(UsageError::new(ErrorCode::Schema));
    }

    let period = period(preset, now)?;
    let mut totals = read_apps(tx, &period)?;
    totals.sort_by(|left, right| {
        right
            .focus_ms
            .cmp(&left.focus_ms)
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.app_id.cmp(&right.app_id))
    });

    let total_focus_ms = totals.iter().map(|app| app.focus_ms).sum();
    let apps = totals
        .iter()
        .map(|app| AppRow {
            app_id: app.app_id,
            name: app.name.clone(),
            focus_ms: app.focus_ms,
            background_ms: app.open_ms - app.focus_ms,
        })
        .collect();

    Ok(UsageReport {
        preset,
        start_date: period.start.format("%Y-%m-%d").to_string(),
        end_date: period.end.format("%Y-%m-%d").to_string(),
        total_focus_ms,
        apps,
    })
}

fn period(preset: Preset, now: NaiveDateTime) -> UsageResult<Period> {
    let end = now.date();
    let first = NaiveDate::from_ymd_opt(end.year(), end.month(), 1)
        .ok_or_else(|| UsageError::new(ErrorCode::Storage))?;
    let start = match preset {
        Preset::Today => end,
        Preset::Days7 => end
            .checked_sub_days(Days::new(6))
            .ok_or_else(|| UsageError::new(ErrorCode::Storage))?,
        Preset::Days30 => end
            .checked_sub_days(Days::new(29))
            .ok_or_else(|| UsageError::new(ErrorCode::Storage))?,
        Preset::Months2 => first
            .checked_sub_months(Months::new(1))
            .ok_or_else(|| UsageError::new(ErrorCode::Storage))?,
        Preset::Days90 => end
            .checked_sub_days(Days::new(89))
            .ok_or_else(|| UsageError::new(ErrorCode::Storage))?,
        Preset::Months12 => first
            .checked_sub_months(Months::new(11))
            .ok_or_else(|| UsageError::new(ErrorCode::Storage))?,
    };
    Ok(Period { start, end })
}

fn read_apps(tx: &Transaction<'_>, period: &Period) -> UsageResult<Vec<AppTotal>> {
    let start = period.start.format("%Y-%m-%d").to_string();
    let end = period.end.format("%Y-%m-%d").to_string();
    let mut statement = tx.prepare(
        "SELECT apps.id, apps.name, SUM(usage_day.focus_ms), SUM(usage_day.open_ms)
         FROM usage_day JOIN apps ON apps.id = usage_day.app_id
         WHERE usage_day.local_date BETWEEN ?1 AND ?2
         GROUP BY apps.id, apps.name
         HAVING SUM(usage_day.focus_ms) > 0",
    )?;
    let mut rows = statement.query(params![start, end])?;
    let mut apps = Vec::new();
    while let Some(row) = rows.next()? {
        apps.push(AppTotal {
            app_id: row.get(0)?,
            name: row.get(1)?,
            focus_ms: row.get(2)?,
            open_ms: row.get(3)?,
        });
    }
    Ok(apps)
}

#[cfg(test)]
mod tests;
