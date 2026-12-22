use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use ambimonitor_rs::color::Rgb;
use ambimonitor_rs::settings::{Area, Colors, Ear, Mode, OnExit, Settings, Source, Speed, Start, Style, Trial};

/// A new, empty folder.
fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn with(mode: Mode) -> Settings {
    Settings { mode, ..Settings::default() }
}

#[test]
fn a_file_keeps_everything() {
    let mut settings = Settings { on: false, mode: Mode::Rhythm, brightness: 40, ..Settings::default() };
    (settings.color, settings.on_exit) = (Rgb([1, 2, 3]), OnExit::Keep);
    (settings.sync.style, settings.sync.speed) = (Style::Game, Speed::Slow);
    (settings.sync.colors, settings.sync.area) = (Colors::Soft, Area::Center);
    (settings.sync.saturate, settings.sync.pause_for_mouse, settings.sync.only_full_screen) = (true, true, true);
    settings.sync.monitor = "Monitor \"A\" (2)".into();
    (settings.dynamic.effect, settings.dynamic.speed) = (7, 0);
    (settings.rhythm.effect, settings.rhythm.listen_to, settings.rhythm.sensitivity) = (3, Ear::Computer, 100);
    (settings.strip.starts_at, settings.strip.side_leds) = (Start::Right, Some(17));
    (settings.strip.limit_power, settings.strip.show_sides) = (false, true);
    assert_eq!(Settings::from_toml(&settings.to_toml()).unwrap(), settings);

    let path = folder("keeps").join("new").join("settings.toml");
    assert_eq!(Settings::load(&path), Ok(None));
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path), Ok(Some(settings)));
}

#[test]
fn a_file_needs_only_what_differs() {
    assert_eq!(Settings::from_toml("").unwrap(), Settings::default());
    let settings = Settings::from_toml("\u{feff}mode = \"dynamic\"\r\n[dynamic]\r\nspeed = 80\r\n").unwrap();
    let mut expected = with(Mode::Dynamic);
    expected.dynamic.speed = 80;
    assert_eq!(settings, expected);
}

#[test]
fn numbers_are_brought_into_range() {
    let text = "brightness = 0\n[dynamic]\neffect = 0\nspeed = 101\n[rhythm]\neffect = 200\nsensitivity = 255";
    let settings = Settings::from_toml(text).unwrap();
    assert_eq!(settings.brightness, 1);
    assert_eq!((settings.dynamic.effect, settings.dynamic.speed), (1, 100));
    assert_eq!((settings.rhythm.effect, settings.rhythm.sensitivity), (7, 100));
    let default = Settings::default();
    assert_eq!(Settings::from_toml(&default.to_toml()).unwrap(), default);
}

#[test]
fn mistakes_are_named_with_their_line() {
    let problem = |text| Settings::from_toml(text).unwrap_err();
    assert!(problem("on = true\nmode = \"disco\"").starts_with("line 2: unknown variant"));
    assert!(problem("on = true\ncolor = \"red\"").contains("line 2: \"red\" is not a colour"));
    assert!(problem("on = ").starts_with("line 1: "));
    assert!(problem("on = true\n\non = false").starts_with("line 3: "));
    assert!(problem("# \u{1f308}\n\u{1f308} = 1").starts_with("line 2: "));
    assert!(problem("brightness = -1").starts_with("line 1: "));
}

#[test]
fn a_running_program_follows_the_file_and_a_trial() {
    let path = folder("follows").join("settings.toml");
    let mut source = Source::new(path.clone());
    assert_eq!(source.changed(), Some(Ok(Settings::default())), "without a file");
    assert_eq!(source.changed(), None);

    with(Mode::Sync).save(&path).unwrap();
    assert_eq!(source.changed(), Some(Ok(with(Mode::Sync))));
    assert_eq!(source.changed(), None);

    let trial = Trial::start(&with(Mode::Dynamic), &path).unwrap();
    assert_eq!(source.changed(), Some(Ok(with(Mode::Dynamic))));
    assert_eq!(source.changed(), None);
    trial.change(&with(Mode::Rhythm)).unwrap();
    assert_eq!(source.changed(), Some(Ok(with(Mode::Rhythm))));
    drop(trial);
    assert_eq!(source.changed(), Some(Ok(with(Mode::Sync))), "back to what was saved");
    assert_eq!(source.changed(), None);

    // What a window that crashed leaves behind does not count.
    with(Mode::Dynamic).save(&path.with_file_name("preview.toml")).unwrap();
    assert_eq!(source.changed(), None);

    fs::write(&path, "mode = \"disco\"").unwrap();
    assert!(source.changed().unwrap().is_err());
    assert!(source.changed().unwrap().is_err(), "until it is solved");
    with(Mode::Rhythm).save(&path).unwrap();
    assert_eq!(source.changed(), Some(Ok(with(Mode::Rhythm))));
}

#[test]
fn a_file_can_be_written_in_several_ways() {
    let path = folder("names").join("settings.toml");
    let mut source = Source::new(path.clone());
    assert_eq!(source.changed(), Some(Ok(Settings::default())));
    let other_way = PathBuf::from(path.display().to_string().to_uppercase().replace('\\', "/"));
    let _trial = Trial::start(&with(Mode::Dynamic), &other_way).unwrap();
    assert_eq!(source.changed(), Some(Ok(with(Mode::Dynamic))));
}

#[test]
fn a_trial_with_another_file_does_not_count() {
    let own = folder("own").join("settings.toml");
    let mut source = Source::new(own.clone());
    assert_eq!(source.changed(), Some(Ok(Settings::default())));
    let elsewhere = folder("elsewhere").join("settings.toml");
    let _trial = Trial::start(&with(Mode::Dynamic), &elsewhere).unwrap();
    // Left over from a window that crashed.
    with(Mode::Sync).save(&own.with_file_name("preview.toml")).unwrap();
    assert_eq!(source.changed(), None);
    with(Mode::Rhythm).save(&own).unwrap();
    assert_eq!(source.changed(), Some(Ok(with(Mode::Rhythm))));
}

/// Waits as the running program does, until there are new settings.
fn next(source: &mut Source) -> Settings {
    let began = Instant::now();
    loop {
        source.wait();
        if let Some(settings) = source.changed() {
            assert!(began.elapsed() < Duration::from_secs(5), "after {:?}", began.elapsed());
            return settings.unwrap();
        }
    }
}

#[test]
fn a_trial_ends_when_the_window_crashes() {
    const WINDOW: &str = "AMBIMONITOR_RS_TRIAL";
    // This test starts itself again, and that copy plays the window.
    if let Some(path) = std::env::var_os(WINDOW) {
        let _trial = Trial::start(&with(Mode::Dynamic), &PathBuf::from(path)).unwrap();
        return thread::sleep(Duration::from_secs(20));
    }
    let path = folder("crashes").join("settings.toml");
    with(Mode::Sync).save(&path).unwrap();
    let mut source = Source::new(path.clone());
    assert_eq!(source.changed(), Some(Ok(with(Mode::Sync))));

    let mut window = Command::new(std::env::current_exe().unwrap());
    let mut window =
        window.args(["--exact", "a_trial_ends_when_the_window_crashes"]).env(WINDOW, &path).spawn().unwrap();
    assert_eq!(next(&mut source), with(Mode::Dynamic));
    window.kill().unwrap();
    window.wait().unwrap();
    assert_eq!(next(&mut source), with(Mode::Sync));
    assert!(path.with_file_name("preview.toml").exists(), "nobody was there to remove it");
}
