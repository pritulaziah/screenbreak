use super::super::UsageResult;
use super::{SessionState, collector_error};
#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::mem::size_of;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, ProcessIdToSessionId, WTS_SESSIONSTATE_LOCK, WTS_SESSIONSTATE_UNLOCK,
    WTSActive, WTSDisconnected, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
    WTSRegisterSessionNotification, WTSSessionInfoEx, WTSUnRegisterSessionNotification,
};
#[cfg(windows)]
use windows::Win32::System::Threading::GetCurrentProcessId;
#[cfg(windows)]
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PM_REMOVE, PeekMessageW, WINDOW_EX_STYLE,
    WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WS_OVERLAPPED,
};
#[cfg(windows)]
use windows::core::{PWSTR, w};

#[cfg(windows)]
#[derive(Default)]
struct SessionFlags {
    session: AtomicBool,
    power: AtomicBool,
}

#[cfg(windows)]
pub(super) struct SessionWindow {
    hwnd: HWND,
    flags: Arc<SessionFlags>,
}

#[cfg(windows)]
impl SessionWindow {
    const SUBCLASS_ID: usize = 1;

    #[cfg_attr(test, allow(dead_code))]
    pub(super) fn new() -> UsageResult<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("ScreenBreak usage"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|_| collector_error())?;
        let flags = Arc::new(SessionFlags::default());
        let installed = unsafe {
            SetWindowSubclass(
                hwnd,
                Some(session_subclass),
                Self::SUBCLASS_ID,
                Arc::as_ptr(&flags) as usize,
            )
        };
        if !installed.as_bool() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(collector_error());
        }
        if unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_err() {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(session_subclass), Self::SUBCLASS_ID);
                let _ = DestroyWindow(hwnd);
            }
            return Err(collector_error());
        }
        Ok(Self { hwnd, flags })
    }

    pub(super) fn process_messages(&self) -> (bool, bool) {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, Some(self.hwnd), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
        (
            self.flags.session.swap(false, Ordering::AcqRel),
            self.flags.power.swap(false, Ordering::AcqRel),
        )
    }
}

#[cfg(windows)]
impl Drop for SessionWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = WTSUnRegisterSessionNotification(self.hwnd);
            let _ = RemoveWindowSubclass(
                self.hwnd,
                Some(session_subclass),
                SessionWindow::SUBCLASS_ID,
            );
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn session_subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    reference: usize,
) -> LRESULT {
    if reference != 0 && message == WM_WTSSESSION_CHANGE {
        let flags = unsafe { &*(reference as *const SessionFlags) };
        flags.session.store(true, Ordering::Release);
    }
    if reference != 0
        && message == WM_POWERBROADCAST
        && matches!(
            wparam.0 as u32,
            PBT_APMSUSPEND | PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC
        )
    {
        let flags = unsafe { &*(reference as *const SessionFlags) };
        flags.power.store(true, Ordering::Release);
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[cfg(windows)]
struct WtsBuffer(PWSTR);

#[cfg(windows)]
impl Drop for WtsBuffer {
    fn drop(&mut self) {
        unsafe { WTSFreeMemory(self.0.as_ptr().cast::<c_void>()) };
    }
}

#[cfg(windows)]
pub(super) fn query_session_state() -> UsageResult<SessionState> {
    let mut session_id = 0;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session_id) }
        .map_err(|_| collector_error())?;
    let mut buffer = PWSTR::default();
    let mut bytes = 0;
    unsafe {
        WTSQuerySessionInformationW(None, session_id, WTSSessionInfoEx, &mut buffer, &mut bytes)
    }
    .map_err(|_| collector_error())?;
    let buffer = WtsBuffer(buffer);
    if bytes < size_of::<WTSINFOEXW>() as u32 {
        return Ok(SessionState::Unknown);
    }
    let info = unsafe { &*(buffer.0.as_ptr().cast::<WTSINFOEXW>()) };
    if info.Level != 1 {
        return Ok(SessionState::Unknown);
    }
    let level = unsafe { info.Data.WTSInfoExLevel1 };
    if level.SessionState == WTSDisconnected {
        return Ok(SessionState::Disconnected);
    }
    if level.SessionState != WTSActive {
        return Ok(SessionState::Unknown);
    }
    match level.SessionFlags as u32 {
        WTS_SESSIONSTATE_UNLOCK => Ok(SessionState::Active),
        WTS_SESSIONSTATE_LOCK => Ok(SessionState::Locked),
        _ => Ok(SessionState::Unknown),
    }
}
