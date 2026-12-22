//! The parts that the window is made of.

use ambimonitor_rs::color::Rgb;
use eframe::egui::color_picker::{Alpha, color_picker_color32};
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};

/// What is behind the pictures, whatever the window's own colours are.
pub const DARK: Color32 = Color32::from_rgb(12, 13, 15);

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(12.0);
    ui.heading(title);
    ui.add_space(6.0);
}

pub fn to_color(Rgb([r, g, b]): Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Something to choose with a click. The caller paints what is in it.
pub fn choice(ui: &mut Ui, size: Vec2, name: &str, selected: bool) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, name));
    let visuals = ui.visuals();
    if selected {
        let fill = visuals.selection.bg_fill.gamma_multiply(0.35);
        ui.painter().rect(rect, 8.0, fill, visuals.selection.stroke, StrokeKind::Inside);
    } else if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 8.0, visuals.widgets.hovered.weak_bg_fill);
    }
    (rect, response.on_hover_cursor(CursorIcon::PointingHand))
}

pub fn text_color(ui: &Ui, selected: bool) -> Color32 {
    if selected { ui.visuals().strong_text_color() } else { ui.visuals().text_color() }
}

/// The numbers of the strip's effects. SyncLight has pictures for them, which the hints describe.
pub fn effects(ui: &mut Ui, effect: &mut u8, pictures: &[&str]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (number, picture) in (1..).zip(pictures) {
            let selected = *effect == number;
            let (rect, response) = choice(ui, Vec2::new(41.0, 41.0), &format!("Effect {number}"), selected);
            if !selected {
                let outline = ui.visuals().widgets.noninteractive.bg_stroke;
                ui.painter().rect_stroke(rect, 8.0, outline, StrokeKind::Inside);
            }
            let font = FontId::proportional(16.0);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, number, font, text_color(ui, selected));
            if response.on_hover_text(format!("The one with {picture} in SyncLight")).clicked() {
                *effect = number;
            }
        }
    });
}

/// The colours that are one click away.
const QUICK: [(&str, Rgb); 7] = [
    ("Red", Rgb([255, 0, 0])),
    ("Green", Rgb([0, 255, 0])),
    ("Blue", Rgb([0, 0, 255])),
    ("Yellow", Rgb([255, 255, 0])),
    ("Magenta", Rgb([255, 0, 255])),
    ("Cyan", Rgb([0, 255, 255])),
    ("White", Rgb([255, 255, 255])),
];

pub fn quick_colors(ui: &mut Ui, color: &mut Rgb) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (name, quick) in QUICK {
            let (rect, response) = choice(ui, Vec2::new(41.0, 41.0), name, *color == quick);
            let outline = Stroke::new(1.0, Color32::from_white_alpha(50));
            ui.painter().circle(rect.center(), 14.0, to_color(quick), outline);
            if response.on_hover_text(name).clicked() {
                *color = quick;
            }
        }
    });
}

/// A field with all colours, and the colour's code to type or paste.
pub fn color(ui: &mut Ui, color: &mut Rgb) {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = 222.0;
        let mut picked = to_color(*color);
        if color_picker_color32(ui, &mut picked, Alpha::Opaque) {
            *color = Rgb([picked.r(), picked.g(), picked.b()]);
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let name = ui.label("Code");
        // While it is typed, the code is not always one of a colour.
        let id = ui.scope_id().with("code");
        let mut code = ui.data(|data| data.get_temp(id)).unwrap_or_else(|| String::from(*color));
        let field = egui::TextEdit::singleline(&mut code).desired_width(80.0).font(egui::TextStyle::Monospace);
        let field = ui.add(field).labelled_by(name.id);
        if field.changed()
            && let Ok(typed) = Rgb::try_from(format!("#{}", code.trim().trim_start_matches('#')))
        {
            *color = typed;
        }
        if field.has_focus() {
            ui.data_mut(|data| data.insert_temp(id, code));
        } else {
            ui.data_mut(|data| data.remove::<String>(id));
        }
    });
}

/// A name and a list to choose from.
pub fn choices<T: Copy + PartialEq>(
    ui: &mut Ui,
    name: &str,
    hint: &str,
    all: &[T],
    label: fn(T) -> &'static str,
    value: &mut T,
) {
    let name_label = ui.label(name).on_hover_text(hint);
    let list = egui::ComboBox::from_id_salt(name).width(176.0).selected_text(label(*value));
    let list = list.show_ui(ui, |ui| {
        for choice in all {
            ui.selectable_value(value, *choice, label(*choice));
        }
    });
    list.response.labelled_by(name_label.id).on_hover_text(hint);
    ui.end_row();
}

/// A name and a number in percent.
pub fn percent(ui: &mut Ui, name: &str, hint: &str, range: std::ops::RangeInclusive<u8>, value: &mut u8) {
    let name = ui.label(name).on_hover_text(hint);
    ui.add(egui::Slider::new(value, range).suffix(" %")).labelled_by(name.id).on_hover_text(hint);
    ui.end_row();
}

/// Text in the middle of a place.
pub fn text_in(painter: &egui::Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    let mut job = LayoutJob::simple(text.to_owned(), FontId::proportional(size), color, rect.width());
    job.halign = Align::Center;
    let galley = painter.layout_job(job);
    painter.galley(rect.center() - Vec2::new(0.0, galley.size().y / 2.0), galley, color);
}
