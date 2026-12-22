//! Has the strip follow a monitor.

use std::time::{Duration, Instant};

use crate::ambient::{Ambient, Leds, Picture, STEP};
use crate::monitor;
use crate::protocol::Section;
use crate::screen::{Screen, Trouble};
use crate::settings::Settings;

/// How long to wait after a problem, at first and at most.
const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(4);

pub struct Follower {
    settings: Settings,
    leds: Leds,
    screen: Option<Screen>,
    ambient: Option<Ambient>,
    /// The latest picture.
    picture: Picture,
    /// When to look at the screen again.
    picture_due: Instant,
    /// When to go on. While the colours fade, that is every [`STEP`].
    due: Instant,
    /// How long to wait after the next problem.
    retry: Duration,
    /// Why there are no pictures.
    problem: Option<String>,
}

impl Follower {
    pub fn new(settings: &Settings, leds: Leds) -> Self {
        Self {
            settings: settings.clone(),
            leds,
            screen: None,
            ambient: None,
            picture: Picture::default(),
            picture_due: Instant::now(),
            due: Instant::now(),
            retry: FIRST_RETRY,
            problem: None,
        }
    }

    pub fn change(&mut self, settings: &Settings, leds: Leds) {
        let now = Instant::now();
        if settings.sync.monitor != self.settings.sync.monitor {
            self.screen = None;
            (self.picture_due, self.retry) = (now, FIRST_RETRY);
        }
        self.settings = settings.clone();
        self.leds = leds;
        self.due = now;
        // Until the screen changes there is no new picture, so this goes on with the last one.
        self.ambient = None;
        self.look(now);
    }

    /// Looks at the screen when it is time to, and lets the colours fade. If both stand still, this waits for a change,
    /// but no longer than `patience`. Returns when to go on.
    pub fn go_on(&mut self, patience: Duration) -> Instant {
        let began = Instant::now();
        if began < self.due {
            return self.due;
        }
        let is_new = if began < self.picture_due {
            false
        } else {
            match self.take_picture(patience) {
                Ok(is_new) => {
                    (self.problem, self.retry) = (None, FIRST_RETRY);
                    self.picture_due = Instant::now().max(self.picture_due + self.settings.sync.speed.interval());
                    is_new
                }
                Err(trouble) => {
                    self.screen = None;
                    self.picture_due = Instant::now() + self.retry;
                    // To see whether the desktop is back takes no time. A new start does, so there are fewer and fewer.
                    let is_hidden = matches!(trouble, Trouble::Hidden);
                    self.retry = if is_hidden { FIRST_RETRY } else { LAST_RETRY.min(2 * self.retry) };
                    self.problem = trouble.text();
                    false
                }
            }
        };

        let now = Instant::now();
        if is_new {
            self.look(now);
        } else if let Some(ambient) = &mut self.ambient {
            ambient.see(None, now);
        }
        self.due = if self.is_settled() { self.picture_due } else { now + STEP };
        self.due
    }

    /// Returns whether there is a new picture.
    fn take_picture(&mut self, patience: Duration) -> Result<bool, Trouble> {
        let patience = if self.is_settled() { patience } else { Duration::ZERO };
        let screen = match &mut self.screen {
            Some(screen) => screen,
            none => {
                let monitor = monitor::find(&self.settings.sync.monitor);
                none.insert(Screen::new(&monitor.ok_or_else(|| Trouble::Other("There is no monitor".into()))?)?)
            }
        };
        screen.next(patience, &mut self.picture)
    }

    /// Whether the colours stay as they are until the screen changes.
    fn is_settled(&self) -> bool {
        self.ambient.as_ref().is_none_or(Ambient::is_settled)
    }

    /// Takes in the latest picture.
    fn look(&mut self, now: Instant) {
        let size = [self.picture.width, self.picture.height];
        if size.contains(&0) {
            return;
        }
        self.ambient.take_if(|ambient| ambient.size() != size);
        let ambient = self.ambient.get_or_insert_with(|| Ambient::new(&self.settings, self.leds, size));
        ambient.see(Some(&self.picture), now);
    }

    /// The colours of all LEDs, or none if there was no picture yet.
    pub fn sections(&self) -> Vec<Section> {
        self.ambient.as_ref().map(Ambient::sections).unwrap_or_default()
    }

    /// The latest picture. It is empty if there was none yet.
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}
