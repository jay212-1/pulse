//! The detail panel of a device: its status and why, acknowledging,
//! "check now", every check with its depth, message and measurements, the
//! raw data of the last run and the device's latest events.

use crate::app::{ago, now_ms, when, App, Page};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{self, c, r, ts};
use egui::{vec2, RichText, Sense};
use pulse_core::events::EventKind;
use pulse_core::model::{Check, Device};
use pulse_core::status::{CheckState, DeviceState};
use pulse_core::Status;

impl App {
    pub(crate) fn detail(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selected else { return };
        let Some(m) = &self.monitor else { return };
        let data: Option<(Device, DeviceState, Vec<pulse_core::Event>)> = m.with(|s| {
            let d = s.profile.device(id)?.clone();
            let st = s.engine.device(id)?.clone();
            let ev: Vec<_> = s
                .log
                .iter()
                .rev()
                .filter(|e| e.device == id)
                .take(8)
                .cloned()
                .collect();
            Some((d, st, ev))
        });
        let Some((d, st, events)) = data else { return };
        let now = now_ms();

        let line = vec2(ui.available_width(), 30.0);
        let row = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(line, row, |ui| {
            if ui
                .add(icon_only(Icon::Close, "Close").quiet().small())
                .clicked()
            {
                self.selected = None;
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui_kit::line(
                    ui,
                    RichText::new(&d.name)
                        .size(ts::HEADING)
                        .color(c::TEXT_STRONG),
                );
            });
        });
        let mut about = vec![d.kind.label().to_string()];
        if !d.area.trim().is_empty() {
            about.push(d.area.clone());
        }
        about.push(d.criticality.label().to_string());
        about.push(if d.address.is_empty() {
            "no address".into()
        } else {
            d.address.clone()
        });
        ui.label(RichText::new(about.join(" · ")).color(theme::MUTED));
        ui.add_space(8.0);

        // Status, why and since when: the tile's block, larger.
        let color = theme::status_color(st.status);
        let loud = st.ack.is_none();
        let frame = egui::Frame::new()
            .fill(c::dim(color))
            .stroke(egui::Stroke::new(1.0, ui_kit::mix(c::BG1, color, 0.6)))
            .corner_radius(r::M)
            .inner_margin(egui::Margin {
                left: 64,
                right: 12,
                top: 8,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(st.status.label())
                        .size(ts::TITLE)
                        .color(color),
                );
                if !st.cause.is_empty() {
                    ui.label(&st.cause);
                }
                ui.label(ui_kit::meta(format!(
                    "since {} ({})",
                    when(now, st.since),
                    ago(now, st.since)
                )));
                ui.label(ui_kit::meta(match st.last_seen {
                    Some(t) => format!("Last answer {}", ago(now, t)),
                    None => "No answer yet".into(),
                }));
                if st.flapping {
                    ui.label(
                        ui_kit::meta("Flapping: changes often between good and bad.")
                            .color(theme::WARN),
                    );
                }
            });
        let rect = frame.response.rect;
        theme::status_block(
            ui.painter(),
            egui::Rect::from_min_size(rect.min, vec2(52.0, rect.height())),
            egui::CornerRadius {
                ne: 0,
                se: 0,
                ..egui::CornerRadius::same(r::M)
            },
            st.status,
            loud,
            28.0,
        );
        ui.add_space(8.0);

        // Acknowledge.
        match &st.ack {
            Some(a) => {
                ui.label(
                    RichText::new(format!(
                        "Acknowledged at {}{}",
                        when(now, a.at),
                        if a.note.is_empty() {
                            String::new()
                        } else {
                            format!(": {}", a.note)
                        }
                    ))
                    .color(theme::MUTED),
                );
                ui.label(
                    RichText::new("Still shown, but no longer colours the light. Ends by itself when the device is OK again.")
                        .small()
                        .color(theme::MUTED),
                );
                if ui
                    .add(button(Icon::Close, "Remove acknowledgement").small())
                    .clicked()
                {
                    if let Some(m) = &self.monitor {
                        m.unack(id);
                    }
                }
            }
            None if matches!(st.status, Status::Warn | Status::Down | Status::Unknown) => {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ack_note)
                            .hint_text("Why, e.g. off on purpose")
                            .desired_width((ui.available_width() - 136.0).min(190.0)),
                    );
                    if ui
                        .add(button(Icon::Flag, "Acknowledge").small())
                        .on_hover_text(
                            "A known problem: it stays visible but no longer colours the light",
                        )
                        .clicked()
                    {
                        if let Some(m) = &self.monitor {
                            m.ack(id, self.ack_note.trim());
                        }
                        self.ack_note.clear();
                    }
                });
            }
            None => {}
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add(button(Icon::Refresh, "Check now")).clicked() {
                if let Some(m) = &self.monitor {
                    m.check_now(Some(id));
                }
            }
            if ui.add(button(Icon::Edit, "Edit device")).clicked() {
                self.mode = crate::app::Mode::Check;
                self.page = Page::Inventory;
                self.inventory.select_only(id);
            }
        });
        self.player_panel(ui, &d, &st);
        self.projector_panel(ui, &d, &st);
        self.wake_panel(ui, &d, &st);
        ui.add_space(10.0);

        look::group(ui, "Checks");
        for c in d.checks.iter() {
            check_card(ui, c, st.checks.get(&c.id), now);
        }
        if d.checks.is_empty() {
            ui.label(RichText::new("No checks: add one in the inventory.").color(theme::MUTED));
        }

        if !events.is_empty() {
            ui.add_space(10.0);
            look::group(ui, "Latest events");
            for e in &events {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(when(now, e.at))
                            .monospace()
                            .small()
                            .color(theme::MUTED),
                    );
                    if let EventKind::Status { to, .. } = e.kind {
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        theme::status_symbol(ui.painter(), r, to);
                    }
                    ui.label(RichText::new(e.kind.label()).small());
                    if !e.cause.is_empty() {
                        ui.label(RichText::new(&e.cause).small().color(theme::MUTED));
                    }
                });
            }
        }
        if !d.notes.is_empty() {
            ui.add_space(10.0);
            look::group(ui, "Notes");
            ui.label(&d.notes);
        }
    }
}

