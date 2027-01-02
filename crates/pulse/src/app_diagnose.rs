//! Diagnosis: one device at a time, with graphs of every measurement over
//! the last minutes (latency, jitter, loss, connect time, frame rate), the
//! raw data, "check now", plain-language hints, a test of one TCP port and
//! traceroute. Tools run only on a click.

use crate::app::{ago, now_ms, App};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use crate::ui_kit::{self, c as col, r as rad, ts};
use egui::{pos2, vec2, RichText, Sense, Stroke};
use pulse_core::discovery::Net;
use pulse_core::history::Series;
use pulse_core::model::{Check, CheckKind, Device};
use pulse_core::probe::{Metric, ProbeResult};
use pulse_core::status::{DeviceState, Ms};
use pulse_core::{Id, Status};
use pulse_net::tools::Trace;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct DiagnoseState {
    /// Minutes shown in the graphs.
    pub minutes: u32,
    pub port: u16,
    /// The port test running or done: device, its answer.
    pub port_result: Option<(Id, Arc<Mutex<Option<String>>>)>,
    pub trace: Option<(Id, Trace)>,
}

impl Default for DiagnoseState {
    fn default() -> Self {
        DiagnoseState {
            minutes: 5,
            port: 80,
            port_result: None,
            trace: None,
        }
    }
}

/// The measurements a kind of check records, with its limit (and whether
/// the limit is a maximum).
fn metrics(c: &Check) -> Vec<(Metric, Option<(f64, bool)>)> {
    let t = c.thresholds;
    match &c.kind {
        CheckKind::Ping => vec![
            (Metric::LatencyMs, Some((t.latency_ms, true))),
            (Metric::JitterMs, Some((t.jitter_ms, true))),
            (Metric::LossPct, Some((t.loss_pct, true))),
        ],
        CheckKind::Tcp { .. } => vec![(Metric::ConnectMs, Some((t.latency_ms, true)))],
        CheckKind::Ndi { .. } => vec![(Metric::ConnectMs, None)],
        CheckKind::Console { .. }
        | CheckKind::Snmp { .. }
        | CheckKind::Agent { .. }
        | CheckKind::ShowMaster { .. }
        | CheckKind::NdiPlayer { .. } => {
            vec![(Metric::AnswerMs, None)]
        }
        CheckKind::ArtNetUniverse { min_fps, .. } | CheckKind::SacnUniverse { min_fps, .. } => {
            vec![(Metric::Fps, Some((*min_fps, false)))]
        }
        CheckKind::SwitchPorts { max_load, .. } => vec![
            (Metric::LoadPct, Some((*max_load, true))),
            (Metric::PoeWatts, None),
        ],
        CheckKind::PjLink { .. } => vec![(Metric::AnswerMs, None), (Metric::LampHours, None)],
        CheckKind::Timecode { .. } => vec![(Metric::Fps, None)],
        _ => Vec::new(),
    }
}

