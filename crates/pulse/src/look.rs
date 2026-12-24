//! Pulse's own small pieces on top of `ui_kit` and `ui_buttons`: page titles
//! with their symbol, group titles, empty pages, a tick box and a progress bar
//! in teal, menus behind a button, rows of buttons that wrap.

use crate::theme;
use crate::ui_buttons::{self, Icon, IconButton};
use crate::ui_kit::{self, c, mix, r, ts};
use egui::{pos2, vec2, CornerRadius, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui};

/// The title of a page: its symbol (as in the navigation), its name, a remark.
pub fn page(ui: &mut Ui, icon: Icon, title: &str, note: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(24.0, 28.0), Sense::hover());
        ui_buttons::paint(
            ui.painter(),
            rect.shrink2(vec2(1.0, 3.0)),
            icon,
            theme::BRAND,
        );
        ui.label(RichText::new(title).size(ts::HEADING).color(c::TEXT_STRONG));
        if !note.is_empty() {
            ui_kit::line(ui, RichText::new(note).color(theme::MUTED));
        }
    });
    ui.add_space(6.0);
}

/// The title of a group: a teal stroke and the word.
pub fn group(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (rect, _) = ui.allocate_exact_size(vec2(3.0, 14.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, theme::BRAND);
        ui.label(RichText::new(text).color(c::TEXT_STRONG));
    });
}

/// Nothing here (yet): the page's symbol, what is missing, what to do.
pub fn empty(ui: &mut Ui, icon: Icon, title: &str, hint: &str) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, r::M, mix(c::BG2, theme::BRAND, 0.14));
        ui_buttons::paint(ui.painter(), rect.shrink(15.0), icon, theme::BRAND);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.label(RichText::new(title).size(ts::TITLE).color(c::TEXT_STRONG));
            if !hint.is_empty() {
                ui.label(RichText::new(hint).color(theme::MUTED));
            }
        });
    });
    ui.add_space(8.0);
}

/// Buttons (and short texts) in a row that goes on in the next line.
pub fn flow<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        // Else a button at the end of the line is cut instead of moved down.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        add(ui)
    })
    .inner
}

/// A menu behind a button.
pub fn menu(ui: &mut Ui, button: IconButton, add: impl FnOnce(&mut Ui)) {
    let resp = ui.add(button);
    egui::Popup::menu(&resp).gap(4.0).show(|ui| {
        ui.spacing_mut().button_padding = vec2(8.0, 4.0);
        egui::ScrollArea::vertical().max_height(460.0).show(ui, add);
    });
}

/// A tick box, teal when on.
pub fn tick(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    tick_named(ui, on, text, text)
}

/// A tick box without a word beside it; `name` is what screen readers say.
pub fn tick_only(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    tick_named(ui, on, "", name)
}

fn tick_named(ui: &mut Ui, on: &mut bool, text: &str, name: &str) -> Response {
    const BOX: f32 = 18.0;
    let color = if ui.is_enabled() {
        theme::TEXT
    } else {
        theme::GREY
    };
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(ts::BODY),
        color,
    );
    let gap = if text.is_empty() { 0.0 } else { 8.0 };
    let size = vec2(
        BOX + gap + galley.size().x,
        ui.spacing().interact_size.y.max(BOX),
    );
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, name));
    if ui.is_rect_visible(rect) {
        let b = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - BOX / 2.0),
            vec2(BOX, BOX),
        );
        let hot = enabled && (resp.hovered() || resp.has_focus());
        let p = ui.painter();
        let (fill, line) = match (*on, enabled) {
            (true, true) => (theme::BRAND, theme::BRAND),
            (true, false) => (theme::GREY, theme::GREY),
            (false, _) if hot => (c::BG3, theme::BRAND),
            (false, _) => (c::BG0, c::LINE_STRONG),
        };
        p.rect(b, r::S, fill, Stroke::new(1.0, line), StrokeKind::Inside);
        if *on {
            ui_buttons::paint(p, b.shrink(4.0), Icon::Check, theme::ON_BRAND);
        }
        p.galley(
            pos2(b.right() + gap, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
    }
    resp
}

/// How far something is: a flat teal bar and the numbers beside it.
pub fn progress(ui: &mut Ui, done: usize, total: usize, width: f32, text: &str) {
    let share = if total == 0 {
        1.0
    } else {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 10.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, text));
    let p = ui.painter();
    p.rect_filled(rect, r::S, c::BG3);
    let full = Rect::from_min_size(rect.min, vec2(rect.width() * share, rect.height()));
    p.rect_filled(full, r::S, theme::BRAND);
    ui.label(text);
}

/// The background of a list row: selected, under the pointer, or plain.
pub fn row_back(p: &egui::Painter, rect: Rect, on: bool, hot: bool) {
    if on {
        p.rect_filled(rect, CornerRadius::ZERO, theme::SELECT);
        ui_kit::row_edge(p, rect, theme::BRAND);
    } else if hot {
        p.rect_filled(rect, CornerRadius::ZERO, theme::HOVER);
    }
}

/// One line of text, cut with "…" at `width`.
pub fn cut(
    p: &egui::Painter,
    text: &str,
    size: f32,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_string(),
        egui::FontId::proportional(size),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    p.layout_job(job)
}
