//! When to be lit and when to be dark.
//!
//! The strip keeps its last colours when nothing drives it, and it has power also while the PC sleeps or is off. So
//! before the PC goes to sleep or shuts down, and when the program is stopped, the strip is switched off, unless the
//! settings say otherwise. A hidden window hears about all of these. The icon next to the clock belongs to it too.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::RegisterSuspendResumeNotification;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetMessageW, GetWindowThreadProcessId, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE,
    WM_DESTROY, WM_ENDSESSION, WM_POWERBROADCAST, WNDCLASSW,
};
use windows::core::{Owned, PCWSTR, w};

use crate::lights::Event;
use crate::{Result, tray};

const WINDOW_CLASS: PCWSTR = w!("ambimonitor-rs");

/// Windows waits about 2 seconds before it goes to sleep, and 5 before it ends a program at shutdown.
const SLEEP_PATIENCE: Duration = Duration::from_millis(1800);
const STOP_PATIENCE: Duration = Duration::from_millis(4500);

/// What the window needs. Windows calls it without a way to hand it something.
struct Host {
    lights: Sender<Event>,
    settings: Option<PathBuf>,
    /// The message that says that there is a new taskbar, which knows nothing of the icon.
    new_taskbar: u32,
}

static HOST: OnceLock<Host> = OnceLock::new();

impl Host {
    /// Tells the lights about something, and waits until they have dealt with it.
    fn announce(&self, event: fn(Sender<()>) -> Event, patience: Duration) {
        let (done, wait) = mpsc::channel();
        if self.lights.send(event(done)).is_ok() {
            _ = wait.recv_timeout(patience);
        }
    }
}

/// Follows the PC and the user until it is time to stop. The strip is off when this returns.
pub fn run(lights: Sender<Event>, settings: Option<PathBuf>) -> Result<()> {
    let run = || unsafe {
        let new_taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
        _ = HOST.set(Host { lights, settings, new_taskbar });

        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance,
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (no_style, plain) = (WINDOW_EX_STYLE::default(), WINDOW_STYLE::default());
        let window =
            CreateWindowExW(no_style, WINDOW_CLASS, WINDOW_CLASS, plain, 0, 0, 0, 0, None, None, Some(instance), None)?;
        // PCs with modern standby only announce sleep to windows that ask for it.
        _ = RegisterSuspendResumeNotification(window.into(), DEVICE_NOTIFY_WINDOW_HANDLE);
        tray::show(window);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
        Ok::<_, windows::core::Error>(())
    };
    run().map_err(|error| format!("Could not start: {error}"))
}

unsafe extern "system" fn window_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(host) = HOST.get() else { return unsafe { DefWindowProcW(window, message, wparam, lparam) } };
    match message {
        WM_POWERBROADCAST => {
            match wparam.0 as u32 {
                PBT_APMSUSPEND => host.announce(Event::Sleep, SLEEP_PATIENCE),
                // The second one comes only when a person woke the PC.
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => _ = host.lights.send(Event::Wake),
                _ => {}
            }
            return LRESULT(1);
        }
        // The PC shuts down or the user signs out. Windows ends the program once this returns.
        WM_ENDSESSION if wparam.0 != 0 => host.announce(Event::Stop, STOP_PATIENCE),
        WM_CLOSE => {
            host.announce(Event::Stop, STOP_PATIENCE);
            _ = unsafe { DestroyWindow(window) };
        }
        WM_DESTROY => {
            tray::hide(window);
            unsafe { PostQuitMessage(0) };
        }
        tray::MESSAGE => tray::react(window, lparam, host.settings.as_deref()),
        _ if message == host.new_taskbar => tray::show(window),
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

/// The copy of this program that is running, if there is one.
pub struct Running(HWND);

impl Running {
    pub fn find() -> Option<Self> {
        unsafe { FindWindowW(WINDOW_CLASS, None) }.ok().map(Self)
    }

    /// Asks it to stop, and returns whether it has.
    pub fn stop(&self) -> bool {
        unsafe {
            let mut id = 0;
            GetWindowThreadProcessId(self.0, Some(&mut id));
            let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) else { return false };
            let process = Owned::new(process);
            _ = PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0));
            WaitForSingleObject(*process, 2 * STOP_PATIENCE.as_millis() as u32) == WAIT_OBJECT_0
        }
    }
}

/// The date and time, for the log.
pub fn local_time() -> String {
    let time = unsafe { GetLocalTime() };
    let (date, clock) = ((time.wYear, time.wMonth, time.wDay), (time.wHour, time.wMinute, time.wSecond));
    format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", date.0, date.1, date.2, clock.0, clock.1, clock.2)
}
