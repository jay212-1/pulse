//! Colours and visual style, the same as the other Showtime Suite tools:
//! dark, with the same meaning colours everywhere (green = good, blue =
//! active/selected, yellow = attention, red = error). The traffic light
//! uses exactly these; every status also has its own symbol and word, so
//! colour is never the only sign.

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Rect, Shape, Stroke};
use pulse_core::Status;

use crate::ui_kit::{self, c};

// The suite's tokens under the names Pulse uses (see `ui_kit`).
pub const BG: Color32 = c::BG0;
pub const PANEL: Color32 = c::BG1;
pub const CARD: Color32 = c::BG2;
pub const LINE: Color32 = c::LINE;
pub const TEXT: Color32 = c::TEXT;
pub const MUTED: Color32 = c::TEXT2;
pub const OK: Color32 = c::OK;
pub const ACCENT: Color32 = c::ACTIVE;
pub const WARN: Color32 = c::WARN;
pub const ERROR: Color32 = c::ERROR;
/// Grey of unknown / not checked.
pub const GREY: Color32 = c::OFF;
/// Pulse's own colour (launcher tile, icon, active mode).
pub const BRAND: Color32 = Color32::from_rgb(45, 212, 191);
/// Ink on the brand colour.
pub const ON_BRAND: Color32 = Color32::from_rgb(3, 28, 24);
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
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0;
    let color = status_color(s);
    let w = (rad * 0.22).max(1.5);
    match s {
        Status::Ok => {
            p.circle_filled(c, rad, color);
            let ink = Stroke::new(w, BG);
            p.add(Shape::line(
                vec![
                    c + vec2(-0.45, 0.02) * rad,
                    c + vec2(-0.12, 0.35) * rad,
                    c + vec2(0.48, -0.32) * rad,
                ],
                ink,
            ));
        }
        Status::Warn => {
            let pts = vec![
                c + vec2(0.0, -1.0) * rad,
                c + vec2(1.0, 0.8) * rad,
                c + vec2(-1.0, 0.8) * rad,
            ];
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
            let ink = Stroke::new(w, BG);
            p.line_segment([c + vec2(0.0, -0.45) * rad, c + vec2(0.0, 0.22) * rad], ink);
            p.circle_filled(c + vec2(0.0, 0.5) * rad, w * 0.6, BG);
        }
        Status::Down => {
            let sq = Rect::from_center_size(c, vec2(rad * 1.8, rad * 1.8));
            p.rect_filled(sq, CornerRadius::same((rad * 0.3) as u8), color);
            let ink = Stroke::new(w, BG);
            let k = rad * 0.45;
            p.line_segment([c + vec2(-k, -k), c + vec2(k, k)], ink);
            p.line_segment([c + vec2(-k, k), c + vec2(k, -k)], ink);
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

pub fn apply(ctx: &egui::Context) {
    ui_kit::apply(
        ctx,
        ui_kit::Brand {
            color: BRAND,
            on: ON_BRAND,
        },
    );
}
