use super::report::{Preset, UsageReport};
use super::service::{Service, TrackingStatus};
use super::{ErrorCode, UsageError, UsageResult};
use std::sync::Arc;
use tauri::{State, WebviewWindow};

pub(crate) fn require_main(label: &str) -> UsageResult<()> {
    if label == "main" {
        Ok(())
    } else {
        Err(UsageError::new(ErrorCode::Collector))
    }
}

#[tauri::command]
pub(crate) async fn get_usage_report(
    window: WebviewWindow,
    service: State<'_, Arc<Service>>,
    preset: String,
) -> UsageResult<UsageReport> {
    require_main(window.label())?;
    let preset = Preset::parse(&preset)?;
    let service = Arc::clone(service.inner());
    tauri::async_runtime::spawn_blocking(move || service.report(preset))
        .await
        .map_err(|_| UsageError::new(ErrorCode::Collector))?
}

#[tauri::command]
pub(crate) async fn get_tracking_status(
    window: WebviewWindow,
    service: State<'_, Arc<Service>>,
) -> UsageResult<TrackingStatus> {
    require_main(window.label())?;
    let service = Arc::clone(service.inner());
    tauri::async_runtime::spawn_blocking(move || service.status())
        .await
        .map_err(|_| UsageError::new(ErrorCode::Collector))?
}

#[tauri::command]
pub(crate) async fn set_tracking_enabled(
    window: WebviewWindow,
    service: State<'_, Arc<Service>>,
    enabled: bool,
) -> UsageResult<TrackingStatus> {
    require_main(window.label())?;
    let service = Arc::clone(service.inner());
    tauri::async_runtime::spawn_blocking(move || service.set_enabled(enabled))
        .await
        .map_err(|_| UsageError::new(ErrorCode::Collector))?
}

#[cfg(test)]
mod tests {
    use super::require_main;
    use crate::scheduler::{Phase, Scheduler};
    use crate::settings::Settings;
    use crate::usage::report::{AppRow, Preset, UsageReport};
    use crate::usage::service::{Service, TrackingState, TrackingStatus};
    use crate::usage::{ErrorCode, UsageError};
    use serde_json::json;
    use std::fs;
    use std::time::SystemTime;
    use tempfile::tempdir;

    #[test]
    fn only_main_can_access_usage() {
        let temp = tempdir().unwrap();
        let service = Service::start(Some(temp.path().join("data")));
        let before = service.status().unwrap();
        let error = require_main("reminder").unwrap_err();
        assert_eq!(error.code, ErrorCode::Collector);
        assert_eq!(service.status().unwrap(), before);
        assert!(require_main("main").is_ok());
        service.shutdown();
    }

    #[test]
    fn serializes_usage_contract() {
        let report = UsageReport {
            preset: Preset::Today,
            start_date: "2026-12-24".to_string(),
            end_date: "2026-12-24".to_string(),
            total_focus_ms: 60_000,
            apps: vec![AppRow {
                app_id: 1,
                name: "Chrome".to_string(),
                focus_ms: 60_000,
                background_ms: 5_000,
            }],
        };
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            json!({
                "preset": "today",
                "startDate": "2026-12-24",
                "endDate": "2026-12-24",
                "totalFocusMs": 60_000,
                "apps": [{
                    "appId": 1,
                    "name": "Chrome",
                    "focusMs": 60_000,
                    "backgroundMs": 5_000
                }]
            })
        );

        for (state, name) in [
            (TrackingState::Off, "off"),
            (TrackingState::Tracking, "tracking"),
            (TrackingState::Idle, "idle"),
            (TrackingState::Error, "error"),
        ] {
            let status = TrackingStatus {
                enabled: false,
                state,
                pending: false,
                has_history: false,
                error: None,
            };
            let value = serde_json::to_value(status).unwrap();
            assert_eq!(value["state"], json!(name));
            assert_eq!(value["hasHistory"], json!(false));
            assert!(value["error"].is_null());
        }

        for (code, name, retryable) in [
            (ErrorCode::Busy, "busy", true),
            (ErrorCode::Storage, "storage", true),
            (ErrorCode::Schema, "schema", false),
            (ErrorCode::Corrupt, "corrupt", false),
            (ErrorCode::Collector, "collector", true),
            (ErrorCode::InvalidPeriod, "invalidPeriod", false),
        ] {
            assert_eq!(
                serde_json::to_value(UsageError::new(code)).unwrap(),
                json!({"code": name, "retryable": retryable})
            );
        }
        let error = Preset::parse("unknown").unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            json!({"code": "invalidPeriod", "retryable": false})
        );
    }

    #[test]
    fn unavailable_store_does_not_stop_breaks() {
        let temp = tempdir().unwrap();
        let blocked = temp.path().join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        let service = Service::start(Some(blocked));
        assert!(service.report(Preset::Days7).is_err());

        let mut scheduler = Scheduler::new(Settings::default());
        scheduler.show_now();
        assert_eq!(scheduler.snapshot().phase, Phase::Break);
        scheduler.end_break();
        assert_eq!(scheduler.snapshot().phase, Phase::Idle);
        scheduler.tick(SystemTime::now());
        let snapshot = serde_json::to_value(scheduler.snapshot()).unwrap();
        assert!(snapshot.get("usage").is_none());
        assert!(snapshot.get("history").is_none());
        assert!(snapshot.get("apps").is_none());
        service.shutdown();
    }
}
