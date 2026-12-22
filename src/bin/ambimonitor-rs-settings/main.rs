//! The settings window.
//!
//! It works out the colours of the screen with the program's own code, so what it shows is what the strip does.
//! "Apply" writes the file that the running program follows. Until then, changes are only tried on the strip: that
//! ends with this window.

#![windows_subsystem = "windows"]

mod preview;
mod widgets;

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use ambimonitor_rs::ambient::Leds;
use ambimonitor_rs::lifecycle::Running;
use ambimonitor_rs::protocol::Info;
use ambimonitor_rs::settings::{self, Area, Colors, Ear, Mode, OnExit, Settings, Speed, Start, Style, Trial};
use ambimonitor_rs::strip::Strip;
use ambimonitor_rs::{Result, autostart, monitor};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Vec2};

use preview::Preview;

const TITLE: &str = "Ambimonitor Settings";

/// How often moving pictures go on.
const FRAME: Duration = Duration::from_millis(33);
/// How long to wait at least before a change is tried on the strip, because a slider makes many of them.
const TRY: Duration = Duration::from_millis(100);
/// How often to look whether the program runs and whether something else changed the file.
const LOOK: Duration = Duration::from_millis(500);

fn main() -> eframe::Result {
    if window::bring_to_front(TITLE) {
        return Ok(());
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let path = match arguments.as_slice() {
        [option, file] if option == "--settings" => Some(file.into()),
        _ => settings::default_path(),
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([960.0, 820.0])
        .with_min_inner_size([880.0, 640.0])
        .with_icon(window::icon());
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("ambimonitor-rs-settings", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, path)))))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Lights,
    Setup,
}

struct App {
    path: Option<PathBuf>,
    watch: Option<settings::Watch>,
    /// What the file says, or the defaults when there is none or it has a mistake.
    saved: Settings,
    mistake: bool,
    /// What the window shows.
    edit: Settings,

    tab: Tab,
    preview: Preview,
    started: Instant,
    last_frame: Instant,
    /// Whether each side of the monitor has its own colour for now.
    shows_sides: bool,

    /// The strip, or why it was not found yet. At first this is not known.
    strip: Option<Result<Info>>,
    found: Receiver<Result<Info>>,
    monitors: Vec<monitor::Monitor>,
    starts_with_windows: bool,

    /// Whether to try changes on the strip.
    trying: bool,
    trial: Option<Trial>,
    tried: Settings,
    next_try: Instant,

    running: bool,
    synclight: bool,
    next_look: Instant,
    message: Option<Message>,
}

struct Message {
    text: String,
    error: bool,
    since: Instant,
}

impl App {
    fn new(ctx: &egui::Context, path: Option<PathBuf>) -> Self {
        let mut app = Self {
            watch: path.clone().map(settings::Watch::new),
            path,
            saved: Settings::default(),
            mistake: false,
            edit: Settings::default(),
            tab: Tab::Lights,
            preview: Preview::new(ctx),
            started: Instant::now(),
            last_frame: Instant::now(),
            shows_sides: false,
            strip: None,
            found: find_strip(ctx.clone()),
            monitors: Vec::new(),
            starts_with_windows: false,
            trying: true,
            trial: None,
            tried: Settings::default(),
            next_try: Instant::now(),
            running: false,
            synclight: false,
            next_look: Instant::now(),
            message: None,
        };
        if app.path.is_none() {
            app.tell_problem("APPDATA is not set, so the settings cannot be saved.".into());
        }
        app
    }

    /// Takes over what the file says, but not over unsaved changes.
    fn read(&mut self) {
        let Some(path) = &self.path else { return };
        let file = Settings::load(path);
        self.mistake = file.is_err();
        match file {
            Ok(file) => {
                let file = file.unwrap_or_default();
                if self.edit == self.saved {
                    self.edit = file.clone();
                }
                self.saved = file;
                self.message = self.message.take().filter(|message| !message.error);
            }
            Err(problem) => self.tell_problem(format!("{problem}. Apply replaces it.")),
        }
    }

    fn unsaved(&self) -> bool {
        self.edit != self.saved || self.mistake
    }

    fn tell(&mut self, text: &str) {
        self.message = Some(Message { text: text.into(), error: false, since: Instant::now() });
    }

