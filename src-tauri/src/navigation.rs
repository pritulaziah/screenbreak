use crate::usage::UsageResult;
use crate::usage::commands::require_main;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, WebviewWindow};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RequestedTab {
    Schedule,
    Card,
    Themes,
    Sound,
    Statistics,
    About,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TabSelection {
    request_id: u64,
    tab: RequestedTab,
}

#[derive(Default)]
struct RequestState {
    next_id: u64,
    latest: Option<TabSelection>,
}

#[derive(Default)]
pub(crate) struct TabRequest(Mutex<RequestState>);

impl TabRequest {
    pub(crate) fn request(&self, tab: RequestedTab) -> TabSelection {
        let mut state = self.0.lock().unwrap();
        state.next_id += 1;
        let selection = TabSelection {
            request_id: state.next_id,
            tab,
        };
        state.latest = Some(selection.clone());
        selection
    }

    pub(crate) fn read(
        &self,
        label: &str,
        request_id: Option<u64>,
    ) -> UsageResult<Option<TabSelection>> {
        require_main(label)?;
        let state = self.0.lock().unwrap();
        Ok(match request_id {
            Some(request_id) => state
                .latest
                .as_ref()
                .filter(|selection| selection.request_id == request_id)
                .cloned(),
            None => state.latest.clone(),
        })
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestNotice {
    request_id: u64,
}

#[tauri::command]
pub(crate) fn request_tab<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, TabRequest>,
    tab: RequestedTab,
) -> UsageResult<TabSelection> {
    require_main(window.label())?;
    let selection = state.request(tab);
    let _ = window.app_handle().emit_to(
        EventTarget::window("main"),
        "main:tab-requested",
        RequestNotice {
            request_id: selection.request_id,
        },
    );
    Ok(selection)
}

#[tauri::command]
pub(crate) fn take_requested_tab<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, TabRequest>,
    request_id: Option<u64>,
) -> UsageResult<Option<TabSelection>> {
    state.read(window.label(), request_id)
}

pub(crate) fn open_tab(app: &AppHandle, tab: RequestedTab) {
    let selection = app.state::<TabRequest>().request(tab);
    crate::windows::show_main(app);
    let _ = app.emit_to(
        EventTarget::window("main"),
        "main:tab-requested",
        RequestNotice {
            request_id: selection.request_id,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{RequestedTab, TabRequest, request_tab, take_requested_tab};
    use crate::usage::ErrorCode;
    use serde_json::json;
    use std::sync::{Arc, Barrier, Mutex};
    use std::thread;
    use tauri::{Listener, Manager, WebviewWindowBuilder};

    fn window(
        app: &tauri::App<tauri::test::MockRuntime>,
        label: &str,
    ) -> tauri::WebviewWindow<tauri::test::MockRuntime> {
        WebviewWindowBuilder::new(app, label, Default::default())
            .build()
            .unwrap()
    }

    #[test]
    fn takes_only_the_latest_request() {
        let requests = TabRequest::default();
        assert_eq!(requests.read("main", None).unwrap(), None);

        let first = requests.request(RequestedTab::Schedule);
        let second = requests.request(RequestedTab::Statistics);
        assert_eq!(first.request_id, 1);
        assert_eq!(second.request_id, 2);
        assert_eq!(requests.read("main", Some(1)).unwrap(), None);
        assert_eq!(
            requests.read("main", Some(2)).unwrap(),
            Some(second.clone())
        );
        assert_eq!(requests.read("main", None).unwrap(), Some(second.clone()));
        assert_eq!(requests.read("main", None).unwrap(), Some(second.clone()));
        assert_eq!(
            serde_json::to_value(second).unwrap(),
            json!({"requestId": 2, "tab": "statistics"})
        );

        for (tab, name) in [
            (RequestedTab::Schedule, "schedule"),
            (RequestedTab::Card, "card"),
            (RequestedTab::Themes, "themes"),
            (RequestedTab::Sound, "sound"),
            (RequestedTab::Statistics, "statistics"),
            (RequestedTab::About, "about"),
        ] {
            assert_eq!(serde_json::to_value(tab).unwrap(), json!(name));
            assert_eq!(
                serde_json::from_value::<RequestedTab>(json!(name)).unwrap(),
                tab
            );
        }
    }

    #[test]
    fn rejects_foreign_window_before_request() {
        let app = tauri::test::mock_app();
        app.manage(TabRequest::default());
        let main = window(&app, "main");
        let reminder = window(&app, "reminder");
        let state = app.state::<TabRequest>();
        let retained = state.request(RequestedTab::Schedule);
        let (next_id, latest) = {
            let current = state.0.lock().unwrap();
            (current.next_id, current.latest.clone())
        };

        assert_eq!(
            request_tab(
                reminder.clone(),
                app.state::<TabRequest>(),
                RequestedTab::About
            )
            .unwrap_err()
            .code,
            ErrorCode::Collector
        );
        assert_eq!(
            take_requested_tab(reminder, app.state::<TabRequest>(), None)
                .unwrap_err()
                .code,
            ErrorCode::Collector
        );
        assert_eq!(
            take_requested_tab(main, app.state::<TabRequest>(), Some(retained.request_id)).unwrap(),
            Some(retained)
        );

        let current = state.0.lock().unwrap();
        assert_eq!(current.next_id, next_id);
        assert_eq!(current.latest, latest);
    }

    #[test]
    fn allocates_unique_ids_across_threads() {
        const COUNT: usize = 32;
        let requests = Arc::new(TabRequest::default());
        let barrier = Arc::new(Barrier::new(COUNT));
        let tabs = [
            RequestedTab::Schedule,
            RequestedTab::Card,
            RequestedTab::Themes,
            RequestedTab::Sound,
            RequestedTab::Statistics,
            RequestedTab::About,
        ];
        let mut threads = Vec::new();
        for index in 0..COUNT {
            let requests = Arc::clone(&requests);
            let barrier = Arc::clone(&barrier);
            threads.push(thread::spawn(move || {
                barrier.wait();
                requests.request(tabs[index % tabs.len()])
            }));
        }

        let mut selections: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        selections.sort_by_key(|selection| selection.request_id);
        let ids: Vec<_> = selections
            .iter()
            .map(|selection| selection.request_id)
            .collect();
        assert_eq!(ids, (1..=COUNT as u64).collect::<Vec<_>>());
        assert_eq!(
            requests.read("main", None).unwrap().unwrap().request_id,
            COUNT as u64
        );
    }

    #[test]
    fn emits_manual_request_notice() {
        let app = tauri::test::mock_app();
        app.manage(TabRequest::default());
        let main = window(&app, "main");
        let reminder = window(&app, "reminder");
        let events = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        let captured = Arc::clone(&events);
        app.listen_any("main:tab-requested", move |event| {
            captured
                .lock()
                .unwrap()
                .push(serde_json::from_str(event.payload()).unwrap());
        });

        assert!(request_tab(reminder, app.state::<TabRequest>(), RequestedTab::About).is_err());
        assert!(events.lock().unwrap().is_empty());

        let selection =
            request_tab(main, app.state::<TabRequest>(), RequestedTab::Statistics).unwrap();
        assert_eq!(
            events.lock().unwrap().as_slice(),
            &[json!({"requestId": selection.request_id})]
        );
        assert_eq!(
            app.state::<TabRequest>().read("main", None).unwrap(),
            Some(selection)
        );
    }
}
