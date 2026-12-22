//! The messages between the PC and the strip, which `docs/SYNCLIGHT.md` describes.

use crate::color::Rgb;

/// What goes to and comes from the strip at a time: the number of the report, which is 0, and 64 bytes of a message.
pub type Report = [u8; 65];

/// LEDs next to each other that have the same colour. The first LED of the strip is number 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub first: u8,
    pub color: Rgb,
    /// This one still belongs to it.
    pub last: u8,
}

/// Everything that this program ever tells the strip.
///
/// The strip also takes 0x81 and 0x95, which overwrite its model and its number of LEDs for good. No setting needs
/// them, so they are left out on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    /// Asks for [`Info`].
    Info,
    /// Colours that stay.
    Colors(&'a [Section]),
    /// Colours that follow the screen, many times a second.
    Sync(&'a [Section]),
    /// From 5 to 255. The colours that stay only take it over when they are sent again.
    Brightness(u8),
    /// One of the strip's seven moving effects, counted from 0.
    Dynamic(u8),
    /// How fast these move, from 0 to 100.
    DynamicSpeed(u8),
    /// One of the strip's seven effects that move to the sound at its own microphone, counted from 0.
    Rhythm(u8),
    /// How well the microphone hears, from 0 to 100.
    Sensitivity(u8),
    /// The same seven effects, but this is how loud it is, from 0 to 100.
    Loudness {
        effect: u8,
        level: u8,
    },
    /// Keeps the strip, which is also a keyboard to Windows, from typing the address of its maker's website.
    NoTyping,
    Off,
}

impl Command<'_> {
    /// The message, with a number that the strip repeats in its answer.
    pub fn message(self, id: u8) -> Vec<u8> {
        let colors = |sections: &[Section]| {
            let bytes =
                sections.iter().flat_map(|&Section { first, color: Rgb([r, g, b]), last }| [first, r, g, b, last]);
            bytes.collect::<Vec<u8>>()
        };
        let (action, content) = match self {
            Self::Sync(sections) => (0x80, colors(sections)),
            Self::Info => (0x82, vec![]),
            Self::Dynamic(effect) => (0x85, vec![2, effect]),
            Self::Rhythm(effect) => (0x85, vec![3, effect]),
            Self::Colors(sections) => (0x86, colors(sections)),
            Self::Brightness(brightness) => (0x87, vec![brightness]),
            // The strip counts the other way round: how long a step takes.
            Self::DynamicSpeed(speed) => (0x8a, vec![100 - speed.min(100)]),
            Self::Sensitivity(sensitivity) => (0x8b, vec![sensitivity]),
            Self::NoTyping => (0x93, vec![0]),
            Self::Off => (0x97, vec![]),
            Self::Loudness { effect, level } => (0x98, vec![effect, level]),
        };

        // The length counts everything, and is longer in the messages that are.
        let mut message = if let Self::Sync(_) = self {
            let [high, low] = (content.len() as u16 + 7).to_be_bytes();
            vec![b'S', b'C', high, low, id, action]
        } else {
            vec![b'R', b'B', content.len() as u8 + 6, id, action]
        };
        message.extend(content);
        message.push(message.iter().fold(0, |sum: u8, byte| sum.wrapping_add(*byte)));
        message
    }
}

/// Cuts a message into reports.
pub fn reports(message: &[u8]) -> impl Iterator<Item = Report> {
    message.chunks(64).map(|part| {
        let mut report = [0; 65];
        report[1..][..part.len()].copy_from_slice(part);
        report
    })
}

/// What the strip says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// Such as "000501".
    pub model: String,
    /// The diagonal of the monitor that the strip is sold for, in inches.
    pub size: u8,
    pub leds: u8,
    pub version: [u8; 3],
}

/// A message from the strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// The answer to the command with this number.
    Answer { id: u8, info: Option<Info> },
    /// Somebody pressed the button on the strip's cable: whether the lights should follow the screen.
    Button { sync: bool },
}

impl Message {
    pub fn read(report: &Report) -> Option<Self> {
        let [_, start @ .., _] = report.first_chunk::<4>()?;
        let bytes = &report[1..];
        match (start, bytes[4]) {
            (b"RB" | b"SC", 0xf1) => Some(Self::Button { sync: bytes[6] != 0 }),
            (b"RB", action) => {
                let info = (action == 0x82).then(|| Info {
                    model: bytes[5..8].iter().map(|byte| format!("{byte:02x}")).collect(),
                    size: bytes[8],
                    leds: bytes[11],
                    version: [bytes[21], bytes[22], bytes[23]],
                });
                Some(Self::Answer { id: bytes[3], info })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes from their hexadecimal digits.
    fn bytes(text: &str) -> Vec<u8> {
        text.split_whitespace().map(|byte| u8::from_str_radix(byte, 16).unwrap()).collect()
    }

    fn report(text: &str) -> Report {
        reports(&bytes(text)).next().unwrap()
    }

    #[test]
    fn messages_are_as_the_strip_expects_them() {
        // The strip acknowledged these.
        assert_eq!(Command::Info.message(100), bytes("52 42 06 64 82 80"));
        assert_eq!(Command::Brightness(255).message(1), bytes("52 42 07 01 87 ff 22"));
        assert_eq!(Command::DynamicSpeed(50).message(2), bytes("52 42 07 02 8a 32 59"));
        assert_eq!(Command::NoTyping.message(4), bytes("52 42 07 04 93 00 32"));
        assert_eq!(Command::Loudness { effect: 6, level: 100 }.message(9), bytes("52 42 08 09 98 06 64 a7"));

        let sections = [
            Section { first: 1, color: Rgb([205, 49, 0]), last: 71 },
            Section { first: 72, color: Rgb::BLACK, last: 254 },
        ];
        let colors = bytes("52 42 10 05 86 01 cd 31 00 47 48 00 00 00 fe bb");
        assert_eq!(Command::Colors(&sections).message(5), colors);
        let sync = bytes("53 43 00 11 06 80 01 cd 31 00 47 48 00 00 00 fe b9");
        assert_eq!(Command::Sync(&sections).message(6), sync);
    }

    #[test]
    fn long_messages_are_cut() {
        let sections: Vec<Section> =
            (1..=34).map(|led| Section { first: led, color: Rgb([led; 3]), last: led }).collect();
        let message = Command::Sync(&sections).message(254);
        assert_eq!(message.len(), 177);
        assert_eq!(message[2..4], [0, 177]);
        let reports: Vec<Report> = reports(&message).collect();
        assert_eq!(reports.len(), 3);
        assert!(reports.iter().all(|report| report[0] == 0));
        let joined: Vec<u8> = reports.iter().flat_map(|report| report[1..].iter().copied()).collect();
        assert_eq!(joined[..177], message);
        assert!(joined[177..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn answers_are_understood() {
        // The strip sent this, except for its serial number.
        let info = "52 42 19 64 82 00 05 01 22 01 00 47 11 22 33 44 55 66 77 88 e5 01 08 02 00";
        let expected = Info { model: "000501".into(), size: 34, leds: 71, version: [1, 8, 2] };
        assert_eq!(Message::read(&report(info)), Some(Message::Answer { id: 100, info: Some(expected) }));
        assert_eq!(Message::read(&report("52 42 08 01 87 e5 01 00")), Some(Message::Answer { id: 1, info: None }));
        assert_eq!(Message::read(&report("52 42 08 07 f1 00 01 00")), Some(Message::Button { sync: true }));
        assert_eq!(Message::read(&report("52 42 08 07 f1 00 00 00")), Some(Message::Button { sync: false }));
        assert_eq!(Message::read(&[0; 65]), None);
    }
}