    fn tell_problem(&mut self, text: String) {
        self.message = Some(Message { text, error: true, since: Instant::now() });
    }

    /// Keeps up with the program, the file and the clock.
    fn look_around(&mut self) {
        if let Some(strip) = self.found.try_iter().last() {
            self.strip = Some(strip);
        }
        if Instant::now() < self.next_look {
            return;
        }
        self.next_look = Instant::now() + LOOK;
        self.running = Running::find().is_some();
        self.synclight = window::synclight_runs();
        self.starts_with_windows = autostart::is_on();
        self.monitors = monitor::all();
        if self.watch.as_mut().is_some_and(settings::Watch::changed) {
            self.read();
        }
        if self.message.as_ref().is_some_and(|message| !message.error && message.since.elapsed().as_secs() >= 8) {
            self.message = None;
        }
    }

    /// The LEDs as the settings divide them. Until the strip was found, the usual one stands in for it.
    fn leds(&self) -> Leds {
        let usual = Info { model: String::new(), size: 34, leds: Leds::USUAL.all, version: [0; 3] };
        let strip = self.strip.as_ref().and_then(|strip| strip.as_ref().ok());
        Leds::new(strip.unwrap_or(&usual), self.edit.strip.side_leds)
    }

    /// Moves all pictures on when it is time.
    fn go_on(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().minimized == Some(true)) {
            return ctx.request_repaint_after(LOOK);
        }
        if self.last_frame.elapsed() >= FRAME {
            self.last_frame = Instant::now();
            let leds = self.leds();
            self.preview.go_on(&self.edit, leds);
        }
        ctx.request_repaint_after(FRAME.saturating_sub(self.last_frame.elapsed()));
    }

    /// Shows unsaved changes on the strip.
    fn try_on(&mut self) {
        let Some(path) = &self.path else { return };
        if !(self.running && (self.trying && self.unsaved() || self.shows_sides)) {
            self.trial = None;
            return;
        }
        let mut edit = self.edit.clone();
        edit.strip.show_sides = self.shows_sides;
        if self.trial.is_some() && self.tried == edit || Instant::now() < self.next_try {
            return;
        }
        self.next_try = Instant::now() + TRY;
        let result = match &self.trial {
            Some(trial) => trial.change(&edit),
            None => Trial::start(&edit, path).map(|trial| self.trial = Some(trial)),
        };
        match result {
            Ok(()) => self.tried = edit,
            Err(problem) => self.tell_problem(problem),
        }
    }

    fn apply(&mut self) {
        let Some(path) = &self.path else { return };
        match self.edit.save(path) {
            Ok(()) => {
                self.saved = self.edit.clone();
                self.mistake = false;
                self.tell(if self.running {
                    "Saved."
                } else {
                    "Saved. The strip uses these settings when the program starts."
                });
            }
            Err(problem) => self.tell_problem(problem),
        }
    }

    /// Starts the program, which is next to this one.
    fn start_lights(&mut self) {
        let start = || {
            let mut program = Command::new(std::env::current_exe()?.with_file_name("ambimonitor-rs.exe"));
            if self.path != settings::default_path()
                && let Some(path) = &self.path
            {
                program.arg("--settings").arg(path);
            }
            program.spawn()
        };
        match start() {
            Ok(_) => self.tell("Starting..."),
            Err(problem) => self.tell_problem(format!("Could not start ambimonitor-rs.exe: {problem}")),
        }
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (tab, label) in [(Tab::Lights, "Lights"), (Tab::Setup, "Setup")] {
                let button = egui::Button::selectable(self.tab == tab, RichText::new(label).size(15.0));
                if ui.add(button.min_size(Vec2::new(100.0, 30.0))).clicked() {
                    self.tab = tab;
                    // The other tab has no way to end it.
                    self.shows_sides = false;
                }
            }
            ui.add_space(12.0);
            let warning = match &self.strip {
                Some(Err(problem)) => format!("{problem}."),
                _ if self.synclight => {
                    "SyncLight is running too, and both change the strip. Quit it with its icon next to the clock."
                        .into()
                }
                _ => return,
            };
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        });
        ui.add_space(4.0);
    }

    fn mode_cards(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let seconds = self.started.elapsed().as_secs_f32();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let width = (ui.available_width() - 3.0 * 8.0) / 4.0;
            for mode in Mode::ALL {
                let selected = *mode == self.edit.mode;
                let (rect, response) = widgets::choice(ui, Vec2::new(width, 128.0), mode.label(), selected);
                let picture = Rect::from_min_max(rect.min + Vec2::splat(7.0), rect.max - Vec2::new(7.0, 30.0));
                preview::paint_mode(ui.painter(), picture, *mode, &self.edit, seconds);
                let (name, font) = (Pos2::new(rect.center().x, rect.bottom() - 15.0), FontId::proportional(14.0));
                let color = widgets::text_color(ui, selected);
                ui.painter().text(name, Align2::CENTER_CENTER, mode.label(), font, color);
                if response.clicked() {
                    self.edit.mode = *mode;
                }
            }
        });
        ui.add_space(6.0);
    }

    fn light_settings(&mut self, ui: &mut egui::Ui) {
        let edit = &mut self.edit;
        widgets::section(ui, "Strip");
        ui.checkbox(&mut edit.on, "On");
        ui.add_space(4.0);
        let grid = |name: &str| egui::Grid::new(name.to_owned()).num_columns(2).spacing([12.0, 9.0]);
        grid("strip").show(ui, |ui| widgets::percent(ui, "Brightness", "", 1..=100, &mut edit.brightness));

        widgets::section(ui, edit.mode.label());
        match edit.mode {
            Mode::Color => {
                widgets::quick_colors(ui, &mut edit.color);
                ui.add_space(8.0);
                widgets::color(ui, &mut edit.color);
            }
            Mode::Sync => {
                let sync = &mut edit.sync;
                grid("sync").show(ui, |ui| {
                    let hint =
                        "Movie fades from color to color and ignores black bars. Game shows every change at once.";
                    widgets::choices(ui, "Best for", hint, Style::ALL, Style::label, &mut sync.style);
                    let hint = "How fast the LEDs follow the screen. The slower, the smoother.";
                    widgets::choices(ui, "Speed", hint, Speed::ALL, Speed::label, &mut sync.speed);
                    let hint = "Vivid takes single spots of the screen. Soft takes the average around them.";
                    widgets::choices(ui, "Colors", hint, Colors::ALL, Colors::label, &mut sync.colors);
                    let hint = "The part of the screen that the colors come from";
                    widgets::choices(ui, "Taken from", hint, Area::ALL, Area::label, &mut sync.area);
                    if self.monitors.len() > 1 || !sync.monitor.is_empty() {
                        monitors(ui, &self.monitors, &mut sync.monitor);
                    }
                });
                ui.add_space(6.0);
                ui.checkbox(&mut sync.saturate, "Stronger colors");
                ui.checkbox(&mut sync.only_full_screen, "Only in full screen")
                    .on_hover_text("Follows the screen while a film, a game or anything else fills all of it.");
                if sync.only_full_screen {
                    ui.indent("otherwise", |ui| ui.weak("Otherwise the strip has the color set in Color."));
                }
                ui.checkbox(&mut sync.pause_for_mouse, "Pause while the mouse moves")
                    .on_hover_text("SyncLight calls this FPS optimization. Here it is hardly ever useful.");
            }
            Mode::Dynamic => {
                const PICTURES: [&str; 7] =
                    ["a record", "a flame", "two slashes", "two footprints", "a dot in a circle", "a lemon", "a wave"];
                widgets::effects(ui, &mut edit.dynamic.effect, &PICTURES);
                ui.add_space(10.0);
                grid("dynamic").show(ui, |ui| widgets::percent(ui, "Speed", "", 0..=100, &mut edit.dynamic.speed));
            }
            Mode::Rhythm => {
                const PICTURES: [&str; 7] =
                    ["a ring of dots", "a swirl", "stars", "bubbles", "microphones", "a rainbow", "a burst"];
                widgets::effects(ui, &mut edit.rhythm.effect, &PICTURES);
                ui.add_space(10.0);
                grid("rhythm").show(ui, |ui| {
                    widgets::choices(ui, "Listen to", "", Ear::ALL, Ear::label, &mut edit.rhythm.listen_to);
                    if edit.rhythm.listen_to == Ear::Strip {
                        let hint = "How well the microphone in the strip's controller hears";
                        widgets::percent(ui, "Sensitivity", hint, 0..=100, &mut edit.rhythm.sensitivity);
                    }
                });
            }
        }
        ui.add_space(8.0);
    }

    fn setup(&mut self, ui: &mut egui::Ui) {
        let leds = self.leds();
        widgets::section(ui, "Strip");
        match &self.strip {
            Some(Ok(strip)) => {
                let [major, minor, patch] = strip.version;
                let (count, size) = (strip.leds, strip.size);
                ui.label(format!("{count} LEDs, made for {size} inches, firmware {major}.{minor}.{patch}"));
            }
            Some(Err(problem)) => _ = ui.label(format!("{problem}.")),
            None => _ = ui.label("Looking for the strip..."),
        }
        ui.add_space(6.0);
        let strip = &mut self.edit.strip;
        egui::Grid::new("strip").num_columns(2).spacing([12.0, 9.0]).show(ui, |ui| {
            let hint = "The end with the cable, seen from the front";
            widgets::choices(ui, "Starts at the", hint, Start::ALL, Start::label, &mut strip.starts_at);
            let hint = "The other LEDs are along the top. Change this if the corners are not in the right place.";
            let name = ui.label("LEDs on each side").on_hover_text(hint);
            let mut side = leds.side;
            let slider = egui::Slider::new(&mut side, 0..=leds.all / 2);
            if ui.add(slider).labelled_by(name.id).on_hover_text(hint).changed() {
                strip.side_leds = Some(side);
            }
            ui.end_row();
            ui.label("");
            let automatic = egui::Button::new("As in SyncLight");
            if ui.add_enabled(strip.side_leds.is_some(), automatic).clicked() {
                strip.side_leds = None;
            }
            ui.end_row();
        });
        ui.add_space(4.0);
        ui.add_enabled(self.running, egui::Checkbox::new(&mut self.shows_sides, "Show the sides in three colors"))
            .on_hover_text("Red on the left, green along the top and blue on the right, for as long as this is ticked")
            .on_disabled_hover_text("The program has to run for this.");
        ui.add_space(4.0);
        ui.checkbox(&mut strip.limit_power, "Limit the power")
            .on_hover_text("Keeps the strip from drawing more than a USB port can give. Bright colors get darker.");

        widgets::section(ui, "Program");
        egui::Grid::new("program").num_columns(2).spacing([12.0, 9.0]).show(ui, |ui| {
            let hint = "What happens when the program stops, and when the PC goes to sleep or shuts down";
            widgets::choices(ui, "On exit and sleep", hint, OnExit::ALL, OnExit::label, &mut self.edit.on_exit);
        });
        ui.add_space(4.0);
        let start = ui.checkbox(&mut self.starts_with_windows, "Start when I sign in to Windows");
        if start.on_hover_text("This changes at once, without Apply.").changed()
            && let Err(problem) = autostart::set(self.starts_with_windows)
        {
            self.tell_problem(problem);
        }
        ui.add_space(8.0);
    }

    fn actions(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            let (dot, text) = if self.running {
                (Color32::from_rgb(64, 200, 96), "Running")
            } else {
                (Color32::from_gray(128), "Not running")
            };
            let (place, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
            ui.painter().circle_filled(place.center(), 5.0, dot);
            ui.label(text);
            if self.running {
                ui.add_space(8.0);
                ui.checkbox(&mut self.trying, "Try changes on the strip")
                    .on_hover_text("Shows what you change here on the strip at once. Without Apply it goes back.");
            } else if ui.button("Start").on_hover_text("Starts the program that drives the strip").clicked() {
                self.start_lights();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let unsaved = self.unsaved();
                let button = |label: RichText, width| egui::Button::new(label).min_size(Vec2::new(width, 28.0));
                let apply = button(RichText::new("Apply").strong(), 88.0);
                if ui
                    .add_enabled(unsaved && self.path.is_some(), apply)
                    .on_hover_text("Saves the settings (Ctrl+S)")
                    .clicked()
                {
                    self.apply();
                }
                if ui.add_enabled(self.edit != self.saved, button("Revert".into(), 0.0)).clicked() {
                    self.edit = self.saved.clone();
                }
                if ui.add_enabled(self.edit != Settings::default(), button("Defaults".into(), 0.0)).clicked() {
                    self.edit = Settings::default();
                }
                ui.add_space(8.0);
                let (text, color) = match &self.message {
                    Some(message) if message.error => (message.text.as_str(), ui.visuals().error_fg_color),
                    _ if unsaved && self.trial.is_some() => {
                        ("Shown on the strip, not saved", ui.visuals().warn_fg_color)
                    }
                    _ if unsaved => ("Unsaved changes", ui.visuals().warn_fg_color),
                    Some(message) => (message.text.as_str(), ui.visuals().weak_text_color()),
                    None => return,
                };
                ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.look_around();
        self.go_on(ui.ctx());
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) && self.unsaved() {
            self.apply();
        }

        egui::Panel::top("tabs").show(ui, |ui| self.tabs(ui));
        egui::Panel::bottom("actions").show(ui, |ui| {
            ui.add_space(6.0);
            self.actions(ui);
            ui.add_space(6.0);
        });
        if self.tab == Tab::Lights {
            egui::Panel::top("modes").show(ui, |ui| self.mode_cards(ui));
        }
        egui::Panel::left("settings").resizable(false).exact_size(344.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                Tab::Lights => self.light_settings(ui),
                Tab::Setup => self.setup(ui),
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            self.preview.show(ui, &self.edit, self.leds(), self.shows_sides, self.tab == Tab::Setup);
        });

        self.try_on();
    }
}

