//! Decides what the strip shows, and keeps it at that.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::ambient::{self, Leds};
use crate::color::Rgb;
use crate::follow::Follower;
use crate::protocol::{Command, Info, Section};
use crate::settings::{Ear, Mode, OnExit, Settings, Start};
use crate::sound::Sound;
use crate::strip::{Signal, Strip};
use crate::{Result, log};

/// How long to wait before looking for the strip again.
const RETRY: Duration = Duration::from_secs(3);
/// How long to wait for a change on the screen before looking for other things to do.
const PATIENCE: Duration = Duration::from_millis(100);
/// How often to send the screen's colours when they stay the same, in case the strip missed the last ones.
const REPEAT: Duration = Duration::from_secs(1);
/// How often to send them at first, and for how long. Some of the strip's effects make it miss messages.
const SOON: Duration = Duration::from_millis(50);
const START: Duration = Duration::from_millis(500);
/// How often to listen to the PC.
const LISTEN: Duration = Duration::from_millis(20);
/// How often to send how loud it was. The strip takes up to 51 ms for each of these messages. If they came faster, they
/// would pile up in the strip, and the lights would be late.
const LOUDNESS: Duration = Duration::from_millis(60);
/// When to send a steady colour again. The strip does not say whether it got it.
const AGAIN: Duration = Duration::from_millis(250);
/// How long the strip is busy with a press of its button.
const BUTTON: Duration = Duration::from_millis(500);

/// What the lights have to know about.
pub enum Event {
    Settings(Settings),
    Strip(Signal),
    /// The PC goes to sleep. It waits until the sender is gone.
    Sleep(Sender<()>),
    Wake,
    /// The program stops. It waits until the sender is gone.
    Stop(Sender<()>),
}

pub struct Lights {
    events: Receiver<Event>,
    /// Finds the strip.
    open: Box<dyn Fn() -> Result<Strip> + Send>,
    settings: Settings,
    /// Where the settings are, for the button on the strip.
    file: Option<PathBuf>,
    is_asleep: bool,
    strip: Option<Lit>,
    /// When to look for the strip.
    retry: Instant,
    last_problem: String,
}

impl Lights {
    pub fn new(
        events: Receiver<Event>,
        open: impl Fn() -> Result<Strip> + Send + 'static,
        settings: Settings,
        file: Option<PathBuf>,
    ) -> Self {
        Self {
            events,
            open: Box::new(open),
            settings,
            file,
            is_asleep: false,
            strip: None,
            retry: Instant::now(),
            last_problem: String::new(),
        }
    }

