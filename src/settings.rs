//! The settings, which the settings window writes and the running program follows.
//!
//! They are in `%APPDATA%\ambimonitor-rs\settings.toml`. While the settings window tries something on the strip, that
//! is in `preview.toml` next to it, and counts for as long as the window holds [`Trial`].

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
};
use windows::core::{HSTRING, Owned};

use crate::Result;
use crate::color::Rgb;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub on: bool,
    pub mode: Mode,
    /// In percent.
    pub brightness: u8,
    /// The one of [`Mode::Color`].
    pub color: Rgb,
    /// What happens to the strip when the program stops, and when the PC goes to sleep or shuts down.
    pub on_exit: OnExit,
    pub sync: SyncSettings,
    pub dynamic: DynamicSettings,
    pub rhythm: RhythmSettings,
    pub strip: StripSettings,
}

macro_rules! choices {
    ($(#[$about:meta])* $name:ident { $($(#[$choice_about:meta])* $choice:ident = $label:literal),+ $(,)? }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { $($(#[$choice_about])* $choice),+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$choice),+];

            /// What the settings window calls it.
            pub fn label(self) -> &'static str {
                match self { $(Self::$choice => $label),+ }
            }
        }
    };
}

choices! {
    Mode {
        #[default]
        Color = "Color",
        /// The strip has the colours of the screen's edges.
        Sync = "Screen sync",
        /// The strip's own moving effects.
        Dynamic = "Dynamic",
        /// Those that move to sound.
        Rhythm = "Rhythm",
    }
}