/// A list of the monitors.
fn monitors(ui: &mut egui::Ui, monitors: &[monitor::Monitor], chosen: &mut String) {
    const MAIN: &str = "The main one";
    let name = ui.label("Monitor");
    let text = if chosen.is_empty() { MAIN } else { chosen.as_str() };
    let list = egui::ComboBox::from_id_salt("monitor").width(176.0).selected_text(text.to_owned());
    let list = list.show_ui(ui, |ui| {
        ui.selectable_value(chosen, String::new(), MAIN);
        for monitor in monitors {
            ui.selectable_value(chosen, monitor.name.clone(), &monitor.name);
        }
    });
    list.response.labelled_by(name.id);
    ui.end_row();
}

/// Looks for the strip until it is there.
fn find_strip(ctx: egui::Context) -> Receiver<Result<Info>> {
    let (sender, found) = mpsc::channel();
    thread::spawn(move || {
        loop {
            let strip = Strip::open(|_| {}).map(|strip| strip.info.clone());
            let is_there = strip.is_ok();
            if sender.send(strip).is_err() || is_there {
                return ctx.request_repaint();
            }
            ctx.request_repaint();
            thread::sleep(Duration::from_secs(3));
        }
    });
    found
}

/// What the libraries do not do for a window.
mod window {
    use eframe::egui::IconData;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    use windows::core::{HSTRING, w};

