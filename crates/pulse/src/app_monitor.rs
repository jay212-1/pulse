//! The monitor page: the overall light with its reasons on top, then a
//! tile per device, grouped by area (or sorted by status or name), with a
//! search, "problems only" and the area chosen in the navigation.

use crate::app::{ago, now_ms, when, App, Sort};
use crate::app_control::Place;
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{self, c, r, ts};
use egui::{pos2, vec2, CornerRadius, Rect, RichText, Sense, Stroke};
use pulse_core::model::{Criticality, Id};
use pulse_core::status::{Ms, Overview};
use pulse_core::{Metric, Status};

/// What a tile shows (read from the monitor in one go).
#[derive(Clone, Debug)]
pub struct Tile {
    pub id: Id,
    pub name: String,
    pub area: String,
    pub address: String,
    pub criticality: Criticality,
    pub enabled: bool,
    pub status: Status,
    pub cause: String,
    pub since: Ms,
    pub last_seen: Option<Ms>,
    pub acked: bool,
    /// The key measurement: "0.4 ms".
    pub metric: Option<String>,
}

pub const TILE_W: f32 = 232.0;
pub const TILE_H: f32 = 78.0;
/// The status block of a tile.
const BLOCK_W: f32 = 46.0;
const GAP: f32 = 10.0;

/// What a light without a reason means.
pub fn calm_text(o: &Overview) -> String {
    let c = o.counts;
    let text = if c.ok + c.warn + c.down + c.unknown == 0 {
        "No devices yet: add them in the inventory."
    } else if !o.acked.is_empty() {
        "No problems apart from the acknowledged ones."
    } else if o.light == Status::Unknown {
        "Waiting for the first results."
    } else if c.unknown > 0 && c.unknown == c.switched {
        return format!(
            "No problems. {} projector{} off on purpose, or warming up.",
            c.unknown,
            if c.unknown == 1 { " is" } else { "s are" }
        );
    } else if c.unknown > 0 {
        // Switched off, or nothing could be asked.
        return format!(
            "No problems. {} device{} not checked.",
            c.unknown,
            if c.unknown == 1 { " is" } else { "s are" }
        );
    } else {
        "Every device answers as expected."
    };
    text.into()
}

impl App {
    /// Tiles of all devices, in inventory order.
    pub fn tiles(&self) -> Vec<Tile> {
        let Some(m) = &self.monitor else {
            return Vec::new();
        };
        let now = now_ms();
        m.with(|s| {
            s.profile
                .devices
                .iter()
                .map(|d| {
                    let st = s.engine.device(d.id);
                    let doing = s.actions.get(&d.id).filter(|a| a.running());
                    let metric = st.and_then(|st| {
                        d.checks
                            .iter()
                            .filter(|c| c.enabled)
                            .filter_map(|c| st.checks.get(&c.id)?.last.as_ref())
                            .find_map(|r| {
                                [Metric::LatencyMs, Metric::ConnectMs]
                                    .into_iter()
                                    .find_map(|k| r.metric(k).map(|v| k.format(v)))
                            })
                    });
                    Tile {
                        id: d.id,
                        name: d.name.clone(),
                        area: d.area.clone(),
                        address: d.address.clone(),
                        criticality: d.criticality,
                        enabled: d.enabled,
                        status: st.map(|x| x.status).unwrap_or_default(),
                        // "waking…" instead of "not reachable".
                        cause: match doing {
                            Some(a) => a.line(now),
                            None => st.map(|x| x.cause.clone()).unwrap_or_default(),
                        },
                        since: st.map(|x| x.since).unwrap_or(0),
                        last_seen: st.and_then(|x| x.last_seen),
                        acked: st.is_some_and(|x| x.ack.is_some()),
                        metric,
                    }
                })
                .collect()
        })
    }

    pub fn overview(&self) -> Option<Overview> {
        self.monitor
            .as_ref()
            .map(|m| m.with(|s| s.overview.clone()))
    }

