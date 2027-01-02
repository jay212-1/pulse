//! The event log: every status change and acknowledgement, newest first,
//! with a search, status and area filters, and a CSV export.

use crate::app::{date_time, now_ms, when, App, Page};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use crate::ui_kit::{self, ts};
use egui::{vec2, RichText, Sense};
use pulse_core::events::{EventKind, EventLog};
use pulse_core::Status;
use std::path::Path;

impl App {
    /// The filtered events as CSV.
    pub fn log_csv(&self) -> String {
        let Some(m) = &self.monitor else {
            return String::new();
        };
        let f = self.log_filter.clone();
        m.with(|s| EventLog::to_csv(s.log.filtered(&f), date_time))
    }

    /// Write the filtered events to `path`.
    pub fn export_log(&mut self, path: &Path) -> bool {
        let csv = self.log_csv();
        match pulse_core::profile::atomic_write(path, csv.as_bytes()) {
            Ok(()) => {
                self.say(format!("Exported {}", path.display()), theme::OK);
                true
            }
            Err(e) => {
                self.say(format!("Could not export: {e}"), theme::ERROR);
                false
            }
        }
    }

    pub(crate) fn log_page(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.monitor else { return };
        let f = self.log_filter.clone();
        let (events, total, areas) = m.with(|s| {
            let ev: Vec<_> = s.log.filtered(&f).rev().cloned().collect();
            (ev, s.log.len(), s.profile.areas())
        });
        look::page(
            ui,
            Page::Log.icon(),
            "Event log",
            &format!("{} of {total}", events.len()),
        );
        look::flow(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.log_filter.text)
                    .hint_text("Search device, area, cause")
                    .desired_width(170.0),
            );
            for s in [Status::Down, Status::Warn, Status::Ok, Status::Unknown] {
                let on = self.log_filter.to.contains(&s);
                if status_filter(ui, s, on)
                    .on_hover_text(format!("Only changes to {}", s.label()))
                    .clicked()
                {
                    if on {
                        self.log_filter.to.retain(|x| *x != s);
                    } else {
                        self.log_filter.to.push(s);
                    }
                }
            }
            egui::ComboBox::from_id_salt("log_area")
                .selected_text(
                    self.log_filter
                        .area
                        .clone()
                        .unwrap_or_else(|| "All areas".into()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.log_filter.area, None, "All areas");
                    for a in &areas {
                        ui.selectable_value(&mut self.log_filter.area, Some(a.clone()), a);
                    }
                });
            let export = |ui: &mut egui::Ui| {
                ui.add_enabled(
                    !events.is_empty(),
                    button(Icon::Export, "Export CSV…").small(),
                )
                .on_hover_text("The events shown, as a spreadsheet file")
                .clicked()
            };
            // At the right end, or in the next line where there is no room for it.
            let clicked = if ui.available_size_before_wrap().x > 140.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), export)
                    .inner
            } else {
                export(ui)
            };
            if clicked && self.dialogs {
                let name = format!(
                    "Pulse events {}.csv",
                    date_time(crate::app::now_ms()).replace(':', "-")
                );
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("CSV", &["csv"])
                    .set_file_name(name)
                    .save_file()
                {
                    self.export_log(&p);
                }
            }
        });
        ui.add_space(8.0);
        if events.is_empty() {
            if total == 0 {
                look::empty(
                    ui,
                    Page::Log.icon(),
                    "No events yet",
                    "Status changes and acknowledgements appear here.",
                );
            } else {
                look::empty(
                    ui,
                    Icon::Search,
                    "Nothing matches",
                    "Change the search or the filters.",
                );
            }
            return;
        }
        let row_h = 26.0;
        let now = now_ms();
        // Narrow: the area goes, then the columns shrink; the cause takes the rest.
        let width = ui.available_width();
        let (name_w, area_w, kind_w) = if width > 860.0 {
            (190.0, 100.0, 180.0)
        } else {
            (150.0, 70.0, 150.0)
        };
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, events.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, e) in events[range.clone()].iter().enumerate() {
                    if (range.start + i) % 2 == 1 {
                        let min = ui.cursor().min;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(min, vec2(ui.available_width(), row_h)),
                            0.0,
                            theme::PANEL,
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.set_height(row_h);
                        cell(
                            ui,
                            92.0,
                            row_h,
                            RichText::new(when(now, e.at))
                                .monospace()
                                .color(theme::MUTED),
                        );
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        match e.kind {
                            EventKind::Status { to, .. } => {
                                theme::status_symbol(ui.painter(), r, to)
                            }
                            kind => {
                                crate::ui_buttons::paint(
                                    ui.painter(),
                                    r.shrink(1.0),
                                    if kind == EventKind::Action {
                                        Icon::Power
                                    } else {
                                        Icon::Flag
                                    },
                                    theme::ACCENT,
                                );
                            }
                        }
                        cell(ui, name_w, row_h, ui_kit::strong(&e.name));
                        cell(
                            ui,
                            area_w,
                            row_h,
                            RichText::new(&e.area).color(theme::MUTED),
                        );
                        cell(ui, kind_w, row_h, RichText::new(e.kind.label()));
                        ui_kit::line(ui, RichText::new(&e.cause).color(theme::MUTED));
                    });
                }
            });
    }
}

/// A filter button of the log: the status itself is its symbol.
fn status_filter(ui: &mut egui::Ui, s: Status, on: bool) -> egui::Response {
    let g = look::cut(ui.painter(), s.label(), ts::BODY, theme::TEXT, 200.0);
    let h = crate::ui_buttons::H_SMALL;
    let (rect, resp) = ui.allocate_exact_size(vec2(h + 16.0 + g.size().x, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, s.label()));
    let p = ui.painter();
    let hot = resp.hovered() || resp.has_focus();
    let corner = egui::CornerRadius::same(ui_kit::r::M);
    p.rect_filled(
        rect,
        corner,
        match (on, hot) {
            (true, _) => theme::SELECT,
            (_, true) => theme::HOVER,
            _ => ui_kit::c::BG3,
        },
    );
    let left = egui::CornerRadius {
        ne: 0,
        se: 0,
        ..corner
    };
    let block = egui::Rect::from_min_size(rect.min, vec2(h, h));
    theme::status_block(p, block, left, s, on, 14.0);
    if on {
        p.rect_stroke(
            rect,
            corner,
            egui::Stroke::new(1.0, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    p.galley(
        egui::pos2(block.right() + 8.0, rect.center().y - g.size().y / 2.0),
        g,
        theme::TEXT,
    );
    resp
}

/// A left-aligned cell of a fixed width.
fn cell(ui: &mut egui::Ui, w: f32, h: f32, text: RichText) {
    ui.allocate_ui_with_layout(
        vec2(w, h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(w);
            ui.add(egui::Label::new(text).truncate());
        },
    );
}
