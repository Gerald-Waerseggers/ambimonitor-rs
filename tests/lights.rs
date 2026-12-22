//! What the strip is sent, seen by a strip that only exists here.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ambimonitor_rs::color::Rgb;
use ambimonitor_rs::lights::{Event, Lights};
use ambimonitor_rs::protocol::{Info, Message};
use ambimonitor_rs::settings::{Ear, Mode, OnExit, Settings, Start};
use ambimonitor_rs::strip::{Signal, Strip};

/// The messages without their numbers and checksums, such as "87 ff" for the brightness.
type Messages = Arc<Mutex<Vec<String>>>;

/// Takes messages as the strip does.
struct Device {
    messages: Messages,
    answers: SyncSender<Message>,
    /// How many messages it still misses.
    deaf: usize,
    /// How many it takes before it is unplugged.
    lasts: usize,
}

impl Write for Device {
    fn write(&mut self, report: &[u8]) -> io::Result<usize> {
        assert_eq!(report.len(), 65);
        if self.lasts == 0 {
            return Err(io::Error::other("unplugged"));
        }
        self.lasts -= 1;
        // The messages with the screen's colours are longer than this, but their first part is enough here.
        let content = match &report[1..] {
            [b'R', b'B', length, _, content @ ..] => &content[..usize::from(*length) - 5],
            [b'S', b'C', _, _, _, content @ ..] => &content[..1],
            _ => return Ok(report.len()),
        };
        if self.deaf > 0 {
            self.deaf -= 1;
            return Ok(report.len());
        }
        self.messages
            .lock()
            .unwrap()
            .push(content.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" "));
        if ![0x80, 0x86, 0x98].contains(&content[0]) {
            _ = self.answers.try_send(Message::Answer { id: report[4], info: None });
        }
        Ok(report.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The lights with such a strip.
struct Setup {
    events: Sender<Event>,
    messages: Messages,
    lights: JoinHandle<()>,
}

impl Setup {
    fn new(settings: Settings, file: Option<PathBuf>, deaf: usize, lasts: usize) -> Self {
        let (events, receiver) = mpsc::channel();
        let messages = Messages::default();
        let for_strip = Arc::clone(&messages);
        let open = move || {
            let (answers, receiver) = sync_channel(8);
            let device = Device { messages: Arc::clone(&for_strip), answers, deaf, lasts };
            let info = Info { model: "000501".into(), size: 34, leds: 71, version: [1, 8, 2] };
            Ok(Strip::over(device, receiver, info))
        };
        let lights = thread::spawn(move || Lights::new(receiver, open, settings, file).run());
        Self { events, messages, lights }
    }

    /// What was sent since the last call, once nothing more comes.
    fn sent(&self) -> Vec<String> {
        thread::sleep(Duration::from_millis(500));
        std::mem::take(&mut self.messages.lock().unwrap())
    }

    /// Announces something and waits for the lights, as for sleep.
    fn announce(&self, event: fn(Sender<()>) -> Event) {
        let (done, wait): (_, Receiver<()>) = mpsc::channel();
        self.events.send(event(done)).unwrap();
        // It is not used, but dropped.
        assert!(wait.recv_timeout(Duration::from_secs(5)) == Err(mpsc::RecvTimeoutError::Disconnected));
    }

    fn stop(self) -> Vec<String> {
        self.announce(Event::Stop);
        self.lights.join().unwrap();
        std::mem::take(&mut self.messages.lock().unwrap())
    }
}

/// The steady colour #ff3d00 on 71 LEDs, within the power limit.
const ORANGE: &str = "86 01 cd 31 00 47 48 00 00 00 fe";
/// Makes the strip quick, because it may be off.
const BLACK: &str = "86 01 00 00 00 47 48 00 00 00 fe";
/// All that the strip is told before it shows something.
const START: [&str; 5] = [BLACK, "93 00", "87 ff", "8a 32", "8b 14"];

fn with(change: impl FnOnce(&mut Settings)) -> Settings {
    let mut settings = Settings::default();
    change(&mut settings);
    settings
}

#[test]
fn only_what_is_new_is_sent() {
    let setup = Setup::new(Settings::default(), None, 0, usize::MAX);
    assert_eq!(setup.sent(), [&START[..], &[ORANGE, ORANGE]].concat());

    let half = with(|settings| settings.brightness = 50);
    setup.events.send(Event::Settings(half.clone())).unwrap();
    assert_eq!(setup.sent(), ["87 7f", ORANGE, ORANGE]);

    // The same settings again.
    setup.events.send(Event::Settings(half.clone())).unwrap();
    assert!(setup.sent().is_empty());

    let mut effect = half;
    (effect.mode, effect.dynamic.effect, effect.dynamic.speed) = (Mode::Dynamic, 7, 100);
    setup.events.send(Event::Settings(effect.clone())).unwrap();
    assert_eq!(setup.sent(), ["8a 00", "85 02 06"]);
    // A new speed does not start the effect over.
    effect.dynamic.speed = 0;
    setup.events.send(Event::Settings(effect)).unwrap();
    assert_eq!(setup.sent(), ["8a 64"]);

    assert_eq!(setup.stop(), ["97"]);
}

#[test]
fn the_strip_can_be_off() {
    let setup = Setup::new(with(|settings| settings.on = false), None, 0, usize::MAX);
    assert_eq!(setup.sent(), ["97"]);
    let microphone = with(|settings| settings.mode = Mode::Rhythm);
    setup.events.send(Event::Settings(microphone)).unwrap();
    assert_eq!(setup.sent(), [&START[..], &["85 03 00"]].concat());
    setup.events.send(Event::Settings(with(|settings| settings.on = false))).unwrap();
    assert_eq!(setup.sent(), ["97"]);
    // It still knows its settings.
    setup.events.send(Event::Settings(Settings::default())).unwrap();
    assert_eq!(setup.sent(), [BLACK, ORANGE, ORANGE]);
    setup.stop();
}

#[test]
fn each_side_can_have_its_own_color() {
    let setup = Setup::new(Settings::default(), None, 0, usize::MAX);
    setup.sent();
    let mut settings = with(|settings| settings.strip.show_sides = true);
    setup.events.send(Event::Settings(settings.clone())).unwrap();
    let sides = "86 01 ff 00 00 0f 10 00 ff 00 38 39 00 00 ff 47 48 00 00 00 fe";
    assert_eq!(setup.sent(), [sides, sides]);
    (settings.strip.starts_at, settings.strip.side_leds) = (Start::Right, Some(17));
    setup.events.send(Event::Settings(settings)).unwrap();
    let sides = "86 01 00 00 ff 11 12 00 ff 00 36 37 ff 00 00 47 48 00 00 00 fe";
    assert_eq!(setup.sent(), [sides, sides]);
    setup.stop();
}

#[test]
fn it_is_dark_while_the_pc_sleeps() {
    let setup = Setup::new(Settings::default(), None, 0, usize::MAX);
    setup.sent();
    setup.announce(Event::Sleep);
    assert_eq!(setup.sent(), ["97"]);
    // Nothing is sent in the meantime.
    setup.events.send(Event::Settings(with(|settings| settings.color = Rgb([0, 0, 255])))).unwrap();
    assert!(setup.sent().is_empty());
    setup.events.send(Event::Wake).unwrap();
    let blue = "86 01 00 00 ff 47 48 00 00 00 fe";
    assert_eq!(setup.sent(), [&START[..], &[blue, blue]].concat());
    setup.stop();
}

#[test]
fn the_last_colors_can_stay() {
    let setup = Setup::new(with(|settings| settings.on_exit = OnExit::Keep), None, 0, usize::MAX);
    setup.sent();
    setup.announce(Event::Sleep);
    assert!(setup.sent().is_empty());
    assert!(setup.stop().is_empty());
}

#[test]
fn the_sound_of_the_pc_is_sent_all_the_time() {
    let sound = |settings: &mut Settings| {
        (settings.mode, settings.rhythm.effect, settings.rhythm.listen_to) = (Mode::Rhythm, 3, Ear::Computer);
    };
    let setup = Setup::new(with(sound), None, 0, usize::MAX);
    let sent = setup.sent();
    assert_eq!(sent[..5], START);
    // More than this would pile up in the strip.
    assert!((6..=9).contains(&sent[5..].len()), "{} times in half a second", sent[5..].len());
    assert!(sent[5..].iter().all(|message| message.starts_with("98 02 ")), "{sent:?}");
    setup.stop();
}

#[test]
fn the_first_colors_of_the_screen_are_sent_several_times() {
    let setup = Setup::new(with(|settings| settings.mode = Mode::Sync), None, 0, usize::MAX);
    let sent = setup.sent();
    assert_eq!(sent[..5], START);
    assert!(sent[5..].iter().all(|message| message == "80"), "{sent:?}");
    // While the PC is locked, nobody gets to see the screen.
    assert!(sent.len() == 5 || sent.len() >= 9, "{} times", sent.len() - 5);
    setup.stop();
}

#[test]
fn messages_that_the_strip_missed_are_sent_again() {
    // The black at the start is the first one, and nobody notices that it is missing.
    let setup = Setup::new(Settings::default(), None, 3, usize::MAX);
    thread::sleep(Duration::from_millis(1000));
    assert_eq!(setup.sent(), [&START[1..], &[ORANGE, ORANGE]].concat());
    setup.stop();
}

#[test]
fn a_strip_that_was_unplugged_is_found_again() {
    let setup = Setup::new(Settings::default(), None, 0, 2);
    assert_eq!(setup.sent(), START[..2]);
    thread::sleep(Duration::from_secs(3));
    assert_eq!(setup.sent(), START[..2]);
    setup.stop();
}

#[test]
fn the_button_on_the_strip_changes_the_settings() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("button");
    _ = fs::remove_dir_all(&folder);
    let file = folder.join("settings.toml");
    let green = with(|settings| (settings.on, settings.color) = (false, Rgb([0, 255, 0])));
    green.save(&file).unwrap();

    let setup = Setup::new(green.clone(), Some(file.clone()), 0, usize::MAX);
    setup.sent();
    setup.events.send(Event::Strip(Signal::Button { sync: true })).unwrap();
    setup.sent();
    let follows = Settings { on: true, mode: Mode::Sync, ..green.clone() };
    assert_eq!(Settings::load(&file), Ok(Some(follows)));

    // Then the strip shows something of its own, which must stay.
    setup.events.send(Event::Strip(Signal::Button { sync: false })).unwrap();
    setup.sent();
    let left_alone = Settings { on: true, mode: Mode::Color, ..green };
    assert_eq!(Settings::load(&file), Ok(Some(left_alone.clone())));
    setup.events.send(Event::Settings(left_alone)).unwrap();
    assert!(setup.sent().is_empty());
    setup.stop();
}