/// One check: status, depth (what a pass proves), message, values, raw data.
fn check_card(ui: &mut egui::Ui, k: &Check, st: Option<&CheckState>, now: u64) {
    let status = if k.enabled {
        st.map(|s| s.status).unwrap_or_default()
    } else {
        Status::Unknown
    };
    ui_kit::card()
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                theme::status_symbol(ui.painter(), r, status);
                ui.label(RichText::new(k.kind.label()).strong());
                if k.critical {
                    ui.label(RichText::new("critical").small().color(theme::MUTED))
                        .on_hover_text("Down here means the device is down");
                }
                if !k.enabled {
                    ui.label(RichText::new("off").small().color(theme::MUTED));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("every {:.1} s", k.interval()))
                            .small()
                            .color(theme::MUTED),
                    );
                });
            });
            let Some(r) = st.and_then(|s| s.last.as_ref()) else {
                ui.label(RichText::new("Not run yet").small().color(theme::MUTED));
                return;
            };
            ui.label(&r.message);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("Checks: {}", r.depth.label()))
                        .small()
                        .color(theme::ACCENT),
                )
                .on_hover_text(r.depth.meaning());
                if !r.via.is_empty() {
                    ui.label(
                        RichText::new(format!("via {}", r.via))
                            .small()
                            .color(theme::MUTED),
                    );
                }
                if let Some(at) = st.and_then(|s| s.last_at) {
                    ui.label(RichText::new(ago(now, at)).small().color(theme::MUTED));
                }
            });
            if !r.metrics.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (m, v) in &r.metrics {
                        ui.label(
                            RichText::new(format!("{} {}", m.label(), m.format(*v)))
                                .monospace()
                                .small(),
                        );
                    }
                });
            }
            if !r.raw.is_empty() {
                egui::CollapsingHeader::new(RichText::new("Raw data").small().color(theme::MUTED))
                    .id_salt(("raw", k.id))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&r.raw).monospace().small());
                    });
            }
        });
    ui.add_space(4.0);
}