    pub(crate) fn monitor_page(&mut self, ui: &mut egui::Ui) {
        let Some(o) = self.overview() else {
            ui.label(RichText::new("Monitoring is not running.").color(theme::ERROR));
            return;
        };
        let now = now_ms();
        self.light_header(ui, &o, now);
        ui.add_space(12.0);
        self.tile_filter(ui);
        let projectors = self.group(|_| true).projectors;
        self.confirm_off(ui, Place::Monitor, &projectors);
        ui.add_space(8.0);

        let mut tiles = self.tiles();
        let f = &self.tiles;
        let q = f.text.trim().to_lowercase();
        tiles.retain(|t| {
            (q.is_empty()
                || t.name.to_lowercase().contains(&q)
                || t.address.to_lowercase().contains(&q)
                || t.area.to_lowercase().contains(&q))
                && (!f.problems_only || matches!(t.status, Status::Warn | Status::Down))
                && f.area.as_ref().is_none_or(|a| *a == t.area)
        });
        if tiles.is_empty() {
            let empty = self.profile().is_some_and(|p| p.devices.is_empty());
            if empty {
                look::empty(
                    ui,
                    Icon::Table,
                    "No devices yet",
                    "Pulse watches what is in the inventory of this profile.",
                );
                if ui
                    .add(button(Icon::Plus, "Add devices in the inventory").primary())
                    .clicked()
                {
                    self.page = crate::app::Page::Inventory;
                }
            } else if f.problems_only {
                look::empty(ui, Icon::Check, "No problems", "");
            } else {
                look::empty(
                    ui,
                    Icon::Search,
                    "Nothing matches",
                    "Change the search or show all areas.",
                );
            }
            return;
        }
        let sort = self.tiles.sort;
        let areas: Vec<(String, Status)> =
            o.areas.iter().map(|a| (a.area.clone(), a.light)).collect();
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match sort {
                Sort::Area => {
                    for (area, light) in &areas {
                        let group: Vec<&Tile> = tiles.iter().filter(|t| t.area == *area).collect();
                        if group.is_empty() {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                            theme::status_symbol(ui.painter(), r, *light);
                            ui.label(
                                RichText::new(if area.trim().is_empty() {
                                    "(no area)"
                                } else {
                                    area
                                })
                                .color(c::TEXT_STRONG),
                            );
                            ui.label(
                                RichText::new(light.label())
                                    .size(crate::ui_kit::ts::META)
                                    .color(theme::status_color(*light)),
                            );
                            self.area_actions(ui, area);
                        });
                        ui.add_space(4.0);
                        if let Some(id) = self.tile_grid(ui, &group, now) {
                            clicked = Some(id);
                        }
                        ui.add_space(14.0);
                    }
                }
                Sort::Status | Sort::Name => {
                    let mut list: Vec<&Tile> = tiles.iter().collect();
                    if sort == Sort::Status {
                        list.sort_by(|a, b| {
                            b.status
                                .rank()
                                .cmp(&a.status.rank())
                                .then(a.criticality.cmp(&b.criticality))
                                .then(a.since.cmp(&b.since))
                        });
                    } else {
                        list.sort_by_key(|t| t.name.to_lowercase());
                    }
                    if let Some(id) = self.tile_grid(ui, &list, now) {
                        clicked = Some(id);
                    }
                }
            });
        if let Some(id) = clicked {
            self.selected = if self.selected == Some(id) {
                None
            } else {
                Some(id)
            };
            self.ack_note.clear();
        }
    }

    /// The overall light: a filled block with the symbol, beside it the word,
    /// the reasons and the counts.
    fn light_header(&mut self, ui: &mut egui::Ui, o: &Overview, now: Ms) {
        const BLOCK: f32 = 112.0;
        let headline = o.reasons.first().map(|r| r.text(&when(now, r.since)));
        let mut lines: Vec<String> = o
            .reasons
            .iter()
            .skip(1)
            .take(if o.reasons.len() > 3 { 1 } else { 2 })
            .map(|r| r.text(&when(now, r.since)))
            .collect();
        let more = o.reasons.len().saturating_sub(1 + lines.len());
        if more > 0 {
            lines.push(format!("and {more} more"));
        }
        if !o.acked.is_empty() && lines.len() < 2 {
            let names: Vec<_> = o.acked.iter().map(|r| r.name.as_str()).collect();
            lines.push(format!("Acknowledged (not counted): {}", names.join(", ")));
        }
        let what = headline.clone().unwrap_or_else(|| calm_text(o));
        light_frame(ui, o.light, BLOCK, |ui| {
            ui.horizontal_top(|ui| {
                // Beside an open detail panel in a small window: the words first.
                let counts = ui.available_width() > 360.0;
                let text_w = ui.available_width() - if counts { 112.0 } else { 0.0 };
                ui.allocate_ui_with_layout(
                    vec2(text_w, BLOCK),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(text_w);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add_space(8.0);
                        ui_kit::line(
                            ui,
                            RichText::new(theme::light_title(o.light))
                                .size(30.0)
                                .color(theme::status_color(o.light)),
                        );
                        ui_kit::line(
                            ui,
                            RichText::new(&what).size(ts::TITLE).color(c::TEXT_STRONG),
                        );
                        for l in &lines {
                            ui_kit::line(ui, ui_kit::meta(l));
                        }
                    },
                );
                if !counts {
                    return;
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.spacing_mut().interact_size.y = 18.0;
                    ui.add_space(14.0);
                    let n = o.counts;
                    for (n, s) in [
                        (n.ok, Status::Ok),
                        (n.warn, Status::Warn),
                        (n.down, Status::Down),
                        (n.unknown, Status::Unknown),
                    ] {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            theme::status_symbol(ui.painter(), r, s);
                            ui.label(ui_kit::meta(format!("{n} {}", s.label())).color(if n > 0 {
                                theme::TEXT
                            } else {
                                c::TEXT3
                            }));
                        });
                    }
                });
            });
        })
        .widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Image,
                true,
                format!(
                    "Overall: {}{}",
                    o.light.label(),
                    headline
                        .as_ref()
                        .map(|h| format!(" – {h}"))
                        .unwrap_or_default()
                ),
            )
        });
    }

    fn tile_filter(&mut self, ui: &mut egui::Ui) {
        // Beside an open detail panel in a small window: symbols only.
        let group = self.group(|_| true);
        let wake = !group.wakeable.is_empty();
        let small = ui.available_width() < if wake { 740.0 } else { 600.0 };
        let named = |icon, name: &str| {
            if small {
                icon_only(icon, name)
            } else {
                button(icon, name)
            }
        };
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.tiles.text)
                    .hint_text(if small {
                        "Search"
                    } else {
                        "Search name, address, area"
                    })
                    .desired_width(if small { 90.0 } else { 200.0 }),
            );
            let only = self.tiles.problems_only;
            if ui
                .add(named(Icon::Warning, "Problems only").selected(only).small())
                .clicked()
            {
                self.tiles.problems_only = !only;
            }
            egui::ComboBox::from_id_salt("tile_sort")
                .selected_text(self.tiles.sort.label())
                .show_ui(ui, |ui| {
                    for s in Sort::ALL {
                        ui.selectable_value(&mut self.tiles.sort, s, s.label());
                    }
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(named(Icon::Refresh, "Check all now").small())
                    .clicked()
                {
                    if let Some(m) = &self.monitor {
                        m.check_now(None);
                    }
                }
                self.wake_all_button(ui, &group, small);
                if let Some(a) = self.tiles.area.clone() {
                    if ui
                        .add(named(Icon::Close, &a).quiet().small())
                        .on_hover_text(format!("Only {a}: show all areas"))
                        .clicked()
                    {
                        self.tiles.area = None;
                    }
                }
            });
        });
    }

    /// Tiles in rows; returns the clicked one.
    fn tile_grid(&self, ui: &mut egui::Ui, tiles: &[&Tile], now: Ms) -> Option<Id> {
        let w = ui.available_width();
        let cols = ((w + GAP) / (TILE_W + GAP)).floor().max(1.0) as usize;
        let tw = ((w + GAP) / cols as f32 - GAP).max(TILE_W * 0.8);
        let mut clicked = None;
        for row in tiles.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for t in row {
                    if tile(ui, t, tw, self.selected == Some(t.id), now).clicked() {
                        clicked = Some(t.id);
                    }
                }
            });
            ui.add_space(GAP - ui.spacing().item_spacing.y);
        }
        clicked
    }
}

