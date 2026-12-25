use super::super::UsageResult;
use super::session::{SessionWindow, query_session_state};
use super::{
    Observation, WindowFacts, WindowSet, add_fact, app_key, collector_error, eligible,
    extend_input, require_input, session_observation,
};
use crate::usage::tracker::Sample;
#[cfg(windows)]
use chrono::Local;
#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::mem::size_of;
#[cfg(windows)]
use std::path::Path;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WIN32_ERROR};
#[cfg(windows)]
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
#[cfg(windows)]
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
#[cfg(windows)]
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::GetTickCount64;
#[cfg(windows)]
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
#[cfg(windows)]
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetShellWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WINDOW_EX_STYLE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
#[cfg(windows)]
use windows::core::{BOOL, PWSTR};

#[cfg(windows)]
pub(crate) struct Collector {
    session: Option<SessionWindow>,
    desktop: Option<IVirtualDesktopManager>,
    last_input: Option<u64>,
    own_pid: u32,
}

#[cfg(windows)]
impl Collector {
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn new() -> UsageResult<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|_| collector_error())?;
        }
        let desktop = unsafe {
            CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL)
        };
        let desktop = match desktop {
            Ok(desktop) => desktop,
            Err(_) => {
                unsafe { CoUninitialize() };
                return Err(collector_error());
            }
        };
        let session = match SessionWindow::new() {
            Ok(session) => session,
            Err(error) => {
                drop(desktop);
                unsafe { CoUninitialize() };
                return Err(error);
            }
        };
        let collector = Self {
            session: Some(session),
            desktop: Some(desktop),
            last_input: None,
            own_pid: unsafe { GetCurrentProcessId() },
        };
        query_session_state()?;
        Ok(collector)
    }

    pub(crate) fn poll(&mut self) -> UsageResult<Observation> {
        let (session_changed, power_changed) = self
            .session
            .as_ref()
            .ok_or_else(collector_error)?
            .process_messages();
        let state = query_session_state()?;
        if let Some(observation) = session_observation(state, session_changed, power_changed) {
            self.last_input = None;
            return Ok(observation);
        }

        let now = unsafe { GetTickCount64() };
        let mut raw = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        let extended = unsafe { GetLastInputInfo(&mut raw) }
            .as_bool()
            .then(|| extend_input(now, raw.dwTime, self.last_input))
            .flatten();
        let input_ms = match require_input(extended) {
            Ok(input_ms) => input_ms,
            Err(observation) => {
                self.last_input = None;
                return Ok(observation);
            }
        };
        self.last_input = Some(input_ms);
        let windows = self.collect_windows()?;
        Ok(Observation::Active(Sample {
            tick_ms: now,
            input_ms,
            local: Local::now().naive_local(),
            open: windows.open,
            focus: windows.focus,
        }))
    }

    pub(crate) fn collect_windows(&self) -> UsageResult<WindowSet> {
        let desktop = self.desktop.as_ref().ok_or_else(collector_error)?;
        let mut context = EnumContext {
            windows: WindowSet::default(),
            foreground: unsafe { GetForegroundWindow() },
            own_pid: self.own_pid,
            desktop,
        };
        unsafe {
            EnumWindows(
                Some(enum_window),
                LPARAM(&mut context as *mut EnumContext as isize),
            )
        }
        .map_err(|_| collector_error())?;
        Ok(context.windows)
    }
}

#[cfg(windows)]
impl Drop for Collector {
    fn drop(&mut self) {
        drop(self.session.take());
        drop(self.desktop.take());
        unsafe { CoUninitialize() };
    }
}

#[cfg(windows)]
struct EnumContext<'a> {
    windows: WindowSet,
    foreground: HWND,
    own_pid: u32,
    desktop: &'a IVirtualDesktopManager,
}

#[cfg(windows)]
struct ProcessInfo {
    key: String,
    name: String,
    is_frame_host: bool,
}

#[cfg(windows)]
struct ProcessHandle(HANDLE);

