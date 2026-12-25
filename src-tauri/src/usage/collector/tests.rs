use super::{
    Observation, SessionState, WindowFacts, WindowSet, add_fact, app_key, eligible, extend_input,
    require_input, session_observation,
};

fn facts() -> WindowFacts {
    WindowFacts {
        visible: true,
        minimized: false,
        cloaked: false,
        current_desktop: true,
        tool: false,
        no_activate: false,
        shell: false,
        own: false,
    }
}

#[test]
fn deduplicates_windows_across_processes() {
    let mut windows = WindowSet::default();
    windows.add("exe:chrome.exe".to_string(), "Chrome".to_string(), false);
    windows.add("exe:chrome.exe".to_string(), "Chrome".to_string(), true);
    windows.add("exe:chrome.exe".to_string(), "Chrome".to_string(), false);
    assert_eq!(windows.open.len(), 1);
    assert_eq!(windows.focus.as_deref(), Some("exe:chrome.exe"));

    assert_eq!(
        app_key(Some("Contoso.Chrome"), "C:\\Apps\\chrome.exe"),
        "package:Contoso.Chrome"
    );
    let first = app_key(None, "C:\\One\\Chrome.EXE");
    let second = app_key(None, "D:\\Two\\chrome.exe");
    assert_eq!(first, "exe:chrome.exe");
    assert_eq!(first, second);
    assert!(!first.contains("123"));
    assert!(!second.contains("456"));

    let mut packages = WindowSet::default();
    let one = app_key(Some("Contoso.One"), "ApplicationFrameHost.exe");
    let two = app_key(Some("Contoso.Two"), "ApplicationFrameHost.exe");
    packages.add(one.clone(), "One".to_string(), false);
    packages.add(two.clone(), "Two".to_string(), true);
    assert_eq!(packages.open.len(), 2);
    assert_ne!(one, two);
    assert_eq!(packages.focus.as_deref(), Some(two.as_str()));
}

#[test]
fn filters_before_assigning_focus() {
    assert!(eligible(&facts()));
    for excluded in [
        WindowFacts {
            visible: false,
            ..facts()
        },
        WindowFacts {
            minimized: true,
            ..facts()
        },
        WindowFacts {
            cloaked: true,
            ..facts()
        },
        WindowFacts {
            current_desktop: false,
            ..facts()
        },
        WindowFacts {
            tool: true,
            ..facts()
        },
        WindowFacts {
            no_activate: true,
            ..facts()
        },
        WindowFacts {
            shell: true,
            ..facts()
        },
        WindowFacts {
            own: true,
            ..facts()
        },
    ] {
        assert!(!eligible(&excluded));
    }

    let mut windows = WindowSet::default();
    let excluded = WindowFacts {
        minimized: true,
        ..facts()
    };
    add_fact(&mut windows, &excluded, "exe:app.exe", "App", true);
    add_fact(&mut windows, &facts(), "exe:app.exe", "App", false);
    assert_eq!(windows.open.len(), 1);
    assert_eq!(windows.focus, None);
    add_fact(&mut windows, &facts(), "exe:other.exe", "Other", true);
    assert_eq!(windows.focus.as_deref(), Some("exe:other.exe"));
}

#[test]
fn extends_input_across_wrap() {
    let previous = 0xffff_fff0_u64;
    assert_eq!(
        extend_input(0x1_0000_0010, 0x0000_0005, Some(previous)),
        Some(0x1_0000_0005)
    );
    assert_eq!(
        extend_input(0x1_0000_0020, 0xffff_fff0, Some(previous)),
        Some(previous)
    );
    assert_eq!(extend_input(1_001, 900, Some(1_000)), None);
    assert_eq!(extend_input(1_000, 2_000, Some(900)), None);
    assert_eq!(extend_input(1_000, 2_000, None), None);
    assert_eq!(extend_input(1_000, 1_000, None), Some(1_000));
    assert_eq!(extend_input(1_000, 900, None), Some(900));
    assert_eq!(extend_input(1_000, 900, Some(1_001)), None);
    assert!(matches!(
        require_input(extend_input(1_000, 2_000, Some(900))),
        Err(Observation::Gap)
    ));
}

#[test]
fn interrupts_on_session_change() {
    assert!(matches!(
        session_observation(SessionState::Locked, false, false),
        Some(Observation::Idle)
    ));
    assert!(matches!(
        session_observation(SessionState::Disconnected, false, false),
        Some(Observation::Idle)
    ));
    assert!(matches!(
        session_observation(SessionState::Unknown, false, false),
        Some(Observation::Gap)
    ));
    assert!(matches!(
        session_observation(SessionState::Active, false, true),
        Some(Observation::Gap)
    ));
    assert!(matches!(
        session_observation(SessionState::Active, true, false),
        Some(Observation::Gap)
    ));
    assert!(matches!(
        session_observation(SessionState::Locked, true, true),
        Some(Observation::Idle)
    ));
    assert!(session_observation(SessionState::Active, false, false).is_none());
}