/// A light in its frame: the filled status block on the left, `add` beside it. The response is
/// the block's.
pub(crate) fn light_frame(
    ui: &mut egui::Ui,
    light: Status,
    block: f32,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), block), Sense::hover());
    let color = theme::status_color(light);
    let left = Rect::from_min_size(rect.min, vec2(block, block));
    let corner = CornerRadius::same(r::M);
    ui.painter().rect(
        rect,
        corner,
        c::dim(color),
        Stroke::new(2.0, ui_kit::mix(c::BG1, color, 0.6)),
        egui::StrokeKind::Inside,
    );
    let corner = CornerRadius {
        ne: 0,
        se: 0,
        ..corner
    };
    theme::status_block(ui.painter(), left, corner, light, true, block * 0.58);
    let inner = Rect::from_min_max(
        pos2(left.right() + 18.0, rect.top()),
        pos2(rect.right() - 12.0, rect.bottom()),
    );
    // A child of its own: what it holds must not move what comes below.
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("light_text").max_rect(inner));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    add(&mut child);
    ui.interact(left, ui.scope_id().with("light_block"), Sense::hover())
}

/// One device tile, built like the buttons: a block with the status on the
/// left (filled for a problem, a tint when all is well), beside it name,
/// address, key value, and "seen …" or "since …".
fn tile(ui: &mut egui::Ui, t: &Tile, w: f32, selected: bool, now: Ms) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, TILE_H), Sense::click());
    let label = format!(
        "Device {}: {}{}",
        t.name,
        t.status.label(),
        if t.acked { " (acknowledged)" } else { "" }
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let color = theme::status_color(t.status);
    let problem = matches!(t.status, Status::Down | Status::Warn) && !t.acked;
    let hot = resp.hovered() || resp.has_focus();
    let fill = match (selected, hot, problem) {
        (true, _, _) => theme::SELECT,
        (_, true, _) => theme::HOVER,
        (_, _, true) => c::dim(color),
        _ => theme::CARD,
    };
    let stroke = if selected {
        Stroke::new(2.0, theme::ACCENT)
    } else if problem {
        Stroke::new(1.0, ui_kit::mix(c::BG1, color, 0.6))
    } else {
        Stroke::new(1.0, theme::LINE)
    };
    let corner = CornerRadius::same(r::M);
    p.rect_filled(rect, corner, fill);
    let block = Rect::from_min_size(rect.min, vec2(BLOCK_W, rect.height()));
    let left = CornerRadius {
        ne: 0,
        se: 0,
        ..corner
    };
    theme::status_block(p, block, left, t.status, problem, 24.0);
    p.rect_stroke(rect, corner, stroke, egui::StrokeKind::Inside);

    let x = block.right() + 11.0;
    let right = rect.right() - 10.0;
    let small = |text: &str, color| look::cut(p, text, ts::META, color, (right - x) * 0.6);
    // First line: the name, and what is special about the device.
    let mut name_right = right;
    let tag = match (t.acked, t.enabled, t.criticality) {
        (_, false, _) => Some(("Not checked", theme::MUTED)),
        (true, ..) => Some(("Acknowledged", theme::MUTED)),
        (_, _, Criticality::Critical) => Some(("Critical", theme::TEXT)),
        (_, _, Criticality::Optional) => Some(("Optional", theme::MUTED)),
        _ => None,
    };
    if let Some((tag, ink)) = tag {
        let g = small(tag, ink);
        name_right -= g.size().x + 8.0;
        p.galley(pos2(right - g.size().x, rect.top() + 12.0), g, ink);
    }
    let ink = if t.enabled {
        c::TEXT_STRONG
    } else {
        theme::MUTED
    };
    let name = if t.name.trim().is_empty() {
        "(no name)"
    } else {
        &t.name
    };
    let g = look::cut(p, name, 15.0, ink, name_right - x);
    p.galley(pos2(x, rect.top() + 9.0), g, ink);
    // Second line: the value, or why it is not OK; when.
    let at = match t.status {
        Status::Down | Status::Warn => format!("since {}", when(now, t.since)),
        _ => t
            .last_seen
            .map(|s| format!("seen {}", ago(now, s)))
            .unwrap_or_default(),
    };
    let g = small(&at, theme::MUTED);
    let value_right = right - g.size().x - 8.0;
    p.galley(
        pos2(right - g.size().x, rect.bottom() - 23.0),
        g,
        theme::MUTED,
    );
    let (value, ink) = match t.status {
        Status::Ok => (t.metric.clone().unwrap_or_default(), theme::TEXT),
        Status::Unknown => (t.cause.clone(), theme::MUTED),
        _ => (t.cause.clone(), color),
    };
    let g = look::cut(p, &value, ts::BODY, ink, value_right - x);
    p.galley(pos2(x, rect.bottom() - 26.0), g, ink);
    let address = if t.address.is_empty() {
        "no address"
    } else {
        &t.address
    };
    let mut job = egui::text::LayoutJob::simple_singleline(
        address.to_string(),
        egui::FontId::monospace(12.0),
        theme::MUTED,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(right - x);
    p.galley(pos2(x, rect.top() + 31.0), p.layout_job(job), theme::MUTED);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
