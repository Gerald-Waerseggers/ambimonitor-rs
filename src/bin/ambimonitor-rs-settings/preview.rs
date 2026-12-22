//! Pictures of a monitor with the strip behind it: a large one, and a small one for each mode.

use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use ambimonitor_rs::ambient::Leds;
use ambimonitor_rs::follow::Follower;
use ambimonitor_rs::protocol::Section;
use ambimonitor_rs::settings::{Mode, Settings, Start};
use eframe::egui::epaint::{Hsva, RectShape};
use eframe::egui::{
    self, Align2, Color32, ColorImage, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2,
};

use crate::widgets::{self, DARK, to_color};

/// The whole of a texture.
const ALL: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1.0, 1.0) };

/// Where the light goes from the left, the top and the right edge of a monitor.
const DIRECTIONS: [Vec2; 3] = [Vec2::LEFT, Vec2::UP, Vec2::RIGHT];

/// The colours of the LEDs as somebody in front of the monitor sees them: from the bottom left, over the top, to the
/// bottom right.
struct Lights {
    colors: Vec<Color32>,
    /// How many of them are on each side.
    side: usize,
}

impl Lights {
    fn even(leds: Leds, color: Color32) -> Self {
        Self { colors: vec![color; leds.all.into()], side: leds.side.into() }
    }

    fn of(sections: &[Section], leds: Leds, starts_at: Start) -> Self {
        let colors =
            sections.iter().flat_map(|section| (section.first..=section.last).map(|_| to_color(section.color)));
        let mut colors: Vec<Color32> = colors.take(leds.all.into()).collect();
        colors.resize(leds.all.into(), Color32::BLACK);
        if starts_at == Start::Right {
            colors.reverse();
        }
        Self { colors, side: leds.side.into() }
    }

    /// The LEDs along the edges of a monitor: on which edge each one is, where, and its colour.
    fn places(&self, body: Rect) -> impl Iterator<Item = (usize, Pos2, Color32)> {
        let (left, others) = self.colors.split_at(self.side);
        let (top, right) = others.split_at(others.len() - self.side);
        let corners = [body.left_bottom(), body.left_top(), body.right_top(), body.right_bottom()];
        [left, top, right].into_iter().enumerate().flat_map(move |(edge, colors)| {
            let place =
                move |led: usize| corners[edge].lerp(corners[edge + 1], (led as f32 + 0.5) / colors.len() as f32);
            colors.iter().enumerate().map(move |(led, color)| (edge, place(led), *color))
        })
    }