/// A line graph of `s` from `since` to `now`; gaps where results are missing.
pub fn graph(
    ui: &mut egui::Ui,
    m: Metric,
    s: Option<&Series>,
    limit: Option<(f64, bool)>,
    since: Ms,
    now: Ms,
) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 96.0), Sense::hover());
    let pts: Vec<(Ms, f64)> = s
        .map(|s| s.since(since).copied().collect())
        .unwrap_or_default();
    // Fresh data fills the graph instead of a sliver at its right edge.
    let since = pts
        .first()
        .map(|(t, _)| since.max(t.saturating_sub(2000)))
        .unwrap_or(since)
        .min(now.saturating_sub(10_000));
    let last = pts.last().map(|(_, v)| m.format(*v));
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            true,
            format!(
                "Graph {}: {}",
                m.label(),
                last.clone().unwrap_or_else(|| "no data".into())
            ),
        )
    });
    let p = ui.painter_at(rect);
    p.rect_filled(rect, rad::M, col::BG0);
    p.rect_stroke(
        rect,
        rad::M,
        Stroke::new(1.0, theme::LINE),
        egui::StrokeKind::Inside,
    );
    let plot = rect.shrink2(vec2(10.0, 18.0));
    let hi = pts
        .iter()
        .map(|(_, v)| *v)
        .chain(limit.map(|(l, _)| l))
        .fold(0.0_f64, f64::max);
    let top = match m {
        Metric::LossPct => hi.clamp(10.0, 100.0),
        _ => (hi * 1.2).max(1.0),
    };
    let x = |t: Ms| {
        plot.left()
            + plot.width()
                * (t.saturating_sub(since) as f32 / now.saturating_sub(since).max(1) as f32)
    };
    let y = |v: f64| plot.bottom() - plot.height() * (v / top).clamp(0.0, 1.0) as f32;
    // Grid and labels.
    for f in [0.0, 0.5, 1.0] {
        let yy = plot.bottom() - plot.height() * f;
        p.line_segment(
            [pos2(plot.left(), yy), pos2(plot.right(), yy)],
            Stroke::new(1.0, theme::LINE),
        );
    }
    p.text(
        rect.left_top() + vec2(8.0, 3.0),
        egui::Align2::LEFT_TOP,
        format!("{} · max {}", m.label(), m.format(top)),
        egui::FontId::proportional(12.0),
        theme::MUTED,
    );
    if let Some(l) = &last {
        p.text(
            rect.right_top() + vec2(-8.0, 3.0),
            egui::Align2::RIGHT_TOP,
            format!("now {l}"),
            egui::FontId::proportional(12.0),
            theme::TEXT,
        );
    }
    p.text(
        rect.left_bottom() + vec2(8.0, -2.0),
        egui::Align2::LEFT_BOTTOM,
        {
            let span = now.saturating_sub(since) / 1000;
            if span < 120 {
                format!("-{span} s")
            } else {
                format!("-{} min", span / 60)
            }
        },
        egui::FontId::proportional(12.0),
        theme::MUTED,
    );
    if let Some((l, upper)) = limit {
        let yy = y(l);
        let dashes = egui::Shape::dashed_line(
            &[pos2(plot.left(), yy), pos2(plot.right(), yy)],
            Stroke::new(1.0, theme::WARN.gamma_multiply(0.8)),
            6.0,
            4.0,
        );
        p.extend(dashes);
        // Near the top the text goes below its line, off the value above.
        let (yt, align) = if yy - plot.top() < 14.0 {
            (yy + 2.0, egui::Align2::RIGHT_TOP)
        } else {
            (yy - 2.0, egui::Align2::RIGHT_BOTTOM)
        };
        p.text(
            pos2(plot.right() - 2.0, yt),
            align,
            format!(
                "{} {}",
                if upper { "limit" } else { "minimum" },
                m.format(l)
            ),
            egui::FontId::proportional(12.0),
            theme::WARN,
        );
    }
    if pts.is_empty() {
        p.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "no data yet",
            egui::FontId::proportional(12.0),
            theme::MUTED,
        );
        return;
    }
    // Gaps: more than three times the usual step between two results.
    let mut steps: Vec<Ms> = pts
        .windows(2)
        .map(|w| w[1].0.saturating_sub(w[0].0))
        .collect();
    steps.sort_unstable();
    let step = steps.get(steps.len() / 2).copied().unwrap_or(2000).max(500);
    let mut line: Vec<egui::Pos2> = Vec::new();
    let bad = |v: f64| limit.is_some_and(|(l, upper)| if upper { v > l } else { v < l });
    let mut prev: Option<Ms> = None;
    for (t, v) in &pts {
        if prev.is_some_and(|pt| t.saturating_sub(pt) > step * 3) && !line.is_empty() {
            p.add(egui::Shape::line(
                std::mem::take(&mut line),
                Stroke::new(1.6, theme::ACCENT),
            ));
        }
        let pt = pos2(x(*t), y(*v));
        line.push(pt);
        if bad(*v) {
            p.circle_filled(pt, 2.2, theme::WARN);
        }
        prev = Some(*t);
    }
    if line.len() == 1 {
        p.circle_filled(line[0], 2.0, theme::ACCENT);
    } else {
        p.add(egui::Shape::line(line, Stroke::new(1.6, theme::ACCENT)));
    }
}

/// Height of a row in the device list.
const ROW: f32 = 28.0;

