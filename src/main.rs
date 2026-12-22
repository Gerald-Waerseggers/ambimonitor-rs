//! Keeps the strip lit until it is told to stop. See README.md.

// It has no window, and a terminal that starts it does not wait for it.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Sender};
use std::thread;

use ambimonitor_rs::lifecycle::{self, Running};
use ambimonitor_rs::lights::{Event, Lights};
use ambimonitor_rs::log;
use ambimonitor_rs::settings::{self, Settings, Source};
use ambimonitor_rs::strip::Strip;
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let problem = match (arguments.as_slice(), Running::find()) {
        ([], None) => return run(settings::default_path()),
        (["--settings", file], None) => return run(Some(file.into())),
        ([] | ["--settings", _], Some(_)) => "It is already running. Use --stop to stop it.",
        (["--stop"], None) => return ExitCode::SUCCESS,
        (["--stop"], Some(running)) if running.stop() => return ExitCode::SUCCESS,
        (["--stop"], Some(_)) => "The running copy did not stop.",
        _ => "Usage: ambimonitor-rs [--settings FILE | --stop]",
    };
    tell(problem);
    ExitCode::FAILURE
}

/// Shows a line in the terminal that started the program, if there is one.
fn tell(line: &str) {
    _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    eprintln!("{line}");
}

fn run(file: Option<PathBuf>) -> ExitCode {
    log("starting");
    // Without this Windows would enlarge the menu of the icon like a picture.
    _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let mut source = file.clone().map(Source::new);
    let settings = match source.as_mut().and_then(Source::changed) {
        Some(Ok(settings)) => settings,
        Some(Err(problem)) => {
            log(&format!("{problem}. Using the default settings."));
            Settings::default()
        }
        None => Settings::default(),
    };

    let (sender, events) = mpsc::channel();
    let signals = sender.clone();
    let open = move || {
        let signals = signals.clone();
        Strip::open(move |signal| _ = signals.send(Event::Strip(signal)))
    };
    let for_button = file.clone();
    thread::spawn(move || Lights::new(events, open, settings, for_button).run());
    if let Some(source) = source {
        let sender = sender.clone();
        thread::spawn(move || follow(source, &sender));
    }
    let result = lifecycle::run(sender, file);
    log(result.as_ref().err().map_or("stopped", String::as_str));
    if result.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Tells the lights about changes of the settings.
fn follow(mut source: Source, lights: &Sender<Event>) {
    let mut last_problem = String::new();
    loop {
        source.wait();
        match source.changed() {
            Some(Ok(settings)) => {
                last_problem.clear();
                if lights.send(Event::Settings(settings)).is_err() {
                    return;
                }
            }
            Some(Err(problem)) if problem != last_problem => {
                log(&format!("{problem}. Keeping the settings in use."));
                last_problem = problem;
            }
            Some(Err(_)) | None => {}
        }
    }
}
