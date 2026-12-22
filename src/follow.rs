//! Has the strip follow a monitor.

use std::time::{Duration, Instant};

use crate::ambient::{Ambient, Leds, Picture, STEP};
use crate::color::Rgb;
use crate::fullscreen::Watch;
use crate::monitor;
use crate::protocol::Section;
use crate::screen::{Screen, Trouble};
use crate::settings::Settings;

/// How long to wait after a problem, at first and at most.
const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(4);
/// How long it takes from the steady colour to those of the screen, and back.
const TURN: Duration = Duration::from_millis(800);

pub struct Follower {
    settings: Settings,
    leds: Leds,
    screen: Option<Screen>,
    ambient: Option<Ambient>,
    /// Whether something is in full screen, if that matters.
    full_screen: Option<Watch>,
    turn: Turn,
    /// The latest picture.
    picture: Picture,
    /// Whether the LEDs do not go by it yet.
    is_unseen: bool,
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
        let full_screen = settings.sync.only_full_screen.then(|| Watch::new(&settings.sync.monitor));
        let turn = Turn::new(full_screen.as_ref().is_none_or(Watch::is_on));
        Self {
            settings: settings.clone(),
            leds,
            screen: None,
            ambient: None,
            full_screen,
            turn,
            picture: Picture::default(),
            is_unseen: false,
            picture_due: Instant::now(),
            due: Instant::now(),
            retry: FIRST_RETRY,
            problem: None,
        }
    }

    pub fn change(&mut self, settings: &Settings, leds: Leds) {
        let now = Instant::now();
        let has_moved = settings.sync.monitor != self.settings.sync.monitor;
        if has_moved {
            self.screen = None;
            (self.picture_due, self.retry) = (now, FIRST_RETRY);
        }
        if !settings.sync.only_full_screen {
            self.full_screen = None;
        } else if has_moved || self.full_screen.is_none() {
            self.full_screen = Some(Watch::new(&settings.sync.monitor));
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
        if self.is_wanted(began) && began >= self.picture_due {
            match self.take_picture(patience) {
                Ok(is_new) => {
                    (self.problem, self.retry) = (None, FIRST_RETRY);
                    self.picture_due = Instant::now().max(self.picture_due + self.settings.sync.speed.interval());
                    self.is_unseen |= is_new;
                }
                Err(trouble) => {
                    self.screen = None;
                    self.picture_due = Instant::now() + self.retry;
                    // To see whether the desktop is back takes no time. A new start does, so there are fewer and fewer.
                    let is_hidden = matches!(trouble, Trouble::Hidden);
                    self.retry = if is_hidden { FIRST_RETRY } else { LAST_RETRY.min(2 * self.retry) };
                    self.problem = trouble.text();
                }
            }
        }

        let now = Instant::now();
        // This picture may already be the desktop after a film, which should not show for a moment.
        let is_wanted = self.is_wanted(now);
        if is_wanted && self.is_unseen {
            self.look(now);
        } else if let Some(ambient) = &mut self.ambient {
            ambient.see(None, now);
        }
        let to_screen = self.full_screen.as_ref().is_none_or(Watch::is_on);
        self.turn.go_on(to_screen && self.ambient.is_some(), now);
        if !to_screen && self.turn.is_steady() {
            self.let_go();
        }
        self.due = match &self.full_screen {
            _ if !self.is_settled() => now + STEP,
            Some(watch) if !is_wanted => watch.due(),
            Some(watch) => watch.due().min(self.picture_due),
            None => self.picture_due,
        };
        self.due
    }

    /// Whether the LEDs go by new pictures. They do not while it looks as if a film is over, until that is sure.
    fn is_wanted(&mut self, now: Instant) -> bool {
        self.full_screen.as_mut().is_none_or(|watch| {
            watch.go_on(&self.settings.sync.monitor, now);
            watch.is_on() && watch.is_sure()
        })
    }

    /// Stops taking pictures. This also frees most of the memory.
    fn let_go(&mut self) {
        (self.screen, self.ambient, self.picture, self.is_unseen) = (None, None, Picture::default(), false);
        (self.picture_due, self.retry) = (Instant::now(), FIRST_RETRY);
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
        self.turn.is_over() && self.ambient.as_ref().is_none_or(Ambient::is_settled)
    }

    /// Whether the LEDs only have colours of the screen.
    pub fn is_on_screen(&self) -> bool {
        self.turn.is_on_screen()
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
        self.is_unseen = false;
    }

    /// The colours of all LEDs, or none if there was no picture yet.
    pub fn sections(&self) -> Vec<Section> {
        let color = self.settings.steady_color();
        match &self.ambient {
            Some(ambient) if !self.turn.is_steady() => {
                let mut sections = ambient.sections();
                sections.iter_mut().for_each(|section| section.color = self.turn.mix(color, section.color));
                sections
            }
            None if self.turn.is_on_screen() => Vec::new(),
            _ => vec![Section { first: 1, color, last: self.leds.all }],
        }
    }

    /// The latest picture. It is empty if there was none yet.
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The way from the steady colour to those of the screen, and back.
struct Turn {
    /// From 0 for the steady colour to 1 for the screen.
    part: f64,
    /// How far this has got.
    time: Instant,
}

impl Turn {
    fn new(to_screen: bool) -> Self {
        Self { part: f64::from(u8::from(to_screen)), time: Instant::now() }
    }

    fn go_on(&mut self, to_screen: bool, now: Instant) {
        // It may have stood still for long, and must not start with a jump.
        let time = now.saturating_duration_since(self.time).min(2 * STEP);
        let step = time.as_secs_f64() / TURN.as_secs_f64();
        self.part = (self.part + if to_screen { step } else { -step }).clamp(0.0, 1.0);
        self.time = now;
    }

    fn is_steady(&self) -> bool {
        self.part == 0.0
    }

    fn is_on_screen(&self) -> bool {
        self.part == 1.0
    }

    fn is_over(&self) -> bool {
        self.is_steady() || self.is_on_screen()
    }

    fn mix(&self, Rgb(steady): Rgb, Rgb(screen): Rgb) -> Rgb {
        // It starts and arrives gently.
        let part = self.part * self.part * (3.0 - 2.0 * self.part);
        let mix = |from: u8, to: u8| (f64::from(from) + part * (f64::from(to) - f64::from(from))).round() as u8;
        Rgb(std::array::from_fn(|channel| mix(steady[channel], screen[channel])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORANGE: Rgb = Rgb([255, 61, 0]);
    const BLUE: Rgb = Rgb([0, 90, 255]);

    #[test]
    fn a_turn_is_smooth_both_ways() {
        let mut now = Instant::now();
        let mut turn = Turn::new(false);
        assert_eq!((turn.is_steady(), turn.mix(ORANGE, BLUE)), (true, ORANGE));
        // Long after the start.
        now += Duration::from_secs(60);
        for (to_screen, end) in [(true, BLUE), (false, ORANGE)] {
            let (mut last, mut steps) = (turn.mix(ORANGE, BLUE), 0);
            while steps == 0 || !turn.is_over() {
                turn.go_on(to_screen, now);
                let next = turn.mix(ORANGE, BLUE);
                let change = last.0.into_iter().zip(next.0).map(|(a, b)| a.abs_diff(b)).max().unwrap();
                assert!(change <= 10, "{last:?} becomes {next:?}");
                (last, steps, now) = (next, steps + 1, now + STEP);
            }
            assert_eq!(last, end);
            assert!((39..=41).contains(&steps), "{steps} steps");
            now += Duration::from_secs(60);
        }
    }

    #[test]
    fn a_turn_can_go_back_halfway() {
        let mut now = Instant::now();
        let mut turn = Turn::new(true);
        let mut last = turn.mix(ORANGE, BLUE);
        for to_screen in [[false; 20], [true; 20]].concat() {
            now += STEP;
            turn.go_on(to_screen, now);
            let next = turn.mix(ORANGE, BLUE);
            assert!(last.0.into_iter().zip(next.0).all(|(a, b)| a.abs_diff(b) <= 10), "{last:?} becomes {next:?}");
            last = next;
        }
        assert!(turn.part > 0.99);
    }
}