choices! {
    OnExit {
        #[default]
        Dark = "Switch the strip off",
        Keep = "Keep the last colors",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct SyncSettings {
    pub style: Style,
    pub speed: Speed,
    pub colors: Colors,
    pub area: Area,
    /// Makes pale colours strong.
    pub saturate: bool,
    /// Without something in full screen, the strip has the colour of [`Mode::Color`].
    pub only_full_screen: bool,
    /// The strip stands still for as long as the mouse moves.
    pub pause_for_mouse: bool,
    /// The name of the monitor to follow, as in the settings of Windows. The main one if this is empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub monitor: String,
}

choices! {
    Style {
        /// Colours fade into each other, and black bars around the picture do not count.
        #[default]
        Movie = "Movie",
        /// Every change shows at once.
        Game = "Game",
    }
}

choices! {
    Speed {
        #[default]
        ExtremelyFast = "Extremely fast",
        Fast = "Fast",
        Normal = "Normal",
        Slow = "Slow",
    }
}

impl Speed {
    /// The time between two pictures of the screen.
    pub fn interval(self) -> Duration {
        Duration::from_millis(match self {
            Self::ExtremelyFast => 20,
            Self::Fast => 30,
            Self::Normal => 40,
            Self::Slow => 120,
        })
    }

    /// How slowly colours fade in the smooth style. They are halfway after 1.678 times this, which is when they are with
    /// SyncLight. That shows the average of ten pictures: it takes one in each interval, and needs 34 ms for it on a 4K
    /// monitor, because it copies the whole screen to the processor.
    pub fn fade(self) -> Duration {
        (5 * (self.interval() + Duration::from_millis(34))).div_f64(1.678)
    }
}

choices! {
    /// How the colour of a part of the screen is found.
    Colors {
        /// From the middle of it.
        #[default]
        Vivid = "Vivid",
        /// The average of all of it.
        Soft = "Soft",
    }
}

choices! {
    Area {
        #[default]
        Edge = "The edges",
        /// The middle part of the screen, spread over the strip.
        Center = "The center",
    }
}

/// The strip has this many effects of each kind.
pub const EFFECTS: u8 = 7;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct DynamicSettings {
    /// From 1 to [`EFFECTS`].
    pub effect: u8,
    /// In percent.
    pub speed: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct RhythmSettings {
    /// From 1 to [`EFFECTS`].
    pub effect: u8,
    pub listen_to: Ear,
    /// Of the strip's microphone, in percent.
    pub sensitivity: u8,
}

choices! {
    Ear {
        /// The strip's own microphone.
        #[default]
        Strip = "The strip's microphone",
        /// What the PC plays.
        Computer = "This computer's sound",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct StripSettings {
    pub starts_at: Start,
    /// How many LEDs are on each side of the monitor. The others are along the top. Without it this depends on the size
    /// that the strip is made for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side_leds: Option<u8>,
    /// Keeps the strip from drawing more power than a USB port has.
    pub limit_power: bool,
    /// Gives each side of the monitor a colour of its own, whatever the mode is. Only the settings window uses this,
    /// to help find the right number of LEDs.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub show_sides: bool,
}

choices! {
    /// Where the strip's first LED is, seen from the front.
    Start {
        #[default]
        Left = "Bottom left",
        Right = "Bottom right",
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: true,
            mode: Mode::default(),
            brightness: 100,
            color: Rgb([0xff, 0x3d, 0x00]),
            on_exit: OnExit::default(),
            sync: SyncSettings::default(),
            dynamic: DynamicSettings::default(),
            rhythm: RhythmSettings::default(),
            strip: StripSettings::default(),
        }
    }
}

impl Default for DynamicSettings {
    fn default() -> Self {
        Self { effect: 1, speed: 50 }
    }
}

impl Default for RhythmSettings {
    fn default() -> Self {
        Self { effect: 1, listen_to: Ear::default(), sensitivity: 20 }
    }
}

impl Default for StripSettings {
    fn default() -> Self {
        Self { starts_at: Start::default(), side_leds: None, limit_power: true, show_sides: false }
    }
}

impl Settings {
    /// The colour of [`Mode::Color`] as the LEDs get it.
    pub fn steady_color(&self) -> Rgb {
        if self.strip.limit_power { self.color.within_power_limit() } else { self.color }
    }

    pub fn from_toml(text: &str) -> Result<Self> {
        // Some Windows editors start a file with a byte-order mark.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut settings: Self = toml::from_str(text).map_err(|error| {
            let before = text.bytes().take(error.span().map_or(0, |span| span.start));
            format!("line {}: {}", before.filter(|byte| *byte == b'\n').count() + 1, error.message())
        })?;
        settings.brightness = settings.brightness.clamp(1, 100);
        settings.dynamic.effect = settings.dynamic.effect.clamp(1, EFFECTS);
        settings.dynamic.speed = settings.dynamic.speed.min(100);
        settings.rhythm.effect = settings.rhythm.effect.clamp(1, EFFECTS);
        settings.rhythm.sensitivity = settings.rhythm.sensitivity.min(100);
        Ok(settings)
    }

    pub fn to_toml(&self) -> String {
        let settings = toml::to_string(self).expect("all settings can be written as TOML");
        format!(
            "# The settings of ambimonitor-rs, written by its settings window. The strip follows this file.\n{settings}"
        )
    }

    /// Reads a file. There need not be one.
    pub fn load(path: &Path) -> Result<Option<Self>> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text).map(Some).map_err(|problem| format!("{}, {problem}", name(path))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("Could not read {}: {error}", name(path))),
        }
    }

    /// Writes a file, by way of a temporary one, so that nobody ever reads half of it.
    pub fn save(&self, path: &Path) -> Result<()> {
        let write = || {
            path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            let new = path.with_extension("new");
            std::fs::write(&new, self.to_toml())?;
            std::fs::rename(new, path)
        };
        write().map_err(|error| format!("Could not write {}: {error}", name(path)))
    }

    /// Changes a file, for the icon next to the clock and the button on the strip.
    pub fn change(path: &Path, change: impl FnOnce(&mut Self)) -> Result<()> {
        let mut settings = Self::load(path)?.unwrap_or_default();
        change(&mut settings);
        settings.save(path)
    }
}

/// The name of a file, for messages.
fn name(path: &Path) -> std::path::Display<'_> {
    path.file_name().map_or(path, Path::new).display()
}

/// `%APPDATA%\ambimonitor-rs\settings.toml`.
pub fn default_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("ambimonitor-rs").join("settings.toml"))
}

/// The file with the settings that are being tried.
fn preview_path(settings: &Path) -> PathBuf {
    settings.with_file_name("preview.toml")
}

/// The settings that count at the moment, as the running program follows them.
pub struct Source {
    saved: Watch,
    preview: Watch,
    trying: bool,
    /// Tells when a file in the folder changes.
    folder: Option<Changes>,
}

