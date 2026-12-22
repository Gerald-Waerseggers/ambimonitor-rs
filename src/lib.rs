//! Drives the LED strip around the monitor, as SyncLight does.
//!
//! * [`settings`] is the file that the settings window writes and the running program follows.
//! * [`lights`] decides what the strip shows, and [`strip`] and [`protocol`] get it there.
//! * [`follow`] has the strip follow the screen: [`screen`] takes small pictures of a [`monitor`], and [`ambient`]
//!   works out the colours of the LEDs from them. [`fullscreen`] is for those who only want that with films and games.
//! * [`sound`] tells how loud it is what the PC plays.
//! * [`lifecycle`] follows sleep, shutdown and requests to stop, and [`tray`] is the icon next to the clock.
//!
//! `docs/SYNCLIGHT.md` tells how SyncLight does all this.

use std::fs::File;
use std::io::Write;
use std::sync::OnceLock;

pub mod ambient;
pub mod autostart;
pub mod color;
pub mod follow;
pub mod fullscreen;
pub mod lifecycle;
pub mod lights;
pub mod monitor;
pub mod protocol;
pub mod screen;
pub mod settings;
pub mod sound;
pub mod strip;
pub mod tray;

/// Errors are only ever shown, so they are plain text.
pub type Result<T> = std::result::Result<T, String>;

/// Writes a line to `ambimonitor-rs.log`, next to the program. The file starts over each time the program starts.
pub fn log(line: &str) {
    static FILE: OnceLock<Option<File>> = OnceLock::new();
    let file = FILE.get_or_init(|| File::create(std::env::current_exe().ok()?.with_extension("log")).ok());
    if let Some(mut file) = file.as_ref() {
        _ = file.write_all(format!("{} {line}\n", lifecycle::local_time()).as_bytes());
    }
}