#[cfg(windows)]
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let context = unsafe { &mut *(lparam.0 as *mut EnumContext) };
    let mut pid = 0;
    if unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) } == 0 || pid == 0 {
        return BOOL(1);
    }
    let Some(facts) = (unsafe { window_facts(hwnd, pid, context) }) else {
        return BOOL(1);
    };
    if !eligible(&facts) {
        return BOOL(1);
    }
    let Some(mut info) = process_info(pid) else {
        return BOOL(1);
    };
    if info.is_frame_host {
        let Some(child_pid) = (unsafe { content_child(hwnd, pid) }) else {
            return BOOL(1);
        };
        if child_pid == context.own_pid {
            return BOOL(1);
        }
        let Some(child) = process_info(child_pid) else {
            return BOOL(1);
        };
        info = child;
    }
    add_fact(
        &mut context.windows,
        &facts,
        &info.key,
        &info.name,
        hwnd == context.foreground,
    );
    BOOL(1)
}

#[cfg(windows)]
unsafe fn window_facts(hwnd: HWND, pid: u32, context: &EnumContext) -> Option<WindowFacts> {
    let mut cloaked = 0_u32;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        )
    }
    .ok()?;
    let current_desktop = unsafe { context.desktop.IsWindowOnCurrentVirtualDesktop(hwnd) }
        .ok()?
        .as_bool();
    let style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32);
    let class = class_name(hwnd);
    let shell = hwnd == unsafe { GetShellWindow() }
        || matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        );
    Some(WindowFacts {
        visible: unsafe { IsWindowVisible(hwnd) }.as_bool(),
        minimized: unsafe { IsIconic(hwnd) }.as_bool(),
        cloaked: cloaked != 0,
        current_desktop,
        tool: style.contains(WS_EX_TOOLWINDOW),
        no_activate: style.contains(WS_EX_NOACTIVATE),
        shell,
        own: pid == context.own_pid,
    })
}

#[cfg(windows)]
fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0_u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if length <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..length as usize])
}

#[cfg(windows)]
struct ChildContext {
    parent_pid: u32,
    child_pid: Option<u32>,
}

#[cfg(windows)]
unsafe extern "system" fn enum_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let context = unsafe { &mut *(lparam.0 as *mut ChildContext) };
    let mut pid = 0;
    if unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) } != 0
        && pid != 0
        && pid != context.parent_pid
    {
        context.child_pid = Some(pid);
        return BOOL(0);
    }
    BOOL(1)
}

#[cfg(windows)]
unsafe fn content_child(hwnd: HWND, parent_pid: u32) -> Option<u32> {
    let mut context = ChildContext {
        parent_pid,
        child_pid: None,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(enum_child),
            LPARAM(&mut context as *mut ChildContext as isize),
        );
    }
    context.child_pid
}

#[cfg(windows)]
fn process_info(pid: u32) -> Option<ProcessInfo> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let handle = ProcessHandle(handle);
    let path = process_path(handle.0)?;
    let aumid = process_aumid(handle.0);
    let path_ref = Path::new(&path);
    let file_name = path_ref.file_name()?.to_string_lossy();
    let name = path_ref
        .file_stem()
        .unwrap_or(path_ref.as_os_str())
        .to_string_lossy()
        .into_owned();
    Some(ProcessInfo {
        key: app_key(aumid.as_deref(), &path),
        name,
        is_frame_host: file_name.eq_ignore_ascii_case("ApplicationFrameHost.exe"),
    })
}

#[cfg(windows)]
fn process_path(handle: HANDLE) -> Option<String> {
    let mut buffer = vec![0_u16; 1_024];
    let mut length = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

#[cfg(windows)]
fn process_aumid(handle: HANDLE) -> Option<String> {
    let mut length = 0;
    unsafe {
        let _ = GetApplicationUserModelId(handle, &mut length, None);
    }
    if length == 0 {
        return None;
    }
    let mut buffer = vec![0_u16; length as usize];
    let status =
        unsafe { GetApplicationUserModelId(handle, &mut length, Some(PWSTR(buffer.as_mut_ptr()))) };
    if status != WIN32_ERROR(0) {
        return None;
    }
    let end = buffer
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end]))
}
