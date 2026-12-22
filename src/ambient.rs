//! What the LEDs show while they follow the screen.
//!
//! The screen is divided into fields. The LEDs of the strip share the fields along its left side, its top and its
//! right side. While the screen stands still, they have nearly the same colours as with SyncLight. When something moves,
//! they do not flicker: each LED only goes by what is next to it, and fades to its new colour.

use std::time::{Duration, Instant};

use crate::color::Rgb;
use crate::protocol::{Info, Section};
use crate::settings::{Area, Colors, Settings, Start, Style};

/// A small picture of the screen, row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Rgb>,
}

impl Picture {
    fn row(&self, y: usize) -> &[Rgb] {
        &self.pixels[y * self.width..][..self.width]
    }
}

/// How many LEDs there are. What is not on the two sides is along the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leds {
    pub all: u8,
    pub side: u8,
}

impl Leds {
    /// The strip that this program was made with: the kit for monitors of 34 inches.
    pub const USUAL: Self = Self { all: 71, side: 15 };

    /// The LEDs of a strip, with as many on each side as the settings say.
    pub fn new(strip: &Info, side: Option<u8>) -> Self {
        // How SyncLight divides the kits for monitors of 24, 27, 32 and 34 inches.
        let usual = match strip.size {
            24 => 14,
            27 => 17,
            32 => 20,
            34 => 15,
            // For an even spread along a monitor of 16:9.
            _ => (u16::from(strip.leds) * 9 / 34) as u8,
        };
        Self { all: strip.leds, side: side.unwrap_or(usual).min(strip.leds / 2) }
    }

    pub fn top(self) -> u8 {
        self.all - 2 * self.side
    }

    /// Each side of the monitor in a colour of its own: the left one red, the top green and the right one blue.
    pub fn sides(self, starts_at: Start) -> Vec<Section> {
        let mut sides = [(self.side, [255, 0, 0]), (self.top(), [0, 255, 0]), (self.side, [0, 0, 255])];
        if starts_at == Start::Right {
            sides.reverse();
        }
        let mut last = 0;
        let section = |(count, color)| {
            let first = last + 1;
            last += count;
            Section { first, color: Rgb(color), last }
        };
        sides.into_iter().filter(|(count, _)| *count > 0).map(section).collect()
    }
}

/// How the screen is divided into fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    columns: usize,
    rows: usize,
}

impl Grid {
    /// The one for a picture of this shape, unless the strip has too few LEDs for it.
    fn new(width: usize, height: usize, leds: Leds) -> Self {
        let (columns, rows) = match 10 * width / height {
            17 | 23 | 35 => (16, 9),
            15 | 16 => (8, 5),
            13 => (4, 3),
            12 => (10, 8),
            _ => (6, 4),
        };
        let (columns, rows) = match usize::from(leds.all) {
            all if all >= 2 * (columns + rows) => (columns, rows),
            22.. => (6, 5),
            _ => (3, 2),
        };
        Self { columns, rows }
    }

    /// The fields of a picture, row by row.
    fn look(self, picture: &Picture, colors: Colors, area: Area) -> Vec<Field> {
        let rows: Vec<Stretch> = (0..self.rows).map(|row| Stretch::new(row, self.rows, picture.height, area)).collect();
        let columns = (0..self.columns).map(|column| Stretch::new(column, self.columns, picture.width, area));
        let columns: Vec<Stretch> = columns.collect();
        let field = |across: &Stretch, down: &Stretch| {
            let (across, down) = match colors {
                Colors::Vivid => (across.middle..across.middle + 1, down.middle..down.middle + 1),
                Colors::Soft => (across.start..across.end, down.start..down.end),
            };
            Field::of(down.flat_map(|y| &picture.row(y)[across.clone()]))
        };
        rows.iter().flat_map(|down| columns.iter().map(|across| field(across, down))).collect()
    }

