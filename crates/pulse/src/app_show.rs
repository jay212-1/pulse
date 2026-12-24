//! Show mode: a calm view during the show. The overall light large, only
//! the devices with a problem as big tiles (the unacknowledged ones blink
//! slowly), everything else as one quiet line per area. No dialogs, an
//! optional alert sound (off by default). And the traffic light as a window
//! of its own for a second monitor.

use crate::app::{now_ms, when, App};
use crate::app_monitor::{calm_text, light_frame, Tile};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{self, c, r, ts};
use egui::{pos2, vec2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke};
use pulse_core::status::{Ms, Overview};
use pulse_core::{Id, Status};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct ShowState {
    /// The light window is open.
    pub light_window: bool,
    /// What the light was last frame (for the alert sound).
    pub last_light: Option<Status>,
    pub last_problems: BTreeSet<Id>,
}

/// Unacknowledged devices that colour the light.
fn problems(o: &Overview) -> BTreeSet<Id> {
    o.reasons.iter().map(|r| r.device).collect()
}

/// Slow blink: 0.35 ..= 1.0 and back in two seconds.
fn blink(ui: &egui::Ui) -> f32 {
    let t = ui.input(|i| i.time) as f32;
    0.675 + 0.325 * (t * std::f32::consts::PI).cos()
}

/// The overall light filling `ui`, built like a tile: a block filled with
/// the status colour and its symbol, beside it (below it in a high window)
/// the word and the first reasons.
pub fn big_light(ui: &mut egui::Ui, o: Option<&Overview>, title: &str) {
    let rect = ui.max_rect();
    let light = o.map(|o| o.light).unwrap_or(Status::Unknown);
    let color = theme::status_color(light);
    let now = now_ms();
    let p = ui.painter();
    p.rect_filled(rect, 0.0, c::dim(color));
    let wide = rect.width() > rect.height() * 1.15;
    let (block, text) = if wide {
        let w = (rect.width() * 0.42).min(rect.height());
        rect.split_left_right_at_x(rect.left() + w)
    } else {
        rect.split_top_bottom_at_y(rect.top() + rect.height() * 0.5)
    };
    let size = block.width().min(block.height()) * 0.62;
    theme::status_block(p, block, CornerRadius::ZERO, light, true, size);

    let pad = (text.width() * 0.07).clamp(14.0, 60.0);
    let text = text.shrink2(vec2(pad, pad * 0.5));
    // The word as large as it fits.
    let word = theme::light_word(light);
    let probe = p.layout_no_wrap(word.into(), FontId::proportional(100.0), color);
    let word_size = (text.width() / probe.size().x * 100.0)
        .min(text.height() * 0.42)
        .clamp(22.0, 260.0);
    let mut galleys = vec![p.layout_no_wrap(word.into(), FontId::proportional(word_size), color)];
    let lines: Vec<String> = match o {
        Some(o) if !o.reasons.is_empty() => o
            .reasons
            .iter()
            .take(3)
            .map(|r| r.text(&when(now, r.since)))
            .collect(),
        Some(o) => vec![calm_text(o)],
        None => vec!["No profile is open.".into()],
    };
    let line_size = (text.height() * 0.06).clamp(15.0, 34.0);
    let more = o.map_or(0, |o| o.reasons.len().saturating_sub(3));
    for l in lines {
        galleys.push(p.layout(
            l,
            FontId::proportional(line_size),
            c::TEXT_STRONG,
            text.width(),
        ));
    }
    if more > 0 {
        galleys.push(p.layout_no_wrap(
            format!("and {more} more"),
            FontId::proportional(line_size),
            theme::MUTED,
        ));
    }
    // What does not fit in height is left out, the word never.
    let gap = line_size * 0.4;
    let foot = 24.0;
    let mut height = 0.0;
    let mut shown = 0;
    for g in &galleys {
        if shown > 0 && height + g.size().y + gap > text.height() - foot {
            break;
        }
        height += g.size().y + gap;
        shown += 1;
    }
    let mut y = text.top() + (text.height() - foot - height).max(0.0) / 2.0;
    for g in galleys.into_iter().take(shown) {
        let h = g.size().y;
        p.galley(pos2(text.left(), y), g, color);
        y += h + gap;
    }
    let g = look::cut(
        p,
        &format!("Pulse · {title}"),
        13.0,
        theme::MUTED,
        text.width(),
    );
    p.galley(
        pos2(text.left(), rect.bottom() - 10.0 - g.size().y),
        g,
        theme::MUTED,
    );
    let r = ui.allocate_rect(rect, Sense::hover());
    r.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            true,
            format!("Light window: {}", light.label()),
        )
    });
}