    /// Paints the light on the wall, which gets weaker with the distance.
    fn paint(&self, painter: &Painter, body: Rect, reach: f32) {
        const STEPS: [f32; 6] = [0.0, 0.12, 0.28, 0.48, 0.72, 1.0];
        const TURN: usize = 6;
        // It starts a little behind the monitor, whose corners are round.
        let behind = 0.03 * body.height();
        let (body, reach) = (body.shrink(behind), reach + behind);
        // The light goes around the corners, and fades out around the ends of the strip.
        let corners = [body.left_bottom(), body.left_top(), body.right_top(), body.right_bottom()];
        let turn = |corner: usize, before: Color32, after: Color32| {
            (0..=TURN).map(move |step| {
                let part = step as f32 / TURN as f32;
                let direction = Vec2::angled((corner as f32 + 1.0 + part) * FRAC_PI_2);
                (corners[corner], direction, before.lerp_to_gamma(after, part))
            })
        };
        let mut rim: Vec<(Pos2, Vec2, Color32)> = Vec::new();
        let mut last = None;
        for (edge, place, color) in self.places(body) {
            let (first_corner, before) = last.map_or((edge, Color32::BLACK), |(edge, color)| (edge + 1, color));
            rim.extend((first_corner..=edge).flat_map(|corner| turn(corner, before, color)));
            rim.push((place, DIRECTIONS[edge], color));
            last = Some((edge, color));
        }
        if let Some((edge, color)) = last {
            rim.extend(turn(edge + 1, color, Color32::BLACK));
        }

        // Without opacity, a colour is added to what is behind it, as light is.
        let mut mesh = Mesh::default();
        for (place, direction, color) in rim {
            for step in STEPS {
                let light = color.additive().gamma_multiply((1.0 - step).powi(2));
                mesh.colored_vertex(place + reach * step * direction, light);
            }
        }
        let count = STEPS.len() as u32;
        let points = mesh.vertices.len() as u32 / count;
        for (point, ring) in (1..points).flat_map(|point| (1..count).map(move |ring| (point, ring))) {
            let [far, near] = [point * count + ring, (point - 1) * count + ring];
            mesh.add_triangle(near - 1, near, far);
            mesh.add_triangle(near - 1, far, far - 1);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// Paints a monitor of 16:9 with its stand and returns the place of its screen.
fn monitor(painter: &Painter, body: Rect) -> Rect {
    let unit = body.height() / 100.0;
    let (foot, gray) = (body.center_bottom() + Vec2::new(0.0, 22.0 * unit), Color32::from_gray(38));
    painter.rect_filled(
        Rect::from_center_size(foot - Vec2::new(0.0, 12.0 * unit), Vec2::new(16.0, 24.0) * unit),
        0.0,
        gray,
    );
    let base = Rect::from_center_size(foot, Vec2::new(54.0, 4.0) * unit);
    painter.rect_filled(base, 2.0 * unit, Color32::from_gray(48));
    let outline = Stroke::new(1.0, Color32::from_gray(60));
    painter.rect(body, 3.0 * unit, Color32::from_gray(22), outline, StrokeKind::Inside);
    let screen = body.shrink(2.0 * unit + 1.0);
    painter.rect_filled(screen, 1.5 * unit, Color32::from_gray(6));
    screen
}

/// Where the monitor goes in a place, with room for the light around it.
fn body_in(area: Rect, reach: f32) -> Rect {
    let room = Vec2::new(area.width() - 2.0 * reach, area.height() - reach);
    // The stand is as high as a quarter of the monitor.
    let height = (room.y / 1.25).min(room.x * 9.0 / 16.0);
    let top = area.top() + reach + (room.y - 1.25 * height) / 2.0;
    Rect::from_min_size(Pos2::new(area.center().x - height * 8.0 / 9.0, top), Vec2::new(height * 16.0 / 9.0, height))
}

/// A small picture for a mode.
pub fn paint_mode(painter: &Painter, area: Rect, mode: Mode, settings: &Settings, seconds: f32) {
    let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
    painter.rect_filled(area, 5.0, DARK);
    let reach = area.height() * 0.26;
    let body = body_in(area.shrink(2.0), reach);
    let leds = Leds { all: 34, side: 9 };
    let along = |led: usize| led as f32 / 33.0;
    let color = |led: usize| match mode {
        Mode::Color => to_color(settings.color),
        // The colours of the program's icon.
        Mode::Sync => sunset(along(led)),
        Mode::Dynamic => Hsva::new((along(led) - 0.12 * seconds).rem_euclid(1.0), 0.95, 1.0, 1.0).into(),
        Mode::Rhythm => {
            let beat = 0.45 + 0.55 * beat(seconds, 0).max(beat(seconds, 3));
            Color32::from(Hsva::new(0.78 - 0.3 * along(led), 0.9, 1.0, 1.0)).gamma_multiply(beat)
        }
    };
    let lights = Lights { colors: (0..34).map(color).collect(), side: leds.side.into() };
    lights.paint(&painter, body, reach);
    let screen = monitor(&painter, body);
    match mode {
        Mode::Sync => {
            let mut mesh = Mesh::default();
            for step in 0..=8 {
                let part = step as f32 / 8.0;
                let x = egui::lerp(screen.x_range(), part);
                mesh.colored_vertex(Pos2::new(x, screen.top()), sunset(part).gamma_multiply(0.85));
                mesh.colored_vertex(Pos2::new(x, screen.bottom()), Color32::from_gray(14));
            }
            for left in (0..8).map(|step| 2 * step) {
                mesh.add_triangle(left, left + 1, left + 2);
                mesh.add_triangle(left + 1, left + 2, left + 3);
            }
            painter.add(Shape::mesh(mesh));
        }
        Mode::Rhythm => {
            const BARS: usize = 7;
            let width = screen.width() / (2 * BARS + 1) as f32;
            for bar in 0..BARS {
                let height = screen.height() * (0.15 + 0.65 * beat(seconds, bar));
                let x = screen.left() + width * (2 * bar + 1) as f32;
                let bottom = screen.bottom() - 0.1 * screen.height();
                let rect = Rect::from_min_max(Pos2::new(x, bottom - height), Pos2::new(x + width, bottom));
                painter.rect_filled(rect, 1.0, Hsva::new(0.78 - 0.3 * bar as f32 / BARS as f32, 0.7, 1.0, 1.0));
            }
        }
        Mode::Color | Mode::Dynamic => {}
    }
}

/// From orange over pink and purple to blue.
fn sunset(part: f32) -> Color32 {
    const COLORS: [Color32; 4] = [
        Color32::from_rgb(255, 122, 0),
        Color32::from_rgb(255, 40, 90),
        Color32::from_rgb(150, 60, 255),
        Color32::from_rgb(0, 150, 255),
    ];
    let place = part.clamp(0.0, 1.0) * 3.0;
    let index = (place as usize).min(2);
    COLORS[index].lerp_to_gamma(COLORS[index + 1], place - index as f32)
}

/// Something that goes up and down like music, from 0 to 1.
fn beat(seconds: f32, bar: usize) -> f32 {
    let bar = bar as f32;
    let wave = (seconds * (5.1 + 0.7 * bar) + 1.7 * bar).sin() * (seconds * (2.3 + 0.31 * bar) + bar).cos();
    (0.5 + 0.5 * wave).clamp(0.0, 1.0)
}

/// The large picture. When the strip follows the screen it shows what the LEDs get at this moment.
pub struct Preview {
    follower: Option<Follower>,
    /// What the follower goes by.
    followed: Settings,
    texture: TextureHandle,
}

impl Preview {
    pub fn new(ctx: &egui::Context) -> Self {
        let black = ColorImage::filled([1, 1], Color32::BLACK);
        let texture = ctx.load_texture("screen", black, TextureOptions::LINEAR);
        Self { follower: None, followed: Settings::default(), texture }
    }

    /// Takes the next picture of the screen, if the settings are about that.
    pub fn go_on(&mut self, settings: &Settings, leds: Leds) {
        if settings.mode != Mode::Sync {
            self.follower = None;
            return;
        }
        // The colours here should not be darker than on the screen.
        let mut settings = settings.clone();
        settings.strip.limit_power = false;
        // This window is not in full screen, and there would be nothing to see.
        settings.sync.only_full_screen = false;
        let follower = match &mut self.follower {
            Some(follower) => {
                if settings != self.followed {
                    follower.change(&settings, leds);
                }
                follower
            }
            none => none.insert(Follower::new(&settings, leds)),
        };
        self.followed = settings;
        follower.go_on(Duration::ZERO);
        let picture = follower.picture();
        if !picture.pixels.is_empty() {
            let pixels = picture.pixels.iter().map(|color| to_color(*color)).collect();
            self.texture.set(ColorImage::new([picture.width, picture.height], pixels), TextureOptions::LINEAR);
        }
    }

    /// Fills the space. With `sides` each side of the monitor has its own colour, and with `marks` every LED shows.
    pub fn show(&self, ui: &mut Ui, settings: &Settings, leds: Leds, sides: bool, marks: bool) {
        let space = ui.available_rect_before_wrap().shrink2(Vec2::new(6.0, 4.0));
        let wall = Rect::from_min_max(space.min + Vec2::new(0.0, 24.0), space.max);
        let caption = match settings.mode {
            _ if sides => "The sides of the monitor in three colors",
            _ if !settings.on => "The strip is switched off",
            Mode::Color => "The whole strip in one color",
            Mode::Sync if settings.sync.only_full_screen => "In full screen, the strip has the colors of the screen",
            Mode::Sync => "The strip has the colors of the screen, as it is now",
            Mode::Dynamic => "The strip's own moving effects",
            Mode::Rhythm => "The strip's own effects that move to sound",
        };
        let (font, weak) = (FontId::proportional(13.0), ui.visuals().weak_text_color());
        ui.painter().text(space.left_top() + Vec2::new(0.0, 11.0), Align2::LEFT_CENTER, caption, font, weak);

        let painter = ui.painter().with_clip_rect(wall);
        painter.rect_filled(wall, 8.0, DARK);
        let reach = (wall.width().min(wall.height()) * 0.17).min(110.0);
        let body = body_in(wall.shrink(8.0), reach);

        let mut lights = match &self.follower {
            _ if sides => Lights::of(&leds.sides(settings.strip.starts_at), leds, settings.strip.starts_at),
            _ if !settings.on => Lights::even(leds, Color32::BLACK),
            Some(follower) => Lights::of(&follower.sections(), leds, settings.strip.starts_at),
            None if settings.mode == Mode::Color => Lights::even(leds, to_color(settings.color)),
            // Only the strip itself knows what these look like.
            None => Lights::even(leds, Color32::from_gray(if marks { 0 } else { 26 })),
        };
        // The brightness of the LEDs goes up evenly with the numbers, and that of a screen does not.
        let strength = (f32::from(settings.brightness) / 100.0).powf(1.0 / 2.2);
        lights.colors.iter_mut().for_each(|color| *color = color.gamma_multiply(strength).to_opaque());
        lights.paint(&painter, body, reach);
        if marks {
            for (edge, place, color) in lights.places(body) {
                let outline = Stroke::new(1.0, Color32::from_gray(130));
                painter.circle(place + 7.0 * DIRECTIONS[edge], 2.6, color, outline);
            }
        }

        let screen = monitor(&painter, body);
        let light_gray = Color32::from_gray(150);
        if sides {
            let text = "Where the colors meet should be the corners of your monitor.";
            widgets::text_in(&painter, screen.shrink(24.0), text, 15.0, light_gray);
        } else if let Some(follower) = &self.follower {
            if let Some(problem) = follower.problem() {
                widgets::text_in(&painter, screen.shrink(24.0), problem, 14.0, light_gray);
            } else if !follower.picture().pixels.is_empty() {
                painter.add(RectShape::filled(screen, 3.0, Color32::WHITE).with_texture(self.texture.id(), ALL));
            }
        } else if matches!(settings.mode, Mode::Dynamic | Mode::Rhythm) && settings.on {
            let text = "This one comes from the strip itself, so it only shows there.";
            widgets::text_in(&painter, screen.shrink(24.0), text, 15.0, light_gray);
        }
        ui.allocate_rect(space, Sense::hover());
    }
}