    /// Where the picture is. Without anything on the screen there is no telling.
    fn shape(self, fields: &[Field]) -> Option<Shape> {
        let (above, beside): (&'static [Bars], &'static [Bars]) = match (self.columns, self.rows) {
            (16, 9) => (&ABOVE_9, &BESIDE_16),
            (8, 5) => (&ABOVE_5, &BESIDE_8),
            (6, 5) => (&ABOVE_5, &BESIDE_6),
            _ => (&[], &[]),
        };
        let row_is_black = |row| self.row(row).all(|field| fields[field].is_black());
        let column_is_black = |column| self.column(column).all(|field| fields[field].is_black());

        if (0..self.rows).all(row_is_black) {
            None
        } else if let Some(bars) = above.iter().find(|bars| bars.fit(self.rows, row_is_black)) {
            Some(Shape::Flat(bars))
        } else if let Some(bars) = beside.iter().find(|bars| bars.fit(self.columns, column_is_black)) {
            Some(Shape::Narrow(bars))
        } else {
            Some(Shape::Full)
        }
    }

    /// Whether one of the two bars is still there. There may be something in it, but in less than a third of each line:
    /// an upright video covers more than that.
    fn has_bars(self, shape: Shape, fields: &[Field]) -> bool {
        let row_is_free = |row| 3 * self.row(row).filter(|field| !fields[*field].is_black()).count() < self.columns;
        let column_is_free =
            |column| 3 * self.column(column).filter(|field| !fields[*field].is_black()).count() < self.rows;
        match shape {
            Shape::Full => false,
            Shape::Flat(bars) => bars.fit_one_side(self.rows, row_is_free),
            Shape::Narrow(bars) => bars.fit_one_side(self.columns, column_is_free),
        }
    }

    fn row(self, row: usize) -> impl Iterator<Item = usize> {
        (0..self.columns).map(move |column| row * self.columns + column)
    }

    fn column(self, column: usize) -> impl Iterator<Item = usize> {
        (0..self.rows).map(move |row| row * self.columns + column)
    }

    /// The fields that LEDs show, from the one next to them inwards. As far as one is black, they show the next one.
    fn way(self, field: usize, is_top: bool, shape: Shape) -> Vec<usize> {
        let (column, row) = (field % self.columns, field / self.columns);
        let mut way: Vec<usize> = match shape {
            Shape::Full => vec![field],
            Shape::Flat(bars) => bars.way(row).into_iter().map(|row| row * self.columns + column).collect(),
            Shape::Narrow(bars) => bars.way(column).into_iter().map(|column| row * self.columns + column).collect(),
        };
        // The top of the screen is often dark, also without bars.
        if let Some(last) = way.last().copied()
            && is_top
            && last < self.columns
        {
            way.push(last + self.columns);
        }
        way
    }
}

/// A part of the screen.
struct Field {
    color: Rgb,
    /// How much of it is not black, from 0 to 1.
    cover: f64,
    /// What that part adds to the colour.
    lit: [f64; 3],
}

impl Field {
    /// Whether nothing is in it. Films can have some noise in their black bars.
    fn is_black(&self) -> bool {
        self.color.is_below(2)
    }

    /// The average of some pixels.
    fn of<'a>(pixels: impl Iterator<Item = &'a Rgb>) -> Self {
        /// What counts as black, as in SyncLight, and how much brighter a pixel is that hides all that is behind it.
        const ALMOST_BLACK: u8 = 9;
        const SOLID: u8 = 12;
        let (mut count, mut cover) = (0_u32, 0_u32);
        let (mut all, mut lit) = ([0_u32; 3], [0_u32; 3]);
        // This is much faster than a loop with `for`.
        pixels.for_each(|pixel| {
            let weight = u32::from(pixel.brightest().saturating_sub(ALMOST_BLACK).min(SOLID));
            for (channel, value) in pixel.0.into_iter().enumerate() {
                all[channel] += u32::from(value);
                lit[channel] += weight * u32::from(value);
            }
            cover += weight;
            count += 1;
        });
        let part = |sum: u32, whole: u32| f64::from(sum) / f64::from(whole.max(1));
        let solid = count * u32::from(SOLID);
        Self {
            color: rounded(all.map(|sum| part(sum, count))),
            cover: part(cover, solid),
            lit: lit.map(|sum| part(sum, solid)),
        }
    }
}

