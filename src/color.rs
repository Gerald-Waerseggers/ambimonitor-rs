//! Colours, and what SyncLight does to them before it sends them.

use serde::{Deserialize, Serialize};

/// Red, green and blue. The settings file has it as "#rrggbb".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    pub const BLACK: Self = Self([0; 3]);

    /// The strongest channel.
    pub fn brightest(self) -> u8 {
        self.0.into_iter().fold(0, u8::max)
    }

    /// Whether every channel is at most this bright.
    pub fn is_below(self, limit: u8) -> bool {
        self.brightest() <= limit
    }

    /// Makes nearly black black, and what is nearly one of the three primary colours that colour. A dark LED has a
    /// tint, and a weak second colour spoils a strong one.
    ///
    /// SyncLight leaves all other colours as they are, so that LEDs jump when a colour gets past these limits. Here the
    /// ones close to them are changed in part.
    pub fn cleaned(self) -> Self {
        let mut sorted = self.0.map(f64::from);
        sorted.sort_by(f64::total_cmp);
        let [_, second, first] = sorted;
        // How far a value has come from one to another.
        let part = |from: f64, to: f64, value: f64| ((value - from) / (to - from)).clamp(0.0, 1.0);
        // Dark windows are often from 25 on, and should not lose their light.
        let light = part(20.0, 25.0, first);
        let purity = part(190.0, 200.0, first) * part(60.0, 50.0, second);
        Self(self.0.map(|channel| {
            let channel = f64::from(channel);
            let pure = if channel == first { 255.0 } else { 0.0 };
            (light * (channel + purity * (pure - channel))).round() as u8
        }))
    }

    /// This colour with three times the saturation, or as much as there can be.
    pub fn saturated(self) -> Self {
        let [r, g, b] = self.0.map(|channel| f64::from(channel) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let (sum, range) = (max + min, max - min);
        if range == 0.0 {
            return self;
        }
        let lightness = sum / 2.0;
        let saturation = (3.0 * range / if lightness > 0.5 { 2.0 - max - min } else { sum }).min(1.0);
        let hue = if max == r {
            (g - b) / range + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        } / 6.0;

        let high = if lightness < 0.5 {
            lightness * (1.0 + saturation)
        } else {
            lightness + saturation - lightness * saturation
        };
        let low = 2.0 * lightness - high;
        let channel = |hue: f64| {
            let hue = if hue < 0.0 { hue + 1.0 } else { hue };
            let hue = if hue > 1.0 { hue - 1.0 } else { hue };
            let value = if hue < 1.0 / 6.0 {
                low + 6.0 * (high - low) * hue
            } else if hue < 0.5 {
                high
            } else if hue < 2.0 / 3.0 {
                low + (high - low) * (2.0 / 3.0 - hue) * 6.0
            } else {
                low
            };
            (255.0 * value).round() as u8
        };
        Self([channel(hue + 1.0 / 3.0), channel(hue), channel(hue - 1.0 / 3.0)])
    }

    /// This colour, made darker if the LED would draw more power than one channel at full brightness does. A USB port
    /// cannot feed the whole strip in white.
    pub fn within_power_limit(self) -> Self {
        let sum: u32 = self.0.iter().map(|channel| u32::from(*channel)).sum();
        let excess = f64::from(sum) / 255.0;
        if sum > 255 { Self(self.0.map(|channel| (f64::from(channel) / excess) as u8)) } else { self }
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let digits = text.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()));
        let number = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
        let [_, r, g, b] = number.ok_or_else(|| format!("\"{text}\" is not a colour like \"#ff3d00\""))?.to_be_bytes();
        Ok(Self([r, g, b]))
    }
}

impl From<Rgb> for String {
    fn from(Rgb([r, g, b]): Rgb) -> Self {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_cleaned() {
        assert_eq!(Rgb([20, 20, 20]).cleaned(), Rgb::BLACK);
        assert_eq!(Rgb([22, 20, 10]).cleaned(), Rgb([9, 8, 4]));
        assert_eq!(Rgb([25, 25, 25]).cleaned(), Rgb([25, 25, 25]));
        assert_eq!(Rgb([200, 50, 50]).cleaned(), Rgb([255, 0, 0]));
        assert_eq!(Rgb([40, 195, 50]).cleaned(), Rgb([20, 225, 25]));
        assert_eq!(Rgb([50, 50, 190]).cleaned(), Rgb([50, 50, 190]));
        assert_eq!(Rgb([255, 60, 0]).cleaned(), Rgb([255, 60, 0]));
        assert_eq!(Rgb([255, 255, 0]).cleaned(), Rgb([255, 255, 0]));
    }

    #[test]
    fn a_small_change_stays_small() {
        let leds = |color: [u8; 3]| Rgb(color).cleaned().saturated().within_power_limit().0;
        for (r, g, b) in (0..=u8::MAX).flat_map(|r| (0..51).flat_map(move |g| (0..51).map(move |b| (r, 5 * g, 5 * b))))
        {
            let before = leds([r, g, b]);
            for channel in 0..3 {
                let mut color = [r, g, b];
                color[channel] += u8::from(color[channel] < u8::MAX);
                let after = leds(color);
                let change = before.into_iter().zip(after).map(|(a, b)| a.abs_diff(b)).max().unwrap();
                assert!(change <= 10, "{:?} and {color:?} become {before:?} and {after:?}", [r, g, b]);
            }
        }
    }

    #[test]
    fn power_is_limited() {
        assert_eq!(Rgb([255, 255, 255]).within_power_limit(), Rgb([85, 85, 85]));
        assert_eq!(Rgb([255, 61, 0]).within_power_limit(), Rgb([205, 49, 0]));
        assert_eq!(Rgb([100, 100, 55]).within_power_limit(), Rgb([100, 100, 55]));
    }

    #[test]
    fn saturation_keeps_gray_gray() {
        assert_eq!(Rgb([90, 90, 90]).saturated(), Rgb([90, 90, 90]));
        assert_eq!(Rgb([255, 0, 0]).saturated(), Rgb([255, 0, 0]));
        assert_eq!(Rgb([140, 120, 120]).saturated(), Rgb([160, 100, 100]));
    }

    #[test]
    fn a_color_has_a_code() {
        assert_eq!(Rgb::try_from("#FF3d00".to_string()), Ok(Rgb([255, 61, 0])));
        assert_eq!(String::from(Rgb([255, 61, 0])), "#ff3d00");
        for wrong in ["ff3d00", "#ff3d0", "#ff3d0g", "#ff3d000", ""] {
            assert!(Rgb::try_from(wrong.to_string()).is_err(), "{wrong}");
        }
    }
}