impl Source {
    pub fn new(path: PathBuf) -> Self {
        let folder = path.parent().and_then(|folder| {
            // Windows can only watch a folder that is there.
            std::fs::create_dir_all(folder).ok()?;
            Changes::of(folder)
        });
        Self { preview: Watch::new(preview_path(&path)), saved: Watch::new(path), trying: false, folder }
    }

    /// The settings, if they changed since the last call. The first call always has them. A problem comes back with
    /// every call until it is solved.
    pub fn changed(&mut self) -> Option<Result<Settings>> {
        // A preview without a trial is left over from a window that crashed.
        let trying = self.preview.path.exists() && Trial::is_on(&self.preview.path);
        let switched = trying != self.trying;
        self.trying = trying;
        let file = if trying { &mut self.preview } else { &mut self.saved };
        if !(file.changed() || switched) {
            return None;
        }
        let settings = Settings::load(&file.path);
        match settings {
            // The trial ended this very moment.
            Ok(None) if trying => return None,
            // Another program may have the file open for a moment.
            Err(_) => file.seen = None,
            _ => {}
        }
        Some(settings.map(Option::unwrap_or_default))
    }

    /// Waits until there may be something new, without using the processor in the meantime.
    pub fn wait(&self) {
        let often = Duration::from_millis(250);
        match &self.folder {
            // Nothing tells when a window crashes during a trial, and after a problem it is worth another look soon.
            Some(folder) if self.trying || self.saved.seen.is_none() => folder.wait(often.as_millis() as u32),
            Some(folder) => folder.wait(INFINITE),
            None => std::thread::sleep(often),
        }
    }
}

/// A file, watched by its time of change and size.
pub struct Watch {
    path: PathBuf,
    seen: Option<Option<(SystemTime, u64)>>,
}

impl Watch {
    pub fn new(path: PathBuf) -> Self {
        Self { path, seen: None }
    }

    /// Whether the file changed, appeared or disappeared since the last call, or this is the first.
    pub fn changed(&mut self) -> bool {
        let stamp = std::fs::metadata(&self.path).ok().and_then(|file| Some((file.modified().ok()?, file.len())));
        self.seen.replace(stamp) != Some(stamp)
    }
}

/// What Windows tells about the files in a folder.
struct Changes(HANDLE);

// The handle can be used from every thread.
unsafe impl Send for Changes {}

impl Changes {
    fn of(folder: &Path) -> Option<Self> {
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
        unsafe { FindFirstChangeNotificationW(&HSTRING::from(folder), false, what) }.ok().map(Self)
    }

    /// Waits for a change since the last call, but no longer than so many milliseconds.
    fn wait(&self, patience: u32) {
        unsafe {
            if WaitForSingleObject(self.0, patience) == WAIT_OBJECT_0 {
                _ = FindNextChangeNotification(self.0);
            }
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

/// Settings that are shown on the strip without being saved. It ends when this is dropped, or when the program that
/// has it ends in whatever way.
pub struct Trial {
    path: PathBuf,
    _lock: Owned<HANDLE>,
}

/// The name of a mutex that exists during a trial with this file.
fn lock_name(preview: &Path) -> HSTRING {
    let path = std::path::absolute(preview).unwrap_or_else(|_| preview.to_owned());
    // A name can be neither as long as a path nor have its backslashes.
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    HSTRING::from(format!(r"Local\ambimonitor-rs trial {:x}", hasher.finish()))
}

impl Trial {
    pub fn start(settings: &Settings, path: &Path) -> Result<Self> {
        // The file comes last, because the running program looks when it appears.
        let path = preview_path(path);
        let lock = unsafe { CreateMutexW(None, false, &lock_name(&path)) };
        let lock = lock.map_err(|error| format!("Could not try this on the strip: {error}"))?;
        let trial = Self { path, _lock: unsafe { Owned::new(lock) } };
        trial.change(settings)?;
        Ok(trial)
    }

    pub fn change(&self, settings: &Settings) -> Result<()> {
        settings.save(&self.path)
    }

    fn is_on(preview: &Path) -> bool {
        let lock = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &lock_name(preview)) };
        lock.is_ok_and(|lock| {
            drop(unsafe { Owned::new(lock) });
            true
        })
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        _ = std::fs::remove_file(&self.path);
    }
}