fn rounded(color: [f64; 3]) -> Rgb {
    Rgb(color.map(|channel| (channel + 0.5) as u8))
}

/// Which part of the screen has a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Full,
    /// The one between black bars at the top and the bottom.
    Flat(&'static Bars),
    /// The one between black bars at the sides.
    Narrow(&'static Bars),
}

impl Shape {
    /// Whether it has the same bars as the other one, but wider.
    fn is_smaller(self, other: Self) -> bool {
        match (self, other) {
            (Self::Flat(bars), Self::Flat(others)) | (Self::Narrow(bars), Self::Narrow(others)) => {
                bars.lines > others.lines
            }
            _ => false,
        }
    }
}

/// Where a field is along one side of the picture.
struct Stretch {
    start: usize,
    middle: usize,
    end: usize,
}

impl Stretch {
    fn new(index: usize, count: usize, size: usize, area: Area) -> Self {
        match area {
            Area::Edge => {
                let step = size / count;
                Self { start: index * step, middle: index * step + step / 2, end: (index + 1) * step }
            }
            Area::Center => {
                let (size, index, count) = (size as f64, index as f64, count as f64);
                let start = (0.2 * size).floor();
                let length = (0.8 * size).ceil() - start;
                let border = |index: f64| (start + index / count * length).round() as usize;
                let middle = (start + (index + 0.5) * (length / count)).round() as usize;
                Self { start: border(index), middle, end: border(index + 1.0) }
            }
        }
    }
}

/// Black bars at two opposite edges of the screen.
#[derive(Debug, PartialEq)]
struct Bars {
    /// How many lines of fields each of them covers.
    lines: usize,
    /// For every line the one that is shown instead.
    instead: &'static [usize],
}

impl Bars {
    fn fit(&self, count: usize, is_black: impl Fn(usize) -> bool) -> bool {
        (0..self.lines).all(|line| is_black(line) && is_black(count - 1 - line))
    }

    fn fit_one_side(&self, count: usize, is_black: impl Fn(usize) -> bool) -> bool {
        (0..self.lines).all(&is_black) || (count - self.lines..count).all(&is_black)
    }

    /// The lines that LEDs next to this one show: first what is in the bar, from the edge inwards.
    fn way(&self, line: usize) -> Vec<usize> {
        let end = self.instead.len() - self.lines;
        let mut way: Vec<usize> = if line < self.lines {
            (line..self.lines).collect()
        } else if line >= end {
            (end..=line).rev().collect()
        } else {
            Vec::new()
        };
        way.push(self.instead[line]);
        way
    }
}

// From the widest bars to the narrowest.
static ABOVE_9: [Bars; 3] = [
    Bars { lines: 3, instead: &[3, 3, 3, 4, 4, 4, 5, 5, 5] },
    Bars { lines: 2, instead: &[2, 2, 3, 3, 4, 5, 5, 6, 6] },
    Bars { lines: 1, instead: &[1, 1, 2, 3, 4, 5, 6, 7, 7] },
];
static BESIDE_16: [Bars; 7] = [
    Bars { lines: 7, instead: &[7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8, 8, 8, 8, 8] },
    Bars { lines: 6, instead: &[6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9] },
    Bars { lines: 5, instead: &[5, 5, 5, 6, 6, 6, 7, 7, 8, 8, 9, 9, 9, 10, 10, 10] },
    Bars { lines: 4, instead: &[4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11] },
    Bars { lines: 3, instead: &[3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 10, 11, 11, 12, 12] },
    Bars { lines: 2, instead: &[2, 2, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 12, 13, 13] },
    Bars { lines: 1, instead: &[1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14] },
];
static ABOVE_5: [Bars; 1] = [Bars { lines: 1, instead: &[1, 1, 2, 3, 3] }];
static BESIDE_8: [Bars; 3] = [
    Bars { lines: 3, instead: &[3, 3, 3, 3, 4, 4, 4, 4] },
    Bars { lines: 2, instead: &[2, 2, 3, 3, 4, 4, 5, 5] },
    Bars { lines: 1, instead: &[1, 1, 2, 3, 4, 5, 6, 6] },
];
static BESIDE_6: [Bars; 1] = [Bars { lines: 2, instead: &[2, 2, 2, 3, 3, 3] }];

/// LEDs next to each other that show the same.
struct Zone {
    leds: u8,
    /// The field next to them.
    field: usize,
    is_top: bool,
    /// The fields that they show, as [`Grid::way`] has them.
    way: Vec<usize>,
    fade: Fade,
}

impl Zone {
    /// What they are to show.
    fn color(&self, fields: &[Field]) -> Rgb {
        let mut color = [0.0; 3];
        let mut add = |part: f64, light: [f64; 3]| {
            color.iter_mut().zip(light).for_each(|(sum, channel)| *sum += part * channel);
        };
        // How much of the next field is to be seen.
        let mut open = 1.0;
        let (last, before) = self.way.split_last().expect("a way starts with a field");
        for field in before.iter().map(|field| &fields[*field]) {
            add(open, field.lit);
            open *= 1.0 - field.cover;
        }
        add(open, fields[*last].color.0.map(f64::from));
        rounded(color)
    }
}

/// A colour on its way to another one. It starts and arrives gently.
#[derive(Default)]
struct Fade {
    to: [f64; 3],
    /// Goes straight for the new colour, and `now` follows it in the same way.
    ahead: [f64; 3],
    now: [f64; 3],
    shown: Rgb,
}

impl Fade {
    fn is_over(&self) -> bool {
        const CLOSE: f64 = 0.4;
        let is_close = |color: &[f64; 3]| color.iter().zip(self.to).all(|(channel, to)| (channel - to).abs() < CLOSE);
        is_close(&self.ahead) && is_close(&self.now)
    }

    fn end(&mut self) {
        (self.ahead, self.now) = (self.to, self.to);
        self.show();
    }

    /// After 1.7 of these the colour is halfway, and after 3.9 it has a tenth to go.
    fn go_on(&mut self, time: f64) {
        let rest = (-time).exp();
        for ((to, ahead), now) in self.to.iter().zip(&mut self.ahead).zip(&mut self.now) {
            *now = to + (*now - to + (*ahead - to) * time) * rest;
            *ahead = to + (*ahead - to) * rest;
        }
        if self.is_over() {
            (self.ahead, self.now) = (self.to, self.to);
        }
        self.show();
    }

    fn show(&mut self) {
        /// More than half, so that noise does not make an LED flicker between two numbers.
        const ENOUGH: f64 = 0.75;
        for (shown, now) in self.shown.0.iter_mut().zip(self.now) {
            if (now - f64::from(*shown)).abs() > ENOUGH {
                *shown = now.round() as u8;
            }
        }
    }
}

/// The zones in the order of the strip's LEDs.
fn zones(grid: Grid, leds: Leds, starts_at: Start) -> Vec<Zone> {
    let Grid { columns, rows } = grid;
    let left = (0..rows).rev().map(|row| (row * columns, false)).zip(share(leds.side, rows, true));
    let top = (0..columns).map(|column| (column, true)).zip(share(leds.top(), columns, true));
    let right = (0..rows).map(|row| ((row + 1) * columns - 1, false)).zip(share(leds.side, rows, false));
    let zones = left.chain(top).chain(right).map(|((field, is_top), leds)| {
        let way = grid.way(field, is_top, Shape::Full);
        Zone { leds, field, is_top, way, fade: Fade::default() }
    });
    let mut zones: Vec<Zone> = zones.filter(|zone| zone.leds > 0).collect();
    if starts_at == Start::Right {
        zones.reverse();
    }
    zones
}

/// Divides LEDs among fields. Those that are left over go to fields from both ends in turn.
fn share(leds: u8, fields: usize, from_last: bool) -> Vec<u8> {
    let leds = usize::from(leds);
    let mut shares = vec![leds / fields; fields];
    for extra in 0..leds % fields {
        let is_from_last = (extra % 2 == 0) == from_last;
        shares[if is_from_last { fields - 1 - extra } else { extra + 1 }] += 1;
    }
    shares.into_iter().map(|share| share as u8).collect()
}

/// How often the colours go on while they fade.
pub const STEP: Duration = Duration::from_millis(20);

/// The strip, while it follows the screen.
pub struct Ambient {
    settings: Settings,
    size: [usize; 2],
    grid: Grid,
    zones: Vec<Zone>,
    /// The latest picture. There are no fields before the first one.
    fields: Vec<Field>,
    shape: Shape,
    /// The shape that the picture seems to have by now, and since when.
    other_shape: Option<(Shape, Instant)>,
    /// How far the colours have got.
    time: Instant,
}

impl Ambient {
    /// For a screen of this shape.
    pub fn new(settings: &Settings, leds: Leds, size: [usize; 2]) -> Self {
        let grid = Grid::new(size[0], size[1], leds);
        let zones = zones(grid, leds, settings.strip.starts_at);
        let settings = settings.clone();
        let time = Instant::now();
        Self { settings, size, grid, zones, fields: Vec::new(), shape: Shape::Full, other_shape: None, time }
    }

    /// The size of the pictures that it is for.
    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    /// Takes in what is on the screen now. Without a picture that is still the same as the last time.
    pub fn see(&mut self, picture: Option<&Picture>, now: Instant) {
        let is_first = self.fields.is_empty();
        if let Some(picture) = picture {
            // The last picture may have been there for long. This one came a moment ago.
            self.go_on(now - STEP);
            self.fields = self.grid.look(picture, self.settings.sync.colors, self.settings.sync.area);
        }
        if self.fields.is_empty() {
            return;
        }

        let is_smooth = self.settings.sync.style == Style::Movie;
        let has_new_shape = is_smooth && self.find_shape(now, is_first);
        if picture.is_some() || has_new_shape {
            for zone in &mut self.zones {
                zone.fade.to = finished(zone.color(&self.fields), &self.settings).0.map(f64::from);
            }
        }
        if is_first || !is_smooth {
            self.zones.iter_mut().for_each(|zone| zone.fade.end());
        }
        self.go_on(now);
    }

    /// Lets the colours fade up to this time.
    fn go_on(&mut self, now: Instant) {
        let time =
            now.saturating_duration_since(self.time).as_secs_f64() / self.settings.sync.speed.fade().as_secs_f64();
        self.time = self.time.max(now);
        self.zones.iter_mut().for_each(|zone| zone.fade.go_on(time));
    }

    /// Finds black bars around the picture, and returns whether that changed something. Something that crosses a bar
    /// does not end it. The LEDs next to it show it anyway, and the others stay as they are.
    fn find_shape(&mut self, now: Instant, at_once: bool) -> bool {
        /// How long a picture has to look like that.
        const SURE: Duration = Duration::from_secs(1);
        let seen = self.grid.shape(&self.fields).filter(|seen| {
            *seen != self.shape && (seen.is_smaller(self.shape) || !self.grid.has_bars(self.shape, &self.fields))
        });
        let Some(shape) = seen else {
            self.other_shape = None;
            return false;
        };
        let since = self.other_shape.filter(|(other, _)| *other == shape).map_or(now, |(_, since)| since);
        if !at_once && now - since < SURE {
            self.other_shape = Some((shape, since));
            return false;
        }
        (self.shape, self.other_shape) = (shape, None);
        for zone in &mut self.zones {
            zone.way = self.grid.way(zone.field, zone.is_top, shape);
        }
        true
    }

    /// Whether the colours stay as they are until the screen changes.
    pub fn is_settled(&self) -> bool {
        self.other_shape.is_none() && self.zones.iter().all(|zone| zone.fade.is_over())
    }

    /// The colours of all LEDs, or none if there was no picture yet.
    pub fn sections(&self) -> Vec<Section> {
        if self.fields.is_empty() {
            return Vec::new();
        }
        let mut last = 0;
        let section = |zone: &Zone| {
            let first = last + 1;
            last += zone.leds;
            Section { first, color: zone.fade.shown, last }
        };
        self.zones.iter().map(section).collect()
    }
}

/// A colour of the screen as the LEDs get it.
fn finished(color: Rgb, settings: &Settings) -> Rgb {
    let mut color = color.cleaned();
    if settings.sync.saturate {
        color = color.saturated();
    }
    if settings.strip.limit_power {
        color = color.within_power_limit();
    }
    color
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::*;
    use crate::settings::Speed;

    const SIZE: [i32; 2] = [240, 135];
    const BLUE: [u8; 3] = [60, 120, 220];
    const WHITE: [u8; 3] = [255; 3];

    /// A black screen with some things on it: where they start and end from the left and from the top, and their colour.
    /// They may reach over the edge.
    fn screen(things: &[(Range<i32>, Range<i32>, [u8; 3])]) -> Picture {
        let color = |x, y| {
            let thing = things.iter().rfind(|(across, down, _)| across.contains(&x) && down.contains(&y));
            Rgb(thing.map_or([0; 3], |(_, _, color)| *color))
        };
        let [width, height] = SIZE;
        let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| color(x, y)).collect();
        Picture { width: width as usize, height: height as usize, pixels }
    }

    /// The strip while it is shown pictures.
    struct Show {
        ambient: Ambient,
        now: Instant,
    }

    impl Show {
        fn new(first: &Picture, change: impl FnOnce(&mut Settings)) -> Self {
            let mut settings = Settings::default();
            settings.sync.colors = Colors::Soft;
            change(&mut settings);
            let ambient = Ambient::new(&settings, Leds::USUAL, SIZE.map(|size| size as usize));
            let mut show = Self { ambient, now: Instant::now() + Duration::from_secs(1) };
            show.ambient.see(Some(first), show.now);
            show
        }

        /// The colours of the LEDs in the order of the strip.
        fn leds(&self) -> Vec<Rgb> {
            let sections = self.ambient.sections();
            sections.iter().flat_map(|section| (section.first..=section.last).map(|_| section.color)).collect()
        }

        /// Shows the next picture, or the same one for longer. No LED may jump.
        fn go_on(&mut self, picture: Option<&Picture>) -> Vec<Rgb> {
            let before = self.leds();
            self.now += STEP;
            self.ambient.see(picture, self.now);
            let after = self.leds();
            for (led, (before, after)) in before.iter().zip(&after).enumerate() {
                assert!(difference(*before, *after) <= 12, "LED {} jumps from {before:?} to {after:?}", led + 1);
            }
            after
        }

        fn wait(&mut self, time: Duration) -> Vec<Rgb> {
            for _ in 1..time.div_duration_f64(STEP) as u32 {
                self.go_on(None);
            }
            self.go_on(None)
        }
    }

    fn difference(a: Rgb, b: Rgb) -> u8 {
        a.0.into_iter().zip(b.0).map(|(a, b)| a.abs_diff(b)).max().unwrap()
    }

    #[test]
    fn a_thing_at_the_top_leaves_the_other_leds_alone() {
        // Without the thing, the LEDs along the top show the second row of fields, because the first one is black.
        let window = (50..190, 17..120, BLUE);
        let mut show = Show::new(&screen(std::slice::from_ref(&window)), |_| {});
        let first = show.leds();
        assert_eq!(first[35], Rgb(BLUE).within_power_limit());

        // It comes in from the left. The LEDs above the window are far away from it.
        for x in -9..20 {
            let leds = show.go_on(Some(&screen(&[window.clone(), (x..x + 9, 2..11, WHITE)])));
            assert_eq!(leds[25..], first[25..], "the thing is at {x}");
        }
        assert_ne!(show.leds()[..25], first[..25]);
        // It goes along the top and out to the right. The sides stay dark.
        for x in 20..245 {
            let leds = show.go_on(Some(&screen(&[window.clone(), (x..x + 9, 2..11, WHITE)])));
            assert_eq!([&leds[..13], &leds[57..]], [&first[..13], &first[57..]], "the thing is at {x}");
        }
        assert_eq!(show.wait(Duration::from_secs(3)), first);
    }

    #[test]
    fn a_window_can_leave_the_screen() {
        for (across, down) in [(0, -1), (-2, 0), (2, 0)] {
            let window = |step| (60 + across * step..180 + across * step, 40 + down * step..110 + down * step, BLUE);
            let mut show = Show::new(&screen(&[window(0)]), |settings| settings.sync.saturate = true);
            (0..130).for_each(|step| _ = show.go_on(Some(&screen(&[window(step)]))));
            assert_eq!(show.wait(Duration::from_secs(3)), [Rgb::BLACK; 71]);
        }
    }

    #[test]
    fn a_thing_in_a_black_bar_leaves_the_other_leds_alone() {
        let film = (0..240, 30..105, BLUE);
        let mut show = Show::new(&screen(std::slice::from_ref(&film)), |_| {});
        let first = show.leds();
        assert_eq!(first, [Rgb(BLUE).within_power_limit(); 71]);

        // Subtitles, for longer than it takes to find other bars.
        let subtitles = (70..170, 112..124, WHITE);
        show.go_on(Some(&screen(&[film.clone(), subtitles])));
        assert_eq!(show.wait(Duration::from_secs(3)), first);

        // Something at the left end of the upper bar.
        show.go_on(Some(&screen(&[film.clone(), (0..15, 0..15, WHITE)])));
        let leds = show.wait(Duration::from_secs(3));
        assert_eq!(leds[17..], first[17..]);
        assert_eq!(leds[15], Rgb(WHITE).within_power_limit());
        show.go_on(Some(&screen(&[film])));
        assert_eq!(show.wait(Duration::from_secs(3)), first);
    }

    #[test]
    fn black_bars_come_and_go() {
        let (all, film) = (screen(&[(0..240, 0..135, BLUE)]), screen(&[(0..240, 30..105, BLUE)]));
        let full = Shape::Full;
        let mut show = Show::new(&all, |_| {});
        for (picture, before, after) in
            [(&film, full, Shape::Flat(&ABOVE_9[1])), (&all, Shape::Flat(&ABOVE_9[1]), full)]
        {
            show.go_on(Some(picture));
            show.wait(Duration::from_millis(900));
            assert_eq!(show.ambient.shape, before);
            assert!(!show.ambient.is_settled());
            show.wait(Duration::from_millis(200));
            assert_eq!(show.ambient.shape, after);
        }

        // A dark scene makes the bars look wider for some time, and an upright video has other ones.
        let mut show = Show::new(&film, |_| {});
        for (picture, shape) in [
            (screen(&[(0..240, 45..90, BLUE)]), Shape::Flat(&ABOVE_9[0])),
            (film.clone(), Shape::Flat(&ABOVE_9[1])),
            (screen(&[(80..160, 0..135, BLUE)]), Shape::Narrow(&BESIDE_16[2])),
            (film.clone(), Shape::Flat(&ABOVE_9[1])),
        ] {
            show.go_on(Some(&picture));
            show.wait(Duration::from_millis(1100));
            assert_eq!(show.ambient.shape, shape);
        }

        // A black screen says nothing about bars, and the first picture is not waited for.
        let mut show = Show::new(&film, |_| {});
        show.go_on(Some(&screen(&[])));
        show.wait(Duration::from_secs(3));
        assert_eq!(show.ambient.shape, Shape::Flat(&ABOVE_9[1]));
        assert!(show.ambient.is_settled());
    }

    #[test]
    fn colors_fade_in_the_smooth_style() {
        let red = screen(&[(0..240, 0..135, [250, 10, 10])]);
        let light = |show: &Show| show.leds()[40].0[0];
        for speed in [Speed::ExtremelyFast, Speed::Slow] {
            let mut show = Show::new(&screen(&[]), |settings| settings.sync.speed = speed);
            show.go_on(Some(&red));
            let mut last = light(&show);
            // It gets halfway in the time of five of SyncLight's pictures.
            let half = 5 * (speed.interval() + Duration::from_millis(34)) - STEP;
            show.wait(half - 2 * STEP);
            assert!((last..128).contains(&light(&show)), "{speed:?}: {}", light(&show));
            show.wait(4 * STEP);
            assert!((129..180).contains(&light(&show)), "{speed:?}: {}", light(&show));
            while !show.ambient.is_settled() {
                show.go_on(None);
                assert!(light(&show) >= last);
                last = light(&show);
            }
            assert_eq!(show.leds(), [Rgb([255, 0, 0]); 71]);
        }

        // The other style shows everything at once.
        let mut show = Show::new(&screen(&[]), |settings| settings.sync.style = Style::Game);
        show.ambient.see(Some(&red), show.now + STEP);
        assert_eq!(show.leds(), [Rgb([255, 0, 0]); 71]);
        assert!(show.ambient.is_settled());
    }

    #[test]
    fn a_fade_takes_the_same_time_in_any_steps() {
        let fade = |steps: u32| {
            let mut fade = Fade { to: [200.0, 100.0, 0.0], ..Fade::default() };
            (0..steps).for_each(|_| fade.go_on(2.0 / f64::from(steps)));
            fade.now
        };
        let once = fade(1);
        assert!(once.iter().zip(fade(60)).all(|(a, b)| (a - b).abs() < 1e-9), "{once:?}");
    }

    #[test]
    fn noise_does_not_make_leds_flicker() {
        let mut fade = Fade { to: [10.0; 3], ..Fade::default() };
        fade.end();
        for step in 0..500 {
            fade.to = [if step % 3 == 0 { 11.0 } else { 10.0 }; 3];
            fade.go_on(0.1);
            assert_eq!(fade.shown, Rgb([10; 3]));
        }
    }

    #[test]
    fn leds_are_shared_as_in_synclight() {
        assert_eq!(share(15, 9, true), [1, 1, 2, 1, 3, 1, 3, 1, 2]);
        assert_eq!(share(15, 9, false), [1, 2, 1, 3, 1, 3, 1, 2, 1]);
        assert_eq!(share(41, 16, true), [2, 2, 3, 2, 3, 2, 3, 3, 3, 3, 2, 3, 2, 3, 2, 3]);
        assert_eq!(share(5, 9, true).into_iter().sum::<u8>(), 5);
    }

    #[test]
    fn every_led_is_in_one_zone() {
        for all in 1..=254 {
            for side in [None, Some(0), Some(1), Some(8), Some(60), Some(200)] {
                let leds = Leds::new(&Info { model: String::new(), size: 0, leds: all, version: [0; 3] }, side);
                let grid = Grid::new(3840, 2160, leds);
                let count: u32 = zones(grid, leds, Start::Left).iter().map(|zone| u32::from(zone.leds)).sum();
                assert_eq!(count, u32::from(all), "{all} LEDs, {side:?} on each side");
            }
        }
    }

    #[test]
    fn the_kits_are_divided_as_in_synclight() {
        for (size, leds, side, top) in [(24, 54, 14, 26), (27, 65, 17, 31), (32, 77, 20, 37), (34, 71, 15, 41)] {
            let leds = Leds::new(&Info { model: String::new(), size, leds, version: [0; 3] }, None);
            assert_eq!((leds.side, leds.top()), (side, top));
        }
    }
}