/// A device in the list on the left; true if clicked.
fn device_row(ui: &mut egui::Ui, status: Status, name: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let p = ui.painter();
    look::row_back(p, rect, on, resp.hovered() || resp.has_focus());
    let sym =
        egui::Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(15.0, 15.0));
    theme::status_symbol(p, sym, status);
    let ink = if on { col::TEXT_STRONG } else { theme::TEXT };
    let g = look::cut(p, name, ts::BODY, ink, rect.right() - sym.right() - 14.0);
    p.galley(
        pos2(sym.right() + 9.0, rect.center().y - g.size().y / 2.0),
        g,
        ink,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

impl App {
    pub(crate) fn diagnose_page(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.monitor else { return };
        let tiles = self.tiles();
        // Problems first.
        let mut list: Vec<_> = tiles.iter().collect();
        list.sort_by(|a, b| {
            b.status
                .rank()
                .cmp(&a.status.rank())
                .then(a.name.cmp(&b.name))
        });
        if !self
            .selected
            .is_some_and(|id| tiles.iter().any(|t| t.id == id))
        {
            self.selected = list.first().map(|t| t.id);
        }
        let id = self.selected;
        egui::Panel::left("diagnose_list")
            .resizable(false)
            .exact_size(212.0)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                right: 12,
                ..Default::default()
            }))
            .show(ui, |ui| {
                look::group(ui, "Devices");
                ui.add_space(2.0);
                egui::ScrollArea::vertical()
                    .id_salt("diagnose_devices")
                    .auto_shrink([false, false])
                    .show_rows(ui, ROW, list.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for t in &list[range] {
                            if device_row(ui, t.status, &t.name, id == Some(t.id)) {
                                self.selected = Some(t.id);
                            }
                        }
                    });
            });
        let Some(id) = self.selected else {
            look::empty(
                ui,
                Icon::Pulse,
                "No devices yet",
                "Add them in the inventory (Check > Inventory).",
            );
            return;
        };
        let data = m.with(|s| {
            let d = s.profile.device(id)?.clone();
            let st = s.engine.device(id)?.clone();
            let series: Vec<(Id, Metric, Option<Series>)> = d
                .checks
                .iter()
                .flat_map(|c| {
                    metrics(c)
                        .into_iter()
                        .map(|(mm, _)| (c.id, mm, s.history.series(c.id, mm).cloned()))
                        .collect::<Vec<_>>()
                })
                .collect();
            Some((d, st, series))
        });
        let Some((d, st, series)) = data else { return };
        let nets: Vec<Net> = self
            .nics()
            .iter()
            .filter(|n| n.up && !n.loopback)
            .map(|n| n.net())
            .collect();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 14,
                ..Default::default()
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("diagnose_detail")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.diagnose_device(ui, &d, &st, &series, &nets));
            });
    }

    fn diagnose_device(
        &mut self,
        ui: &mut egui::Ui,
        d: &Device,
        st: &DeviceState,
        series: &[(Id, Metric, Option<Series>)],
        nets: &[Net],
    ) {
        let now = now_ms();
        let color = theme::status_color(st.status);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            theme::status_symbol(ui.painter(), r, st.status);
            ui.label(
                RichText::new(&d.name)
                    .size(ts::HEADING)
                    .color(col::TEXT_STRONG),
            );
            let mut text = st.status.label().to_string();
            if !st.cause.is_empty() {
                text = format!("{text}: {}", st.cause);
            }
            ui_kit::line(ui, RichText::new(text).color(color));
        });
        ui.label(
            RichText::new(format!(
                "{} · {} · {}{}",
                d.kind.label(),
                d.area,
                if d.address.is_empty() {
                    "no address"
                } else {
                    &d.address
                },
                if d.interface.is_empty() {
                    String::new()
                } else {
                    format!(" · via {}", d.interface)
                }
            ))
            .color(theme::MUTED),
        );
        ui.horizontal(|ui| {
            if ui.add(button(Icon::Refresh, "Check now").small()).clicked() {
                if let Some(m) = &self.monitor {
                    m.check_now(Some(d.id));
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Graphs over the last").color(theme::MUTED));
            egui::ComboBox::from_id_salt("graph_minutes")
                .selected_text(format!("{} min", self.diagnose.minutes))
                .width(80.0)
                .show_ui(ui, |ui| {
                    for mins in [5u32, 15, 60] {
                        ui.selectable_value(
                            &mut self.diagnose.minutes,
                            mins,
                            format!("{mins} min"),
                        );
                    }
                });
        });
        self.projector_panel(ui, d, st);
        self.wake_panel(ui, d, st);
        ui.add_space(8.0);

        // Hints first: the plain-language part.
        let lasts: Vec<Option<ProbeResult>> = d
            .checks
            .iter()
            .map(|c| st.checks.get(&c.id).and_then(|x| x.last.clone()))
            .collect();
        let refs: Vec<Option<&ProbeResult>> = lasts.iter().map(|r| r.as_ref()).collect();
        let hints = pulse_core::hints::hints(d, &refs, nets);
        if !hints.is_empty() {
            egui::Frame::new()
                .fill(ui_kit::mix(col::BG1, theme::ACCENT, 0.10))
                .stroke(Stroke::new(1.0, ui_kit::mix(col::BG1, theme::ACCENT, 0.4)))
                .corner_radius(rad::M)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        crate::ui_buttons::paint(ui.painter(), r, Icon::Info, theme::ACCENT);
                        ui.label(ui_kit::strong("What to look at"));
                    });
                    for h in &hints {
                        ui.label(format!("\u{2022} {h}"));
                    }
                });
            ui.add_space(8.0);
        }

        let since = now.saturating_sub(u64::from(self.diagnose.minutes) * 60_000);
        for c in d.checks.iter().filter(|c| c.enabled) {
            let cs = st.checks.get(&c.id);
            ui_kit::card()
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let s = cs.map(|x| x.status).unwrap_or(Status::Unknown);
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        theme::status_symbol(ui.painter(), r, s);
                        ui.label(RichText::new(c.kind.label()).strong());
                        if let Some(r) = cs.and_then(|x| x.last.as_ref()) {
                            ui_kit::line(ui, &r.message);
                        }
                    });
                    if let Some(r) = cs.and_then(|x| x.last.as_ref()) {
                        let mut text = format!("Checks: {}", r.depth.label());
                        if !r.via.is_empty() {
                            text = format!("{text} · via {}", r.via);
                        }
                        if let Some(at) = cs.and_then(|x| x.last_at) {
                            text = format!("{text} · {}", ago(now, at));
                        }
                        ui.label(ui_kit::meta(text))
                            .on_hover_text(r.depth.meaning());
                    }
                    for (mm, limit) in metrics(c) {
                        let s = series
                            .iter()
                            .find(|(cid, m2, _)| *cid == c.id && *m2 == mm)
                            .and_then(|(_, _, s)| s.as_ref());
                        graph(ui, mm, s, limit, since, now);
                        ui.add_space(4.0);
                    }
                    if let Some(r) = cs
                        .and_then(|x| x.last.as_ref())
                        .filter(|r| !r.raw.is_empty())
                    {
                        egui::CollapsingHeader::new(
                            RichText::new("Raw data").small().color(theme::MUTED),
                        )
                        .id_salt(("diag_raw", c.id))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&r.raw).monospace().small());
                        });
                    }
                });
            ui.add_space(6.0);
        }

        // Tools.
        ui.add_space(6.0);
        look::group(ui, "Tools");
        ui.add_space(2.0);
        let host = d.address.trim().to_string();
        let usable = pulse_net::tools::valid_host(&host);
        ui.horizontal(|ui| {
            ui.label("TCP port");
            ui.add(egui::DragValue::new(&mut self.diagnose.port).range(1..=65535));
            if ui
                .add_enabled(usable, button(Icon::Link, "Test port").small())
                .on_hover_text("Opens one connection and closes it again; nothing is sent")
                .clicked()
            {
                let out = Arc::new(Mutex::new(None));
                let o = out.clone();
                let (h, port) = (host.clone(), self.diagnose.port);
                let ctx = ui.ctx().clone();
                let _ = std::thread::Builder::new()
                    .name("pulse-port-test".into())
                    .spawn(move || {
                        let r = pulse_net::tools::port_test(&h, port, Duration::from_secs(2));
                        if let Ok(mut g) = o.lock() {
                            *g = Some(r);
                        }
                        ctx.request_repaint();
                    });
                self.diagnose.port_result = Some((d.id, out));
            }
            if let Some((pid, r)) = &self.diagnose.port_result {
                if *pid == d.id {
                    let text = r
                        .lock()
                        .ok()
                        .and_then(|g| g.clone())
                        .unwrap_or_else(|| "testing…".into());
                    ui_kit::line(ui, RichText::new(text).monospace());
                }
            }
        });
        ui.horizontal(|ui| {
            let running = self
                .diagnose
                .trace
                .as_ref()
                .is_some_and(|(_, t)| !t.is_done());
            if ui
                .add_enabled(
                    usable && !running,
                    button(Icon::Network, "Traceroute").small(),
                )
                .on_hover_text("The route to the device, hop by hop (the system's traceroute)")
                .clicked()
            {
                let ctx = ui.ctx().clone();
                let t =
                    pulse_net::tools::traceroute(&host, Arc::new(move || ctx.request_repaint()));
                self.diagnose.trace = Some((d.id, t));
            }
            if running {
                ui.spinner();
            }
        });
        if let Some((tid, t)) = &self.diagnose.trace {
            if *tid == d.id {
                let text = t.text();
                egui::Frame::new()
                    .fill(col::BG0)
                    .stroke(Stroke::new(1.0, theme::LINE))
                    .corner_radius(rad::M)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(if text.is_empty() {
                                "starting…"
                            } else {
                                &text
                            })
                            .monospace()
                            .small(),
                        );
                    });
            }
        }
    }
}