impl App {
    /// Sound when the light gets worse or a new device has a problem
    /// (show mode, only when switched on). Called every frame.
    pub(crate) fn show_alerts(&mut self) {
        let Some(o) = self.overview() else {
            self.show.last_light = None;
            self.show.last_problems.clear();
            return;
        };
        let now = problems(&o);
        let worse = self
            .show
            .last_light
            .is_some_and(|l| o.light.rank() > l.rank());
        let new = now.iter().any(|id| !self.show.last_problems.contains(id));
        let first = self.show.last_light.is_none();
        if !first && (worse || new) && self.mode == crate::app::Mode::Show && self.settings.sound {
            crate::platform::alert();
        }
        self.show.last_light = Some(o.light);
        self.show.last_problems = now;
    }

    /// The light window on its own viewport (or an inner window where viewports are embedded).
    pub(crate) fn light_window(&mut self, ctx: &egui::Context) {
        if !self.show.light_window {
            return;
        }
        let o = self.overview();
        let title = self.doc.as_ref().map(|d| d.title()).unwrap_or_default();
        let mut close = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("pulse_light"),
            egui::ViewportBuilder::default()
                .with_title(format!("Pulse light · {title}"))
                .with_inner_size([900.0, 600.0])
                .with_min_inner_size([320.0, 220.0]),
            |ui, class| {
                if class == egui::ViewportClass::EmbeddedWindow {
                    ui.set_min_size(vec2(520.0, 360.0));
                }
                big_light(ui, o.as_ref(), &title);
                if ui.input(|i| i.viewport().close_requested()) {
                    close = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::F11) || i.key_pressed(egui::Key::F)) {
                    let full = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
                }
            },
        );
        if close {
            self.show.light_window = false;
        }
        if self.show.light_window {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    pub(crate) fn show_page(&mut self, ui: &mut egui::Ui) {
        let Some(o) = self.overview() else { return };
        let now = now_ms();
        let tiles = self.tiles();
        // The light, large.
        let narrow = ui.available_width() < 620.0;
        let block = if narrow { 124.0 } else { 156.0 };
        let light = light_frame(ui, o.light, block, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    ui.add_space(12.0);
                    let sound = self.settings.sound;
                    let text = "Sound on new problems";
                    let b = if narrow {
                        icon_only(Icon::Sound, text)
                    } else {
                        button(Icon::Sound, text)
                    };
                    if ui
                        .add(b.selected(sound).small())
                        .on_hover_text("A short alert sound when the light gets worse or a device gets a problem. Off by default.")
                        .clicked()
                    {
                        self.settings.sound = !sound;
                        self.settings.save();
                    }
            });
        });
        light.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Image,
                true,
                format!("Show: {}", o.light.label()),
            )
        });
        // Word and reason over the whole width beside the block.
        let text = Rect::from_min_max(
            pos2(light.rect.right() + 22.0, light.rect.top()),
            pos2(ui.max_rect().right() - 16.0, light.rect.bottom()),
        );
        {
            let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("show_text").max_rect(text));
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(block * 0.24);
            ui.label(
                RichText::new(theme::light_word(o.light))
                    .size(if narrow { 40.0 } else { 56.0 })
                    .color(theme::status_color(o.light)),
            );
            let (line, ink) = match o.reasons.first() {
                Some(r) => (r.text(&when(now, r.since)), c::TEXT_STRONG),
                None => (calm_text(&o), theme::TEXT),
            };
            ui_kit::line(
                ui,
                RichText::new(line)
                    .size(if narrow { 17.0 } else { 20.0 })
                    .color(ink),
            );
        }
        ui.add_space(12.0);

        egui::ScrollArea::vertical()
            .id_salt("show_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| self.show_body(ui, &o, &tiles, now));
    }

    fn show_body(&mut self, ui: &mut egui::Ui, o: &Overview, tiles: &[Tile], now: Ms) {
        // The problems, large.
        let mut bad: Vec<_> = tiles
            .iter()
            .filter(|t| t.enabled && matches!(t.status, Status::Warn | Status::Down))
            .collect();
        bad.sort_by(|a, b| {
            a.acked
                .cmp(&b.acked)
                .then(b.status.rank().cmp(&a.status.rank()))
                .then(a.since.cmp(&b.since))
        });
        let mut click = None;
        if !bad.is_empty() {
            let pulse = blink(ui);
            const GAP: f32 = 12.0;
            let room = ui.available_width();
            let cols = ((room + GAP) / (340.0 + GAP)).floor().max(1.0);
            let w = ((room + GAP) / cols - GAP).floor();
            for row in bad.chunks(cols as usize) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for t in row {
                        if show_tile(ui, t, w, if t.acked { 1.0 } else { pulse }, now).clicked() {
                            click = Some(t.id);
                        }
                    }
                });
                ui.add_space(GAP - ui.spacing().item_spacing.y);
            }
            if bad.iter().any(|t| !t.acked) {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
            ui.add_space(12.0);
        }
        if let Some(id) = click {
            self.selected = if self.selected == Some(id) {
                None
            } else {
                Some(id)
            };
            self.ack_note.clear();
        }

        // Everything else, quietly.
        look::group(ui, "Areas");
        ui.add_space(4.0);
        let cols = (ui.available_width() / 230.0).floor().max(1.0) as usize;
        for row in o.areas.chunks(cols) {
            ui.horizontal(|ui| {
                for a in row {
                    ui.allocate_ui_with_layout(
                        vec2(220.0, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(220.0);
                            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                            theme::status_symbol(ui.painter(), r, a.light);
                            let (mut ok, mut all) = (0, 0);
                            for t in tiles.iter().filter(|t| t.area == a.area && t.enabled) {
                                all += 1;
                                ok += usize::from(t.status == Status::Ok);
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(14.0);
                                    ui.label(ui_kit::meta(format!("{ok} of {all} OK")));
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui_kit::line(
                                                ui,
                                                RichText::new(if a.area.trim().is_empty() {
                                                    "(no area)"
                                                } else {
                                                    &a.area
                                                })
                                                .size(16.0)
                                                .color(c::TEXT_STRONG),
                                            );
                                        },
                                    );
                                },
                            );
                        },
                    );
                }
            });
        }
    }
}