    /// Shows the window with this title, if there is one.
    pub fn bring_to_front(title: &str) -> bool {
        let Ok(window) = (unsafe { FindWindowW(None, &HSTRING::from(title)) }) else { return false };
        unsafe {
            if IsIconic(window).as_bool() {
                _ = ShowWindow(window, SW_RESTORE);
            }
            _ = SetForegroundWindow(window);
        }
        true
    }

    /// Its window is always there, but mostly hidden.
    pub fn synclight_runs() -> bool {
        unsafe { FindWindowW(w!("Chrome_WidgetWin_1"), w!("SyncLight")) }.is_ok()
    }

    /// The picture of 64 x 64 pixels in the icon file. It is a plain bitmap, stored from the bottom up.
    pub fn icon() -> IconData {
        const FILE: &[u8] = include_bytes!("../../../assets/ambimonitor-rs.ico");
        const SIZE: usize = 64;
        const BITMAP_HEADER: usize = 40;
        let entries = FILE[6..].as_chunks::<16>().0;
        let entry = entries.iter().find(|entry| usize::from(entry[0]) == SIZE).expect("the icon has this size");
        let start = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize + BITMAP_HEADER;
        let rows = FILE[start..][..4 * SIZE * SIZE].chunks(4 * SIZE).rev();
        let rgba = rows.flat_map(|row| row.as_chunks().0.iter().flat_map(|&[b, g, r, a]| [r, g, b, a])).collect();
        IconData { rgba, width: SIZE as u32, height: SIZE as u32 }
    }
}
