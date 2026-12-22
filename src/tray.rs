//! The icon next to the clock. A click opens the settings window, and a right click a menu.

use std::path::Path;
use std::process::Command;

use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetSystemMetrics, HMENU, IMAGE_ICON, LR_DEFAULTCOLOR,
    LoadImageW, MF_CHECKED, MF_SEPARATOR, MF_STRING, PostMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow,
    SetMenuDefaultItem, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
};
use windows::core::{HSTRING, PCWSTR};

use crate::log;
use crate::settings::{Mode, Settings};

/// What the icon sends to its window.
pub const MESSAGE: u32 = WM_APP;
/// `NIN_KEYSELECT`: the icon was chosen with the keyboard.
const KEY_SELECT: u32 = NIN_SELECT | 1;

pub fn show(window: HWND) {
    unsafe {
        let size = [SM_CXSMICON, SM_CYSMICON].map(|side| GetSystemMetrics(side));
        let module = GetModuleHandleW(None).ok().map(Into::into);
        // It is the program's own icon, see build.rs.
        let icon = LoadImageW(module, PCWSTR(1 as _), IMAGE_ICON, size[0], size[1], LR_DEFAULTCOLOR);
        let mut data = data(window);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = MESSAGE;
        data.hIcon = windows::Win32::UI::WindowsAndMessaging::HICON(icon.unwrap_or_default().0);
        for (to, from) in data.szTip.iter_mut().zip("Ambimonitor".encode_utf16()) {
            *to = from;
        }
        // Without a taskbar this fails, and once there is one it says so.
        _ = Shell_NotifyIconW(NIM_ADD, &data);
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
}

pub fn hide(window: HWND) {
    _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data(window)) };
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

/// Reacts to what somebody does with the icon.
pub fn react(window: HWND, lparam: LPARAM, settings: Option<&Path>) {
    match lparam.0 as u32 & 0xffff {
        NIN_SELECT | KEY_SELECT => open_settings(settings),
        WM_CONTEXTMENU => match menu(window, settings) {
            OPEN => open_settings(settings),
            SWITCH => change(settings, |settings| settings.on = !settings.on),
            QUIT => _ = unsafe { PostMessageW(Some(window), WM_CLOSE, Default::default(), Default::default()) },
            choice => {
                if let Some(mode) = choice.checked_sub(MODES).and_then(|index| Mode::ALL.get(index as usize)) {
                    change(settings, |settings| (settings.on, settings.mode) = (true, *mode));
                }
            }
        },
        _ => {}
    }
}

// The menu's entries. 0 is none of them.
const OPEN: u32 = 1;
const SWITCH: u32 = 2;
const QUIT: u32 = 3;
const MODES: u32 = 10;

/// Shows the menu and returns what was chosen.
fn menu(window: HWND, path: Option<&Path>) -> u32 {
    let settings = path.and_then(|path| Settings::load(path).ok().flatten()).unwrap_or_default();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        let add = |menu: HMENU, id: u32, label: &str, is_checked: bool| {
            let flags = if is_checked { MF_STRING | MF_CHECKED } else { MF_STRING };
            _ = AppendMenuW(menu, flags, id as usize, &HSTRING::from(label));
        };
        let line = |menu: HMENU| _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        add(menu, OPEN, "Settings", false);
        _ = SetMenuDefaultItem(menu, OPEN, 0);
        line(menu);
        add(menu, SWITCH, "On", settings.on);
        line(menu);
        for (id, mode) in (MODES..).zip(Mode::ALL) {
            add(menu, id, mode.label(), settings.on && *mode == settings.mode);
        }
        line(menu);
        add(menu, QUIT, "Quit", false);

        // Without this the menu stays open when somebody clicks elsewhere.
        _ = SetForegroundWindow(window);
        let mut at = POINT::default();
        _ = GetCursorPos(&mut at);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, window, None);
        _ = DestroyMenu(menu);
        chosen.0 as u32
    }
}

/// The lights follow the file, so this is all there is to do.
fn change(path: Option<&Path>, change: impl FnOnce(&mut Settings)) {
    if let Some(Err(problem)) = path.map(|path| Settings::change(path, change)) {
        log(&problem);
    }
}

fn open_settings(settings: Option<&Path>) {
    let Ok(program) = std::env::current_exe() else { return };
    let mut window = Command::new(program.with_file_name("ambimonitor-rs-settings.exe"));
    if let Some(settings) = settings {
        window.arg("--settings").arg(settings);
    }
    if let Err(error) = window.spawn() {
        log(&format!("Could not open the settings window: {error}"));
    }
}