/// A big tile for a device with a problem; `alpha` makes its block blink.
fn show_tile(ui: &mut egui::Ui, t: &Tile, w: f32, alpha: f32, now: Ms) -> egui::Response {
    const H: f32 = 98.0;
    const BLOCK: f32 = 78.0;
    let color = theme::status_color(t.status);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            format!(
                "Problem {}: {}{}",
                t.name,
                t.status.label(),
                if t.acked { " (acknowledged)" } else { "" }
            ),
        )
    });
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let corner = CornerRadius::same(r::M);
    let left = CornerRadius {
        ne: 0,
        se: 0,
        ..corner
    };
    let hot = resp.hovered() || resp.has_focus();
    let block = Rect::from_min_size(rect.min, vec2(BLOCK, H));
    let sym = Rect::from_center_size(block.center(), vec2(44.0, 44.0));
    let (fill, line): (Color32, Color32) = if t.acked {
        (theme::CARD, theme::LINE)
    } else {
        (
            c::dim(color),
            ui_kit::mix(c::BG1, color, 0.35 + 0.5 * alpha),
        )
    };
    p.rect_filled(rect, corner, if hot { theme::HOVER } else { fill });
    if t.acked {
        theme::status_block(p, block, left, t.status, false, 44.0);
    } else {
        // Blinks slowly between the full colour and a darker one; the symbol stays.
        p.rect_filled(block, left, ui_kit::mix(c::BG1, color, 0.55 + 0.45 * alpha));
        theme::status_symbol_in(p, sym, t.status, c::INK, color);
    }
    p.rect_stroke(
        rect,
        corner,
        Stroke::new(if t.acked { 1.0 } else { 2.0 }, line),
        egui::StrokeKind::Inside,
    );
    let x = block.right() + 14.0;
    let room = rect.right() - 10.0 - x;
    let cause = if t.cause.is_empty() {
        t.status.label()
    } else {
        &t.cause
    };
    let mut meta = vec![format!("since {}", when(now, t.since))];
    if !t.area.trim().is_empty() {
        meta.insert(0, t.area.clone());
    }
    if t.acked {
        meta.push("acknowledged".into());
    }
    for (y, text, size, ink) in [
        (12.0, t.name.as_str(), 21.0, c::TEXT_STRONG),
        (42.0, cause, 16.0, color),
        (68.0, meta.join(" · ").as_str(), ts::META, theme::MUTED),
    ] {
        let g = look::cut(p, text, size, ink, room);
        p.galley(pos2(x, rect.top() + y), g, ink);
    }
    resp.on_hover_text(format!("{}: {cause}", t.name))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}
