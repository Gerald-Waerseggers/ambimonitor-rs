//! Whether a monitor shows something in full screen, such as a film or a game.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, WS_CAPTION,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::BOOL;

use crate::monitor;

/// How often to look. When the active window changes, that is at once.
const CHECK: Duration = Duration::from_millis(100);
/// How long something new has to last. Windows come and go while a program changes to full screen.
const SURE: Duration = Duration::from_millis(250);

/// Keeps an eye on a monitor.
pub struct Watch {
    is_on: bool,
    /// Since when it looks as if that has changed.
    doubt: Option<Instant>,
    /// The active window the last time, and where it was.
    active: (HWND, RECT),
    due: Instant,
}

impl Watch {
    pub fn new(monitor: &str) -> Self {
        Self { is_on: is_on(monitor), doubt: None, active: active(), due: Instant::now() + CHECK }
    }

    /// Looks at the monitor when it is time to.
    pub fn go_on(&mut self, monitor: &str, now: Instant) {
        let active = active();
        if now >= self.due || active != self.active {
            self.note(is_on(monitor), now);
            (self.active, self.due) = (active, now + CHECK);
        }
    }

    fn note(&mut self, seen: bool, now: Instant) {
        if seen == self.is_on {
            self.doubt = None;
        } else if now - *self.doubt.get_or_insert(now) >= SURE {
            (self.is_on, self.doubt) = (seen, None);
        }
    }

    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// Whether it did not look different the last time.
    pub fn is_sure(&self) -> bool {
        self.doubt.is_none()
    }

    /// When to look again.
    pub fn due(&self) -> Instant {
        self.due
    }
}

/// The window that has the keyboard, and where it is. This takes much less time than to look at all windows.
fn active() -> (HWND, RECT) {
    let mut place = RECT::default();
    unsafe {
        let window = GetForegroundWindow();
        _ = GetWindowRect(window, &mut place);
        (window, place)
    }
}

/// Whether the monitor with this name shows something in full screen now. The names are those of [`monitor::find`].
pub fn is_on(monitor: &str) -> bool {
    let Some(monitor) = monitor::find(monitor) else { return false };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        if !GetMonitorInfoW(MonitorFromPoint(monitor.corner, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            return false;
        }
        let mut search = Search { monitor: info.rcMonitor, free: info.rcWork, is_full: None };
        // From the front to the back. It reports an error when the search ends early.
        _ = EnumWindows(Some(next), LPARAM(&raw mut search as isize));
        search.is_full.unwrap_or(false)
    }
}

struct Search {
    monitor: RECT,
    /// The part of the monitor that the taskbar leaves to maximized windows.
    free: RECT,
    /// Known from the first window that tells.
    is_full: Option<bool>,
}

unsafe extern "system" fn next(window: HWND, search: LPARAM) -> BOOL {
    let search = unsafe { &mut *(search.0 as *mut Search) };
    search.is_full = search.judge(window);
    search.is_full.is_none().into()
}

impl Search {
    /// Whether this window is in full screen. It does not tell if it is hidden, or only something small on top of the
    /// others, such as the volume, a message, or a tooltip.
    fn judge(&self, window: HWND) -> Option<bool> {
        unsafe {
            if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
                return None;
            }
            let kind = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            if kind & (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE).0 != 0 {
                return None;
            }
            let is_topmost = kind & WS_EX_TOPMOST.0 != 0;
            let mut place = RECT::default();
            GetWindowRect(window, &mut place).ok()?;

            if covers(&place, &self.monitor) {
                if is_cloaked(window) || is_of_windows(window, is_topmost) {
                    return None;
                }
                // Without a taskbar, a maximized window is as large.
                let has_title = GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
                let is_maximized = IsZoomed(window).as_bool() && has_title && covers(&self.free, &self.monitor);
                Some(!is_maximized)
            } else {
                let is_in_front = !is_topmost
                    && is_seen(&place, &self.monitor)
                    && GetWindow(window, GW_OWNER).is_err()
                    && !is_cloaked(window);
                is_in_front.then_some(false)
            }
        }
    }
}

fn covers(window: &RECT, area: &RECT) -> bool {
    window.left <= area.left && window.top <= area.top && window.right >= area.right && window.bottom >= area.bottom
}

/// Whether more than a few pixels of a window are in an area.
fn is_seen(window: &RECT, area: &RECT) -> bool {
    const SMALL: i32 = 50;
    window.right.min(area.right) - window.left.max(area.left) > SMALL
        && window.bottom.min(area.bottom) - window.top.max(area.top) > SMALL
}

/// Whether Windows hides it. It does that with those on other virtual desktops, and with some that only wait.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    let size = size_of_val(&cloaked) as u32;
    let answer = unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size) };
    answer.is_ok() && cloaked != 0
}

/// Whether it belongs to Windows itself: the desktop, the list of windows for Alt+Tab, Start, or the lock screen.
fn is_of_windows(window: HWND, is_topmost: bool) -> bool {
    let mut class = [0_u16; 64];
    let process = |window| {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        process
    };
    unsafe {
        let desktop = GetShellWindow();
        let length = GetClassNameW(window, &mut class) as usize;
        window == desktop
            || is_topmost && process(window) == process(desktop)
            || String::from_utf16_lossy(&class[..length]) == "Windows.UI.Core.CoreWindow"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_has_to_last() {
        let start = Instant::now();
        let mut watch = Watch { is_on: false, doubt: None, active: active(), due: start };
        let mut note = |seen, time| {
            watch.note(seen, start + Duration::from_millis(time));
            (watch.is_on(), watch.is_sure())
        };
        assert_eq!(note(false, 0), (false, true));
        assert_eq!(note(true, 100), (false, false));
        assert_eq!(note(true, 200), (false, false));
        // It was only for a moment.
        assert_eq!(note(false, 300), (false, true));
        assert_eq!(note(true, 400), (false, false));
        assert_eq!(note(true, 600), (false, false));
        assert_eq!(note(true, 700), (true, true));
        assert_eq!(note(false, 800), (true, false));
        assert_eq!(note(false, 1100), (false, true));
    }

    #[test]
    fn only_a_window_over_all_of_the_monitor_covers_it() {
        let rect = |left, top, right, bottom| RECT { left, top, right, bottom };
        let monitor = rect(0, 0, 3840, 2160);
        assert!(covers(&monitor, &monitor));
        assert!(covers(&rect(-9, -9, 3849, 2169), &monitor));
        // A maximized window leaves room for the taskbar.
        assert!(!covers(&rect(-9, -9, 3849, 2109), &monitor));
        assert!(!covers(&rect(3840, 0, 5760, 1080), &monitor));

        assert!(is_seen(&rect(100, 100, 900, 700), &monitor));
        assert!(!is_seen(&rect(0, 0, 1, 1), &monitor));
        // One on the next monitor reaches over the edge a little.
        assert!(!is_seen(&rect(3831, -9, 5769, 1040), &monitor));
    }
}
