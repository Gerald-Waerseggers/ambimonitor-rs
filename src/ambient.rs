//! What the LEDs show while they follow the screen, worked out as SyncLight does it.
//!
//! The screen is divided into fields. The LEDs of the strip share the fields along its left side, its top and its
//! right side.

use std::collections::VecDeque;
use std::time::Instant;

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
    fn at(&self, x: usize, y: usize) -> Rgb {
        self.pixels[y * self.width + x]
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

    /// The colours of the fields, row by row.
    fn look(self, picture: &Picture, colors: Colors, area: Area) -> Vec<Rgb> {
        let rows: Vec<Stretch> = (0..self.rows).map(|row| Stretch::new(row, self.rows, picture.height, area)).collect();
        let columns = (0..self.columns).map(|column| Stretch::new(column, self.columns, picture.width, area));
        let columns: Vec<Stretch> = columns.collect();
        let field = |across: &Stretch, down: &Stretch| match colors {
            Colors::Vivid => picture.at(across.middle, down.middle),
            Colors::Soft => {
                let pixels = (down.start..down.end)
                    .flat_map(|y| (across.start..across.end).map(move |x| (x, y)))
                    .map(|(x, y)| (picture.at(x, y), 1));
                average(pixels)
            }
        };
        rows.iter().flat_map(|down| columns.iter().map(|across| field(across, down))).collect()
    }

    /// Fills black bars around the picture with the colours next to them.
    fn without_bars(self, fields: Vec<Rgb>) -> Vec<Rgb> {
        let (above, beside): (&[Bars], &[Bars]) = match (self.columns, self.rows) {
            (16, 9) => (&ABOVE_9, &BESIDE_16),
            (8, 5) => (&ABOVE_5, &BESIDE_8),
            (6, 5) => (&ABOVE_5, &BESIDE_6),
            _ => (&[], &[]),
        };
        let at = |column: usize, row: usize| fields[row * self.columns + column];
        let row_is_black = |row: usize| (0..self.columns).all(|column| at(column, row) == Rgb::BLACK);
        let column_is_black = |column: usize| (0..self.rows).all(|row| at(column, row) == Rgb::BLACK);
        let places = || (0..self.rows).flat_map(|row| (0..self.columns).map(move |column| (column, row)));

        if let Some(bars) = above.iter().find(|bars| bars.fit(self.rows, row_is_black)) {
            places().map(|(column, row)| at(column, bars.instead[row])).collect()
        } else if let Some(bars) = beside.iter().find(|bars| bars.fit(self.columns, column_is_black)) {
            places().map(|(column, row)| at(bars.instead[column], row)).collect()
        } else {
            fields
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

/// The rounded average of some colours, each with its weight.
fn average(colors: impl Iterator<Item = (Rgb, u64)>) -> Rgb {
    let mut sums = [0; 3];
    let mut total = 0;
    for (Rgb(color), weight) in colors {
        for (sum, channel) in sums.iter_mut().zip(color) {
            *sum += weight * u64::from(channel);
        }
        total += weight;
    }
    Rgb(sums.map(|sum| ((2 * sum + total) / (2 * total).max(1)) as u8))
}

/// Black bars at two opposite edges of the picture.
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
}

// From the widest bars to the narrowest.
const ABOVE_9: [Bars; 3] = [
    Bars { lines: 3, instead: &[3, 3, 3, 4, 4, 4, 5, 5, 5] },
    Bars { lines: 2, instead: &[2, 2, 3, 3, 4, 5, 5, 6, 6] },
    Bars { lines: 1, instead: &[1, 1, 2, 3, 4, 5, 6, 7, 7] },
];
const BESIDE_16: [Bars; 7] = [
    Bars { lines: 7, instead: &[7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8, 8, 8, 8, 8] },
    Bars { lines: 6, instead: &[6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9] },
    Bars { lines: 5, instead: &[5, 5, 5, 6, 6, 6, 7, 7, 8, 8, 9, 9, 9, 10, 10, 10] },
    Bars { lines: 4, instead: &[4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11] },
    Bars { lines: 3, instead: &[3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 10, 11, 11, 12, 12] },
    Bars { lines: 2, instead: &[2, 2, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 12, 13, 13] },
    Bars { lines: 1, instead: &[1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14] },
];
const ABOVE_5: [Bars; 1] = [Bars { lines: 1, instead: &[1, 1, 2, 3, 3] }];
const BESIDE_8: [Bars; 3] = [
    Bars { lines: 3, instead: &[3, 3, 3, 3, 4, 4, 4, 4] },
    Bars { lines: 2, instead: &[2, 2, 3, 3, 4, 4, 5, 5] },
    Bars { lines: 1, instead: &[1, 1, 2, 3, 4, 5, 6, 6] },
];
const BESIDE_6: [Bars; 1] = [Bars { lines: 2, instead: &[2, 2, 2, 3, 3, 3] }];

/// LEDs next to each other that show the same field.
struct Zone {
    field: usize,
    is_top: bool,
    leds: u8,
}

/// The zones in the order of the strip's LEDs.
fn zones(grid: Grid, leds: Leds, starts_at: Start) -> Vec<Zone> {
    let Grid { columns, rows } = grid;
    let left = (0..rows).rev().map(|row| (row * columns, false)).zip(share(leds.side, rows, true));
    let top = (0..columns).map(|column| (column, true)).zip(share(leds.top(), columns, true));
    let right = (0..rows).map(|row| ((row + 1) * columns - 1, false)).zip(share(leds.side, rows, false));
    let zones = left.chain(top).chain(right).map(|((field, is_top), leds)| Zone { field, is_top, leds });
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

/// The strip, while it follows the screen.
pub struct Ambient {
    settings: Settings,
    size: [usize; 2],
    grid: Grid,
    zones: Vec<Zone>,
    /// The latest pictures, from the oldest to the one that is on the screen now.
    seen: VecDeque<Seen>,
}

/// The fields of a picture that was on the screen for some time.
struct Seen {
    from: Instant,
    to: Instant,
    fields: Vec<Rgb>,
}

impl Ambient {
    /// For a screen of this shape.
    pub fn new(settings: &Settings, leds: Leds, size: [usize; 2]) -> Self {
        let grid = Grid::new(size[0], size[1], leds);
        let zones = zones(grid, leds, settings.strip.starts_at);
        Self { settings: settings.clone(), size, grid, zones, seen: VecDeque::new() }
    }

    /// The size of the pictures that it is for.
    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    /// Takes in what is on the screen now. Without a picture that is still the same as the last time.
    pub fn see(&mut self, picture: Option<&Picture>, now: Instant) {
        let sync = &self.settings.sync;
        let fields = picture.map(|picture| self.grid.look(picture, sync.colors, sync.area));
        match (fields, self.seen.back_mut()) {
            (Some(fields), last) if last.as_ref().is_none_or(|last| last.fields != fields) => {
                // The last picture may have been there for long. This one came since the last look at most.
                let last_look = now - sync.speed.interval();
                let from = last.map_or(last_look, |last| {
                    last.to = last.to.max(last_look);
                    last.to
                });
                self.seen.push_back(Seen { from, to: now, fields });
            }
            (_, Some(last)) => last.to = now,
            (_, None) => {}
        }
        // The smooth style shows the average of some time, and the other one only the last picture.
        let start = match sync.style {
            Style::Movie => now - sync.speed.memory(),
            Style::Game => now,
        };
        while self.seen.len() > 1 && self.seen[0].to <= start {
            self.seen.pop_front();
        }
        if let Some(first) = self.seen.front_mut() {
            first.from = first.from.max(start);
        }
    }

    /// Whether the colours stay as they are until the screen changes.
    pub fn is_settled(&self) -> bool {
        self.seen.len() <= 1
    }

    /// The colours of all LEDs, or none if there was no picture yet.
    pub fn sections(&self) -> Vec<Section> {
        const ALMOST_BLACK: u8 = 9;
        if self.seen.is_empty() {
            return Vec::new();
        }
        let weight = |seen: &Seen| (seen.to - seen.from).as_micros().max(1) as u64;
        let field = |field: usize| average(self.seen.iter().map(|seen| (seen.fields[field], weight(seen))));
        let mut fields: Vec<Rgb> = (0..self.grid.columns * self.grid.rows).map(field).collect();
        if self.settings.sync.style == Style::Movie {
            fields = self.grid.without_bars(fields);
        }

        // A dark line along the top does not count either.
        let top_is_dark = fields[..self.grid.columns].iter().all(|color| color.is_below(ALMOST_BLACK));
        let mut last = 0;
        let section = |zone: &Zone| {
            let below = if zone.is_top && top_is_dark { self.grid.columns } else { 0 };
            let first = last + 1;
            last += zone.leds;
            Section { first, color: self.finished(fields[zone.field + below]), last }
        };
        self.zones.iter().map(section).collect()
    }

    /// A colour of the screen as the LEDs get it.
    fn finished(&self, color: Rgb) -> Rgb {
        let mut color = color.cleaned();
        if self.settings.sync.saturate {
            color = color.saturated();
        }
        if self.settings.strip.limit_power {
            color = color.within_power_limit();
        }
        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
