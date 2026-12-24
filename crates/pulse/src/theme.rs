//! Colours and visual style, the same as the other Showtime Suite tools:
//! dark, with the same meaning colours everywhere (green = good, yellow =
//! attention, red = error) and Pulse's own teal for what is selected, active
//! or measured. The traffic light uses exactly the meaning colours; every
//! status also has its own symbol and word, so colour is never the only sign
//! and the green of "OK" is never taken for the teal of the app.

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Rect, Shape, Stroke};
use pulse_core::Status;

use crate::ui_buttons;
use crate::ui_kit::{self, c};

// The suite's tokens under the names Pulse uses (see `ui_kit`).
pub const BG: Color32 = c::BG0;
pub const PANEL: Color32 = c::BG1;
pub const CARD: Color32 = c::BG2;
pub const LINE: Color32 = c::LINE;
pub const TEXT: Color32 = c::TEXT;
pub const MUTED: Color32 = c::TEXT2;
pub const OK: Color32 = c::OK;
/// Selected, active, measured: Pulse's teal.
pub const ACCENT: Color32 = BRAND;
pub const WARN: Color32 = c::WARN;
pub const ERROR: Color32 = c::ERROR;
/// Grey of unknown / not checked.
pub const GREY: Color32 = c::OFF;
/// Pulse's own colour (launcher tile, icon, active mode).
pub const BRAND: Color32 = Color32::from_rgb(45, 212, 191);
/// Ink on the brand colour.
pub const ON_BRAND: Color32 = Color32::from_rgb(3, 28, 24);
/// Behind selected rows and text: a teal tint, light text reads well on it.
pub const SELECT: Color32 = Color32::from_rgb(25, 62, 63);
/// Controls under the pointer.
pub const HOVER: Color32 = c::BG3_HOVER;

pub fn status_color(s: Status) -> Color32 {
    match s {
        Status::Ok => OK,
        Status::Warn => WARN,
        Status::Down => ERROR,
        Status::Unknown => GREY,
    }
}

/// The word for a light in the show views, read from afar: "ALL OK", "WARNING", "DOWN", "NO DATA".
/// The same word as written in the monitor's header: "All OK", "Warning", "Down", "No data".
pub fn light_title(s: Status) -> &'static str {
    match s {
        Status::Ok => "All OK",
        Status::Warn => "Warning",
        Status::Down => "Down",
        Status::Unknown => "No data",
    }
}

pub fn light_word(s: Status) -> &'static str {
    match s {
        Status::Ok => "ALL OK",
        Status::Warn => "WARNING",
        Status::Down => "DOWN",
        Status::Unknown => "NO DATA",
    }
}

/// The symbol of a status, drawn (no font glyphs): a tick in a circle, a
/// triangle with a bar, a cross in a square, a dash in a ring.
pub fn status_symbol(p: &Painter, r: Rect, s: Status) {
    status_symbol_in(p, r, s, status_color(s), BG);
}

/// The same symbol in other colours: `ink` is the mark inside.
pub fn status_symbol_in(p: &Painter, r: Rect, s: Status, color: Color32, ink: Color32) {
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0;
    let w = (rad * 0.22).max(1.5);
    let ink_line = Stroke::new(w, ink);
    match s {
        Status::Ok => {
            p.circle_filled(c, rad, color);
            p.add(Shape::line(
                vec![
                    c + vec2(-0.45, 0.02) * rad,
                    c + vec2(-0.12, 0.35) * rad,
                    c + vec2(0.48, -0.32) * rad,
                ],
                ink_line,
            ));
        }
        Status::Warn => {
            let pts = vec![
                c + vec2(0.0, -1.0) * rad,
                c + vec2(1.0, 0.8) * rad,
                c + vec2(-1.0, 0.8) * rad,
            ];
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
            p.line_segment(
                [c + vec2(0.0, -0.45) * rad, c + vec2(0.0, 0.22) * rad],
                ink_line,
            );
            p.circle_filled(c + vec2(0.0, 0.5) * rad, w * 0.6, ink);
        }
        Status::Down => {
            let sq = Rect::from_center_size(c, vec2(rad * 1.8, rad * 1.8));
            p.rect_filled(sq, CornerRadius::same((rad * 0.2) as u8), color);
            let k = rad * 0.45;
            p.line_segment([c + vec2(-k, -k), c + vec2(k, k)], ink_line);
            p.line_segment([c + vec2(-k, k), c + vec2(k, -k)], ink_line);
        }
        Status::Unknown => {
            p.circle_stroke(c, rad - w / 2.0, Stroke::new(w, color));
            p.line_segment(
                [pos2(c.x - rad * 0.4, c.y), pos2(c.x + rad * 0.4, c.y)],
                Stroke::new(w, color),
            );
        }
    }
}

/// The block on the left of a light or a device: filled with the status
/// colour when it is `loud` (the lights, problems), a tint of it when it is
/// not (devices that are fine, acknowledged ones). `size` is the symbol's.
pub fn status_block(p: &Painter, r: Rect, radius: CornerRadius, s: Status, loud: bool, size: f32) {
    let color = status_color(s);
    let sym = Rect::from_center_size(r.center(), vec2(size, size));
    if loud && s != Status::Unknown {
        p.rect_filled(r, radius, color);
        status_symbol_in(p, sym, s, c::INK, color);
    } else {
        p.rect_filled(r, radius, ui_kit::mix(c::BG2, color, 0.18));
        status_symbol(p, sym, s);
    }
}

pub fn apply(ctx: &egui::Context) {
    let brand = ui_kit::Brand {
        color: BRAND,
        on: ON_BRAND,
    };
    ui_kit::apply(ctx, brand);
    ui_buttons::install(ctx, brand);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.selection.bg_fill = SELECT;
        v.selection.stroke = Stroke::new(1.0, ui_kit::mix(BRAND, Color32::WHITE, 0.45));
        // Fields and lists have an edge: on the dark page they would drown.
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, ui_kit::mix(LINE, c::LINE_STRONG, 0.4));
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, ui_kit::mix(c::BG3, BRAND, 0.5));
        v.widgets.open.bg_stroke = v.widgets.hovered.bg_stroke;
    });
}
