pub(crate) mod collector;
pub(crate) mod commands;
pub(crate) mod report;
pub(crate) mod service;
pub(crate) mod store;
pub(crate) mod tracker;

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ErrorCode {
    Busy,
    Storage,
    Schema,
    Corrupt,
    Collector,
    InvalidPeriod,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct UsageError {
    pub(crate) code: ErrorCode,
    pub(crate) retryable: bool,
}

impl UsageError {
    pub(crate) fn new(code: ErrorCode) -> Self {
        let retryable = matches!(
            code,
            ErrorCode::Busy | ErrorCode::Storage | ErrorCode::Collector
        );
        Self { code, retryable }
    }
}

pub(crate) type UsageResult<T> = Result<T, UsageError>;