    /// Keeps the strip lit until the program stops.
    pub fn run(mut self) {
        loop {
            let due = if self.is_asleep { None } else { self.go_on() };
            match self.wait(due) {
                Ok(Event::Settings(settings)) => self.settings = settings,
                Ok(Event::Strip(Signal::Button { sync })) => self.press(sync),
                Ok(Event::Strip(Signal::Gone)) if self.strip.is_some() => self.lose("The strip was unplugged".into()),
                Ok(Event::Strip(Signal::Gone)) => {}
                Ok(Event::Sleep(_done)) => {
                    self.is_asleep = true;
                    self.go_dark();
                }
                Ok(Event::Wake) => self.is_asleep = false,
                Ok(Event::Stop(_done)) => return self.go_dark(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Waits for the next event, but no longer than until something is due.
    fn wait(&self, due: Option<Instant>) -> std::result::Result<Event, RecvTimeoutError> {
        let Some(due) = due else { return self.events.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        let time = due.saturating_duration_since(Instant::now());
        if time > ambient::STEP {
            return self.events.recv_timeout(time);
        }
        // Windows ends such a wait up to 16 ms late, and the colours would not fade evenly. This one is exact.
        thread::sleep(time);
        self.events.try_recv().map_err(|error| match error {
            TryRecvError::Empty => RecvTimeoutError::Timeout,
            TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
        })
    }

    /// Does what is due, and returns when there is more to do. Without a time that is after the next event.
    fn go_on(&mut self) -> Option<Instant> {
        if self.strip.is_none() {
            if Instant::now() < self.retry {
                return Some(self.retry);
            }
            match (self.open)() {
                Ok(strip) => {
                    let (leds, [major, minor, patch]) = (strip.info.leds, strip.info.version);
                    log(&format!("connected to a strip with {leds} LEDs, firmware {major}.{minor}.{patch}"));
                    self.last_problem.clear();
                    self.strip = Some(Lit::new(strip));
                }
                Err(problem) => {
                    self.lose(problem);
                    return Some(self.retry);
                }
            }
        }
        match self.strip.as_mut()?.show(&self.settings) {
            Ok(due) => due,
            Err(problem) => {
                self.lose(problem);
                Some(self.retry)
            }
        }
    }

    /// Lets go of the strip and tries again later.
    fn lose(&mut self, problem: String) {
        if problem != self.last_problem {
            log(&format!("{problem}. Looking for it every few seconds."));
            self.last_problem = problem;
        }
        self.strip = None;
        self.retry = Instant::now() + RETRY;
    }

    /// Before the PC sleeps and before the program ends.
    fn go_dark(&mut self) {
        let Some(lit) = &mut self.strip else { return };
        if self.settings.on_exit == OnExit::Dark
            && let Err(problem) = lit.strip.switch_off()
        {
            self.lose(problem);
        } else {
            // Everything is sent again after this.
            lit.forget();
        }
    }

    /// The button on the strip switches between the screen's colours and effects that the strip plays by itself, which
    /// only it knows about. SyncLight counts that as a steady colour that it does not send.
    fn press(&mut self, sync: bool) {
        log(if sync { "the strip's button: follow the screen" } else { "the strip's button: leave it to the strip" });
        let change = |settings: &mut Settings| {
            settings.mode = if sync { Mode::Sync } else { Mode::Color };
            settings.on |= sync;
        };
        change(&mut self.settings);
        if let Some(lit) = &mut self.strip
            && !sync
        {
            lit.leave_alone(&self.settings);
        }
        if let Some(file) = &self.file
            && let Err(problem) = Settings::change(file, change)
        {
            log(&problem);
        }
        thread::sleep(BUTTON);
    }
}

/// The strip and what it shows.
struct Lit {
    strip: Strip,
    may_be_off: bool,
    /// What it knows, also while it is off.
    knows: Knows,
    /// The settings that it shows.
    shown: Option<Settings>,
    /// What is still to be done for them.
    task: Task,
}

#[derive(Default)]
struct Knows {
    not_to_type: bool,
    brightness: Option<u8>,
    speed: Option<u8>,
    sensitivity: Option<u8>,
}

enum Task {
    None,
    Repeat(Vec<Section>, Instant),
    Follow(Box<Follow>),
    Listen(Listen),
}

/// What the strip shows for some settings.
#[derive(Clone, Copy, PartialEq)]
enum Show {
    Dark,
    Color(Rgb),
    /// Each side of the monitor in its own colour.
    Sides(Leds, Start),
    Dynamic(u8),
    Rhythm(u8),
    /// The strip's effects for rhythm, with the sound of the PC.
    Loudness(u8),
    Screen,
}

impl Show {
    fn of(settings: &Settings, strip: &Info) -> Self {
        let leds = Leds::new(strip, settings.strip.side_leds);
        match settings.mode {
            _ if settings.strip.show_sides => Self::Sides(leds, settings.strip.starts_at),
            _ if !settings.on => Self::Dark,
            Mode::Color => Self::Color(settings.steady_color()),
            Mode::Sync => Self::Screen,
            // The strip counts from 0.
            Mode::Dynamic => Self::Dynamic(settings.dynamic.effect - 1),
            Mode::Rhythm if settings.rhythm.listen_to == Ear::Strip => Self::Rhythm(settings.rhythm.effect - 1),
            Mode::Rhythm => Self::Loudness(settings.rhythm.effect - 1),
        }
    }
}

/// The strip's number for the brightness. It does not go lower than 5.
fn level(settings: &Settings) -> u8 {
    (u32::from(settings.brightness) * 255 / 100).max(5) as u8
}

impl Lit {
    fn new(strip: Strip) -> Self {
        Self { strip, may_be_off: true, knows: Knows::default(), shown: None, task: Task::None }
    }

    /// Has everything sent again.
    fn forget(&mut self) {
        self.may_be_off = true;
        self.knows = Knows::default();
        self.shown = None;
        self.task = Task::None;
    }

    /// Takes the settings as shown.
    fn leave_alone(&mut self, settings: &Settings) {
        self.shown = Some(settings.clone());
        self.task = Task::None;
    }

    /// Has the strip show what the settings say, and returns when to go on with that.
    fn show(&mut self, settings: &Settings) -> Result<Option<Instant>> {
        if self.shown.as_ref() != Some(settings) {
            self.change(settings)?;
        }
        match &mut self.task {
            Task::None => Ok(None),
            Task::Repeat(sections, due) if *due <= Instant::now() => {
                self.strip.show(sections)?;
                self.task = Task::None;
                Ok(None)
            }
            Task::Repeat(_, due) => Ok(Some(*due)),
            Task::Follow(follow) => follow.go_on(&mut self.strip, settings).map(Some),
            Task::Listen(listen) => listen.go_on(&mut self.strip).map(Some),
        }
    }

    /// Tells the strip what is new in the settings.
    fn change(&mut self, new: &Settings) -> Result<()> {
        let show = Show::of(new, &self.strip.info);
        let mut is_same = self.shown.as_ref().is_some_and(|old| Show::of(old, &self.strip.info) == show);
        self.shown = Some(new.clone());

        // It may be that this would light it up when it is off.
        if show != Show::Dark {
            if std::mem::take(&mut self.may_be_off) {
                self.strip.wake_up()?;
            }
            let Knows { not_to_type, brightness, speed, sensitivity } = &mut self.knows;
            if !*not_to_type {
                self.strip.ask(Command::NoTyping)?;
                *not_to_type = true;
            }
            if brightness.replace(level(new)) != Some(level(new)) {
                self.strip.ask(Command::Brightness(level(new)))?;
                // Steady colours only take it over when they are sent again.
                is_same &= !matches!(show, Show::Color(_) | Show::Sides(..));
            }
            if speed.replace(new.dynamic.speed) != Some(new.dynamic.speed) {
                self.strip.ask(Command::DynamicSpeed(new.dynamic.speed))?;
            }
            if sensitivity.replace(new.rhythm.sensitivity) != Some(new.rhythm.sensitivity) {
                self.strip.ask(Command::Sensitivity(new.rhythm.sensitivity))?;
            }
        }

        let leds = Leds::new(&self.strip.info, new.strip.side_leds);
        if let Task::Follow(follow) = &mut self.task
            && show == Show::Screen
        {
            follow.follower.change(new, leds);
        } else if !is_same {
            // This ends what went on before.
            self.task = Task::None;
            self.task = match show {
                Show::Dark => {
                    self.strip.switch_off()?;
                    self.may_be_off = true;
                    Task::None
                }
                Show::Color(color) => self.show_steady(vec![Section { first: 1, color, last: leds.all }])?,
                Show::Sides(leds, starts_at) => self.show_steady(leds.sides(starts_at))?,
                Show::Dynamic(effect) => {
                    self.strip.ask(Command::Dynamic(effect))?;
                    Task::None
                }
                Show::Rhythm(effect) => {
                    self.strip.ask(Command::Rhythm(effect))?;
                    Task::None
                }
                Show::Loudness(effect) => Task::Listen(Listen::new(effect)),
                Show::Screen => Task::Follow(Box::new(Follow::new(new, leds))),
            };
        }
        Ok(())
    }

    fn show_steady(&mut self, sections: Vec<Section>) -> Result<Task> {
        self.strip.show(&sections)?;
        Ok(Task::Repeat(sections, Instant::now() + AGAIN))
    }
}

/// Sends the colours of the screen, or the steady colour while nothing is in full screen if that is asked for.
struct Follow {
    follower: Follower,
    /// When the first colours were sent.
    began: Option<Instant>,
    sent: Option<(Vec<Section>, Instant)>,
    mouse: Mouse,
    last_problem: Option<String>,
}

impl Follow {
    fn new(settings: &Settings, leds: Leds) -> Self {
        let follower = Follower::new(settings, leds);
        Self { follower, began: None, sent: None, mouse: Mouse::new(), last_problem: None }
    }

    fn go_on(&mut self, strip: &mut Strip, settings: &Settings) -> Result<Instant> {
        let is_new = self.began.is_none_or(|began| began.elapsed() < START);
        let (patience, repeat) = if is_new { (SOON, SOON) } else { (PATIENCE, REPEAT) };
        let due = self.follower.go_on(patience);
        let problem = self.follower.problem();
        if problem != self.last_problem.as_deref() {
            self.last_problem = problem.map(str::to_owned);
            log(problem.unwrap_or("following the screen again"));
        }

        let colors = self.follower.sections();
        let is_sent = |(sent, when): &(Vec<Section>, Instant)| *sent == colors && when.elapsed() < repeat;
        let waits = settings.sync.pause_for_mouse && self.follower.is_on_screen() && self.mouse.is_moving();
        if !(colors.is_empty() || waits || self.sent.as_ref().is_some_and(is_sent)) {
            strip.send(Command::Sync(&colors))?;
            self.began.get_or_insert_with(Instant::now);
            self.sent = Some((colors, Instant::now()));
        }
        Ok(due)
    }
}

/// Whether the mouse moves.
struct Mouse {
    place: POINT,
    checked: Instant,
    is_moving: bool,
}

impl Mouse {
    fn new() -> Self {
        Self { place: POINT::default(), checked: Instant::now(), is_moving: false }
    }

    fn is_moving(&mut self) -> bool {
        const CHECK: Duration = Duration::from_millis(100);
        if self.checked.elapsed() >= CHECK {
            self.checked = Instant::now();
            let mut place = self.place;
            _ = unsafe { GetCursorPos(&mut place) };
            self.is_moving = place != self.place;
            self.place = place;
        }
        self.is_moving
    }
}

/// Sends how loud it is what the PC plays.
struct Listen {
    effect: u8,
    sound: Option<Sound>,
    /// The loudest since the last message.
    loudest: f32,
    /// When to listen, and when to send something.
    due: Instant,
    message_due: Instant,
}

impl Listen {
    fn new(effect: u8) -> Self {
        let sound = Sound::new().inspect_err(|error| log(&format!("Could not listen to the PC: {}", error.message())));
        let now = Instant::now();
        Self { effect, sound: sound.ok(), loudest: 0.0, due: now, message_due: now }
    }

    fn go_on(&mut self, strip: &mut Strip) -> Result<Instant> {
        let now = Instant::now();
        if now >= self.due {
            self.loudest = self.sound.as_mut().map_or(0.0, Sound::loudness).max(self.loudest);
            self.due = now.max(self.due + LISTEN);
        }
        if now >= self.message_due {
            // Noise does not count.
            const SILENCE: f32 = 0.01;
            let loudness = Some(std::mem::take(&mut self.loudest)).filter(|loudness| *loudness > SILENCE);
            let level = loudness.map_or(0, |loudness| (100.0 * loudness.min(1.0)) as u8);
            strip.send(Command::Loudness { effect: self.effect, level })?;
            self.message_due = now.max(self.message_due + LOUDNESS);
        }
        Ok(self.due)
    }
}
