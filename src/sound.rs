//! How loud it is what the PC plays.

use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::core::Result;

/// The meter of the device that plays the sound.
pub struct Sound {
    devices: IMMDeviceEnumerator,
    /// The device's name for programs, and its meter.
    meter: Option<(String, IAudioMeterInformation)>,
    checked: Instant,
}

/// How often to look whether another device plays the sound.
const CHECK: Duration = Duration::from_secs(1);

impl Sound {
    pub fn new() -> Result<Self> {
        unsafe {
            // It is no problem if this thread did so before.
            _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let mut sound = Self { devices, meter: None, checked: Instant::now() };
            sound.check();
            Ok(sound)
        }
    }

    /// From 0 to 1. A PC without sound is silent.
    pub fn loudness(&mut self) -> f32 {
        if self.checked.elapsed() >= CHECK {
            self.check();
        }
        let peak = self.meter.as_ref().and_then(|(_, meter)| unsafe { meter.GetPeakValue() }.ok());
        peak.unwrap_or_else(|| {
            self.meter = None;
            0.0
        })
    }

    /// Takes the meter of the device that Windows uses now.
    fn check(&mut self) {
        self.checked = Instant::now();
        let find = || unsafe {
            let device: IMMDevice = self.devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let id = device.GetId()?;
            let name = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
            if self.meter.as_ref().is_some_and(|(current, _)| *current == name) {
                return Ok(None);
            }
            Ok::<_, windows::core::Error>(Some((name, device.Activate(CLSCTX_ALL, None)?)))
        };
        match find() {
            Ok(None) => {}
            Ok(meter) => self.meter = meter,
            Err(_) => self.meter = None,
        }
    }
}
