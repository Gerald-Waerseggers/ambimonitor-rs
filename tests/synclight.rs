//! Compares the colours of the LEDs with those of SyncLight while the screen stands still. `synclight.txt` has what its
//! own code sent for the same pictures: for each case a line with the settings, and then a line for each picture.
//!
//! There are no colours close to those that SyncLight makes black or pure. Here they are different on purpose, so that
//! LEDs do not jump.

use std::time::Instant;

use ambimonitor_rs::ambient::{Ambient, Leds, Picture};
use ambimonitor_rs::color::Rgb;
use ambimonitor_rs::protocol::Info;
use ambimonitor_rs::settings::{Area, Colors, Settings, Start, Style};

/// Random numbers that are the same every time.
struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12345);
        self.0 >> 16
    }
}

/// How the pictures of a case look.
struct Kind {
    size: [usize; 2],
    /// Fields of one colour with some noise.
    fields: [usize; 2],
    /// How many lines of fields are black at the top and the bottom, and at the sides.
    bars: [usize; 2],
    colors: String,
}

impl Kind {
    fn picture(&self, random: &mut Random) -> Picture {
        let ([width, height], [columns, rows]) = (self.size, self.fields);
        let color = |random: &mut Random| {
            let numbers = [random.next(), random.next(), random.next()];
            let strong = 1 + numbers[0] % 7;
            std::array::from_fn(|channel| match self.colors.as_str() {
                "strong" if strong >> channel & 1 == 1 => 220 + numbers[channel] % 36,
                "strong" => numbers[channel] % 16,
                _ => 70 + numbers[channel] % 110,
            })
        };
        let fields: Vec<[u32; 3]> = (0..columns * rows).map(|_| color(random)).collect();
        let mut pixels = Vec::new();
        for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
            let (column, row) = (x * columns / width, y * rows / height);
            let [above, beside] = self.bars;
            let is_bar = row < above || row >= rows - above || column < beside || column >= columns - beside;
            let noise = random.next() % 16;
            let color = fields[row * columns + column].map(|channel| (channel + noise).min(255) as u8);
            pixels.push(if is_bar { Rgb::BLACK } else { Rgb(color) });
        }
        Picture { width, height, pixels }
    }
}

#[test]
fn leds_get_the_same_colors_as_from_synclight() {
    let mut lines = include_str!("synclight.txt").lines().peekable();
    let mut messages = 0;
    while let Some(line) = lines.next() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let ["case", numbers @ .., colors, size, leds, flags] = words.as_slice() else { panic!("{line}") };
        let numbers: Vec<usize> = numbers.iter().map(|number| number.parse().unwrap()).collect();
        let [seed, width, height, columns, rows, above, beside] = numbers[..] else { panic!("{line}") };
        let kind =
            Kind { size: [width, height], fields: [columns, rows], bars: [above, beside], colors: (*colors).into() };

        let is = |flag: &str| flags.split(',').any(|word| word == flag);
        let mut settings = Settings::default();
        settings.sync.style = if is("movie") { Style::Movie } else { Style::Game };
        settings.sync.colors = if is("soft") { Colors::Soft } else { Colors::Vivid };
        settings.sync.area = if is("center") { Area::Center } else { Area::Edge };
        settings.sync.saturate = is("saturate");
        settings.strip.starts_at = if is("right") { Start::Right } else { Start::Left };
        settings.strip.limit_power = !is("unlimited");
        let strip = Info {
            model: "000501".into(),
            size: size.parse().unwrap(),
            leds: leds.parse().unwrap(),
            version: [1, 8, 2],
        };

        let mut random = Random(seed as u32);
        while let Some(expected) = lines.next_if(|line| !line.starts_with("case")) {
            // The first picture is shown at once.
            let mut ambient = Ambient::new(&settings, Leds::new(&strip, None), kind.size);
            ambient.see(Some(&kind.picture(&mut random)), Instant::now());
            let sections = ambient.sections();
            let bytes = sections.iter().flat_map(|section| {
                let Rgb([r, g, b]) = section.color;
                [section.first, r, g, b, section.last]
            });
            let sent: String = bytes.map(|byte| format!("{byte:02x}")).collect();
            assert_eq!(sent, expected, "{line}");
            messages += 1;
        }
    }
    assert_eq!(messages, 73);
}
