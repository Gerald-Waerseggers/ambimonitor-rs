//! The monitors that are on.

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
    QueryDisplayConfig,
};
use windows::Win32::Foundation::{LUID, POINT};

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    /// As in the settings of Windows. If several have the same name, the others have a number.
    pub name: String,
    /// What programs call it, such as `\\.\DISPLAY1`.
    pub device: String,
    pub is_main: bool,
    /// Where its upper left corner is on the desktop.
    pub corner: POINT,
    /// How bright the white of ordinary programs is in HDR, where 1 stands for 80 nits.
    pub white: f32,
}

/// The monitor with this name. Without a name, or if it is not there, the main one.
pub fn find(name: &str) -> Option<Monitor> {
    let mut monitors = all();
    let index = monitors.iter().position(|monitor| monitor.name == name);
    let index = index.or_else(|| monitors.iter().position(|monitor| monitor.is_main))?;
    Some(monitors.swap_remove(index))
}

pub fn all() -> Vec<Monitor> {
    let Some((paths, modes)) = configuration() else { return Vec::new() };
    let mut monitors: Vec<Monitor> = Vec::new();
    for path in &paths {
        let (source, target) = (&path.sourceInfo, &path.targetInfo);
        let device: Option<DISPLAYCONFIG_SOURCE_DEVICE_NAME> =
            ask(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, source.adapterId, source.id);
        let Some(device) = device.map(|answer| text(&answer.viewGdiDeviceName)) else { continue };
        // Monitors that show the same picture count as one.
        if monitors.iter().any(|monitor| monitor.device == device) {
            continue;
        }

        let name: Option<DISPLAYCONFIG_TARGET_DEVICE_NAME> =
            ask(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, target.adapterId, target.id);
        let name = name.map(|answer| text(&answer.monitorFriendlyDeviceName)).filter(|name| !name.is_empty());
        let name = name.unwrap_or_else(|| device.trim_start_matches(r"\\.\").to_owned());
        let is_free = |name: &str| monitors.iter().all(|monitor| monitor.name != name);
        let name = if is_free(&name) {
            name
        } else {
            (2..).map(|number| format!("{name} ({number})")).find(|name| is_free(name)).unwrap_or_default()
        };

        let white: Option<DISPLAYCONFIG_SDR_WHITE_LEVEL> =
            ask(DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, target.adapterId, target.id);
        let white = white.map_or(1.0, |answer| answer.SDRWhiteLevel as f32 / 1000.0).max(1.0);
        // The main monitor is where the desktop starts.
        let mode = modes.get(unsafe { source.Anonymous.modeInfoIdx } as usize);
        let corner = mode.map(|mode| unsafe { mode.Anonymous.sourceMode.position });
        let corner = corner.map(|corner| POINT { x: corner.x, y: corner.y });
        let is_main = corner == Some(POINT::default());
        let corner = corner.unwrap_or_default();
        monitors.push(Monitor { name, device, is_main, corner, white });
    }
    monitors
}

/// Which monitors show what.
fn configuration() -> Option<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    let (mut path_count, mut mode_count) = (0, 0);
    unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count).ok().ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let (to_paths, to_modes) = (paths.as_mut_ptr(), modes.as_mut_ptr());
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, to_paths, &mut mode_count, to_modes, None)
            .ok()
            .ok()?;
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        Some((paths, modes))
    }
}

/// Asks about a monitor. The answer must be one of the structures that start with a header.
fn ask<T: Default>(question: DISPLAYCONFIG_DEVICE_INFO_TYPE, adapter: LUID, id: u32) -> Option<T> {
    let mut answer = T::default();
    let size = size_of::<T>() as u32;
    let header = (&raw mut answer).cast();
    unsafe {
        *header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: question, size, adapterId: adapter, id };
        (DisplayConfigGetDeviceInfo(header) == 0).then_some(answer)
    }
}

/// The text before the first zero.
fn text(wide: &[u16]) -> String {
    let length = wide.iter().position(|unit| *unit == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..length])
}
