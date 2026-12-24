//! The show history: what happened when. Pulse records every show of a saved
//! profile next to it (`Recordings`); this page shows one recording as a
//! timeline: the light, a row per device, the events, and the measurements
//! of the device that is selected. Files are read on a thread.

use crate::app::{clock, date_time, App, Page};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use crate::ui_kit;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke};
use pulse_core::events::{Event, EventKind, EventLog};
use pulse_core::probe::Metric;
use pulse_core::recording::{Point, Recording, OVERALL};
use pulse_core::status::Ms;
use pulse_core::{Id, Status};
use pulse_net::recorder;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The running recording is read again this often.
const REREAD: Duration = Duration::from_secs(10);
/// The shortest span the timeline shows.
const SHORTEST_MS: f64 = 10_000.0;
const NAME_W: f32 = 170.0;
const DOWN_W: f32 = 80.0;
const GRAPH_H: f32 = 72.0;

type Loading = Arc<Mutex<Option<Result<Recording, String>>>>;

#[derive(Default)]
pub struct HistoryState {
    files: Vec<PathBuf>,
    listed: Option<Instant>,
    /// The file shown; `None`: the newest.
    pub file: Option<PathBuf>,
    loading: Option<(PathBuf, Loading)>,
    pub shown: Option<(PathBuf, Arc<Recording>)>,
    read_at: Option<Instant>,
    error: Option<String>,
    /// Visible span; `None`: all of it.
    pub view: Option<(f64, f64)>,
    pub device: Option<Id>,
    pub problems_only: bool,
}

/// "1 h 12 min", "3 min 20 s", "19 s".
pub fn duration(ms: Ms) -> String {
    let s = ms / 1000;
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, s % 3600 / 60),
    }
}

impl App {
    /// The folder the recordings of the open profile go to.
    pub fn recordings_dir(&self) -> Option<PathBuf> {
        let path = self.doc.as_ref()?.path.as_ref()?;
        Some(path.parent()?.join("Recordings"))
    }

    /// Record the open profile from now on (one that is saved).
    pub(crate) fn record(&self) {
        let (Some(m), Some(doc)) = (&self.monitor, &self.doc) else {
            return;
        };
        m.record(self.recordings_dir().map(|dir| recorder::Target {
            dir,
            name: format!(
                "{} {}",
                crate::app_start::clean_name(&doc.title()),
                date_time(crate::app::now_ms()).replace(':', "-")
            ),
            after: self.record_after,
        }));
    }

    /// List the files, read the chosen one, take over what was read.
    fn history_files(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.recordings_dir() else {
            return;
        };
        let h = &mut self.history;
        if h.listed
            .is_none_or(|t| t.elapsed() > Duration::from_secs(3))
        {
            h.files = recorder::list(&dir);
            h.listed = Some(Instant::now());
        }
        let done = h
            .loading
            .as_ref()
            .and_then(|(p, l)| Some((p.clone(), l.lock().ok()?.take()?)));
        if let Some((path, result)) = done {
            h.loading = None;
            match result {
                Ok(r) => {
                    h.error = None;
                    h.shown = Some((path, Arc::new(r)));
                }
                Err(e) => h.error = Some(e),
            }
        }
        let Some(want) = h.file.clone().or_else(|| h.files.first().cloned()) else {
            return;
        };
        let stale = match &h.shown {
            Some((p, r)) if *p == want => {
                !r.complete && h.read_at.is_none_or(|t| t.elapsed() > REREAD)
            }
            _ => h.error.is_none() || h.read_at.is_none_or(|t| t.elapsed() > REREAD),
        };
        if stale && h.loading.is_none() {
            h.read_at = Some(Instant::now());
            let slot: Loading = Arc::default();
            h.loading = Some((want.clone(), slot.clone()));
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let r = std::fs::read(&want)
                    .map_err(|e| format!("Cannot read {}: {e}", want.display()))
                    .and_then(|b| Recording::read(&String::from_utf8_lossy(&b)));
                if let Ok(mut s) = slot.lock() {
                    *s = Some(r);
                }
                ctx.request_repaint();
            });
        }
    }

    pub(crate) fn history_page(&mut self, ui: &mut egui::Ui) {
        self.history_files(ui.ctx());
        look::page(ui, Page::History.icon(), "Show history", "");
        let state = self
            .monitor
            .as_ref()
            .map(|m| m.with(|s| s.recording.clone()));
        let muted = |t: String| RichText::new(t).color(theme::MUTED);
        if let Some(e) = state.as_ref().and_then(|s| s.error.clone()) {
            ui.label(RichText::new(e).color(theme::ERROR));
        }
        let Some(dir) = self.recordings_dir() else {
            look::empty(
                ui,
                Icon::Save,
                "Save the profile first",
                "Pulse records every show next to its profile file.",
            );
            if ui.add(button(Icon::Save, "Save as…").primary()).clicked() {
                self.save_as();
            }
            return;
        };
        let running = state.and_then(|s| s.path);
        self.history_bar(ui, &dir, running.as_deref());
        ui.add_space(8.0);
        if let Some(e) = &self.history.error {
            ui.label(RichText::new(e).color(theme::ERROR));
        }
        let Some((_, rec)) = self.history.shown.clone() else {
            let text = if self.history.files.is_empty() {
                "Recording. The timeline appears after the first minute."
            } else {
                "Reading..."
            };
            ui.label(muted(text.into()));
            ui.ctx().request_repaint_after(Duration::from_secs(1));
            return;
        };
        self.timeline(ui, &rec);
    }

    fn history_bar(&mut self, ui: &mut egui::Ui, dir: &Path, running: Option<&Path>) {
        let name = |p: &Path| {
            let n = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if Some(p) == running {
                format!("{n} (now)")
            } else {
                n
            }
        };
        let shown = self.history.shown.clone();
        look::flow(ui, |ui| {
            let current = self
                .history
                .file
                .clone()
                .or_else(|| self.history.files.first().cloned());
            let mut pick = None;
            egui::ComboBox::from_id_salt("recording")
                .width(260.0)
                .selected_text(current.as_deref().map(name).unwrap_or_else(|| "-".into()))
                .show_ui(ui, |ui| {
                    for f in &self.history.files {
                        if ui
                            .selectable_label(current.as_ref() == Some(f), name(f))
                            .clicked()
                        {
                            pick = Some(f.clone());
                        }
                    }
                });
            if let Some(f) = pick {
                self.history.file = Some(f);
                self.history.view = None;
                self.history.read_at = None;
                self.history.error = None;
            }
            let only = self.history.problems_only;
            if ui
                .add(
                    button(Icon::Warning, "Problems only")
                        .selected(only)
                        .small(),
                )
                .on_hover_text("Only devices that were yellow or red in the time shown")
                .clicked()
            {
                self.history.problems_only = !only;
            }
            if ui
                .add_enabled(
                    self.history.view.is_some(),
                    button(Icon::Clock, "Whole show").small(),
                )
                .on_hover_text("Scroll on the timeline to zoom, drag to move")
                .clicked()
            {
                self.history.view = None;
            }
            if let Some((path, rec)) = &shown {
                if ui
                    .add(button(Icon::Export, "Export CSV…").small())
                    .on_hover_text("The events of this show, as a spreadsheet file")
                    .clicked()
                    && self.dialogs
                {
                    let csv = EventLog::to_csv(&rec.events, date_time);
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("CSV", &["csv"])
                        .set_file_name(format!("{}.csv", name(path).replace(" (now)", "")))
                        .save_file()
                    {
                        match pulse_core::profile::atomic_write(&p, csv.as_bytes()) {
                            Ok(()) => self.say(format!("Exported {}", p.display()), theme::OK),
                            Err(e) => self.say(format!("Could not export: {e}"), theme::ERROR),
                        }
                    }
                }
            }
            if ui
                .add(button(Icon::Folder, "Open folder").small())
                .on_hover_text(dir.display().to_string())
                .clicked()
                && self.dialogs
            {
                crate::platform::open(dir);
            }
        });
    }

    fn timeline(&mut self, ui: &mut egui::Ui, rec: &Recording) {
        let (start, end) = (
            rec.start as f64,
            (rec.end as f64).max(rec.start as f64 + SHORTEST_MS),
        );
        let (from, to) = self.history.view.unwrap_or((start, end));
        let (f, t) = (from as Ms, to as Ms);
        ui.label(
            RichText::new(format!(
                "{} to {}, {}",
                date_time(f),
                clock(t),
                duration(t - f)
            ))
            .color(theme::MUTED),
        );
        ui.add_space(6.0);
        let mut devices: Vec<_> = rec.devices.iter().collect();
        devices.sort_by(|a, b| a.area.cmp(&b.area).then(a.name.cmp(&b.name)));
        if self.history.problems_only {
            devices.retain(|d| {
                rec.time_in(d.id, Status::Down, f, t) + rec.time_in(d.id, Status::Warn, f, t) > 0
            });
        }
        let detail = self
            .history
            .device
            .and_then(|id| rec.devices.iter().find(|d| d.id == id));
        let graphs: Vec<(&String, Metric, &Vec<Point>)> = detail
            .iter()
            .flat_map(|d| &d.checks)
            .flat_map(|(c, label)| {
                rec.values
                    .range((*c, Metric::LatencyMs)..)
                    .take_while(move |((x, _), _)| x == c)
                    .map(move |((_, m), v)| (label, *m, v))
            })
            .collect();
        // Below: the events (always) and the selected device's graphs.
        let below = 170.0 + GRAPH_H * graphs.len().min(3) as f32;
        let top = (ui.available_height() - below).max(120.0);
        let mut marks: Vec<(Id, Ms)> = rec
            .events
            .iter()
            .filter(|e| !matches!(e.kind, EventKind::Status { .. }))
            .map(|e| (e.device, e.at))
            .collect();
        marks.retain(|(_, at)| (f..=t).contains(at));
        let mut click = None;
        let row = |ui: &mut egui::Ui, id: Id, name: &str, on: bool| -> (egui::Response, Rect) {
            let (r, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click_and_drag());
            let bar = Rect::from_min_max(
                pos2(r.left() + NAME_W, r.top() + 3.0),
                pos2(
                    (r.right() - DOWN_W).max(r.left() + NAME_W + 20.0),
                    r.bottom() - 3.0,
                ),
            );
            let down = rec.time_in(id, Status::Down, f, t);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    true,
                    on,
                    format!("History {name}: down {}", duration(down)),
                )
            });
            let p = ui.painter_at(r);
            look::row_back(&p, r, on, resp.hovered() && id != OVERALL);
            let font = FontId::proportional(13.0);
            let mut job = egui::text::LayoutJob::single_section(
                name.to_string(),
                egui::TextFormat::simple(font.clone(), theme::TEXT),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(NAME_W - 17.0);
            let g = ui.ctx().fonts_mut(|x| x.layout_job(job));
            p.galley(
                pos2(r.left() + 9.0, r.center().y - g.size().y / 2.0),
                g,
                theme::TEXT,
            );
            p.rect_filled(bar, 2.0, theme::CARD);
            let x = |at: f64| {
                bar.left() + ((at - from) / (to - from)).clamp(0.0, 1.0) as f32 * bar.width()
            };
            for s in rec.spans.get(&id).into_iter().flatten() {
                if s.to <= f || s.from >= t || s.status == Status::Unknown {
                    continue;
                }
                let (a, b) = (x(s.from as f64), x(s.to as f64));
                let bad = s.status != Status::Ok;
                // However short, a problem is at least two points wide.
                let b = if bad { b.max(a + 2.0) } else { b };
                let c = theme::status_color(s.status);
                p.rect_filled(
                    Rect::from_min_max(pos2(a, bar.top()), pos2(b, bar.bottom())),
                    0.0,
                    if bad { c } else { c.gamma_multiply(0.45) },
                );
            }
            for (_, at) in marks.iter().filter(|(d, _)| *d == id) {
                let mx = x(*at as f64);
                p.line_segment(
                    [pos2(mx, bar.top() - 2.0), pos2(mx, bar.bottom() + 2.0)],
                    Stroke::new(1.5, theme::ACCENT),
                );
            }
            if down > 0 {
                p.text(
                    pos2(r.right() - 4.0, r.center().y),
                    Align2::RIGHT_CENTER,
                    duration(down),
                    FontId::proportional(12.0),
                    theme::ERROR,
                );
            }
            (resp, bar)
        };
        // Zoom and pan act on every row.
        let mut drag = 0.0f32;
        let mut hover: Option<egui::Pos2> = None;
        let mut feel = |r: &egui::Response| {
            if r.dragged() {
                drag += r.drag_delta().x;
            }
        };
        let (r, bar) = row(ui, OVERALL, "Overall light", false);
        feel(&r);
        axis(ui, bar, from, to);
        let out = egui::ScrollArea::vertical()
            .id_salt("history_rows")
            .max_height(top - 60.0)
            .auto_shrink([false, true])
            // The wheel zooms while the pointer is over the bars.
            .scroll_source(egui::scroll_area::ScrollSource {
                mouse_wheel: !ui
                    .input(|i| i.pointer.hover_pos())
                    .is_some_and(|p| (bar.left()..=bar.right()).contains(&p.x)),
                ..egui::scroll_area::ScrollSource::ALL
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for d in &devices {
                    let (r, _) = row(ui, d.id, &d.name, self.history.device == Some(d.id));
                    feel(&r);
                    if r.clicked() {
                        click = Some(d.id);
                    }
                }
                if devices.is_empty() {
                    ui.label(RichText::new("No problems in this time.").color(theme::MUTED));
                }
            });
        if let Some(id) = click {
            self.history.device = (self.history.device != Some(id)).then_some(id);
        }
        let area = Rect::from_min_max(
            bar.left_top(),
            pos2(bar.right(), out.inner_rect.bottom().max(bar.bottom())),
        );
        if ui.rect_contains_pointer(area) {
            hover = ui.input(|i| i.pointer.hover_pos());
        }
        if let Some(p) = hover {
            let at = from + f64::from((p.x - bar.left()) / bar.width()) * (to - from);
            let paint = ui.painter();
            paint.line_segment(
                [pos2(p.x, area.top()), pos2(p.x, area.bottom())],
                Stroke::new(1.0, theme::TEXT.gamma_multiply(0.5)),
            );
            paint.text(
                pos2(
                    p.x.clamp(bar.left() + 30.0, bar.right() - 30.0),
                    area.top() - 2.0,
                ),
                Align2::CENTER_BOTTOM,
                clock(at as Ms),
                FontId::monospace(12.0),
                ui_kit::c::TEXT_STRONG,
            );
            let wheel = ui.input(|i| i.smooth_scroll_delta().y);
            if wheel != 0.0 {
                let k = (-f64::from(wheel) * 0.004).exp();
                let span = ((to - from) * k).clamp(SHORTEST_MS, end - start);
                let left = at - (at - from) / (to - from) * span;
                self.set_view(left, span, start, end);
            }
        }
        if drag != 0.0 {
            let by = -f64::from(drag / bar.width()) * (to - from);
            self.set_view(from + by, to - from, start, end);
        }
        ui.add_space(8.0);
        if let Some(d) = detail {
            if graphs.is_empty() {
                ui.label(
                    RichText::new(format!("{}: no measurements.", d.name)).color(theme::MUTED),
                );
            }
            egui::ScrollArea::vertical()
                .id_salt("history_graphs")
                .max_height(GRAPH_H * 3.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (label, m, v) in &graphs {
                        graph(ui, bar, label, *m, v, (from, to));
                    }
                });
            ui.add_space(8.0);
        }
        self.history_events(ui, rec, f, t);
    }

    fn set_view(&mut self, left: f64, span: f64, start: f64, end: f64) {
        let left = left.clamp(start, (end - span).max(start));
        self.history.view = (span < end - start - 1.0).then_some((left, left + span));
    }

    /// The events in the time shown (of the selected device, if any).
    fn history_events(&mut self, ui: &mut egui::Ui, rec: &Recording, f: Ms, t: Ms) {
        let events: Vec<&Event> = rec
            .events
            .iter()
            .filter(|e| (f..=t).contains(&e.at))
            .filter(|e| self.history.device.is_none_or(|d| d == e.device))
            .collect();
        look::group(ui, &format!("Events ({})", events.len()));
        egui::ScrollArea::vertical()
            .id_salt("history_events")
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, events.len(), |ui, range| {
                for e in &events[range] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(clock(e.at)).monospace().color(theme::MUTED));
                        let color = e
                            .kind
                            .to()
                            .map(theme::status_color)
                            .unwrap_or(theme::ACCENT);
                        ui.label(RichText::new(&e.name).strong());
                        ui.label(RichText::new(e.kind.label()).color(color));
                        ui.add(
                            egui::Label::new(RichText::new(&e.cause).color(theme::MUTED))
                                .truncate(),
                        );
                    });
                }
            });
    }
}

/// Clock times under the first row.
fn axis(ui: &mut egui::Ui, bar: Rect, from: f64, to: f64) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let n = (bar.width() / 90.0).floor().clamp(1.0, 12.0) as u32;
    for i in 0..=n {
        let k = f64::from(i) / f64::from(n);
        let x = bar.left() + bar.width() * k as f32;
        let align = match i {
            0 => Align2::LEFT_CENTER,
            i if i == n => Align2::RIGHT_CENTER,
            _ => Align2::CENTER_CENTER,
        };
        ui.painter().text(
            pos2(x, r.center().y),
            align,
            clock((from + (to - from) * k) as Ms),
            FontId::monospace(12.0),
            theme::MUTED,
        );
    }
}

/// Average as a line, smallest to largest as a band, under the bars (`bar`).
fn graph(ui: &mut egui::Ui, bar: Rect, check: &str, m: Metric, v: &[Point], view: (f64, f64)) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), GRAPH_H), Sense::hover());
    let a = v
        .partition_point(|p| (p.at as f64) < view.0)
        .saturating_sub(1);
    let b = (v.partition_point(|p| (p.at as f64) <= view.1) + 1).min(v.len());
    let v = &v[a..b.max(a)];
    let top = v.iter().map(|p| p.max).fold(0.0, f64::max);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            true,
            format!(
                "History graph {}, {check}: max {}",
                m.label(),
                m.format(top)
            ),
        )
    });
    let p = ui.painter_at(r);
    let names = p.with_clip_rect(Rect::from_min_max(
        r.min,
        pos2(bar.left() - 6.0, r.bottom()),
    ));
    for (i, (t, c)) in [
        (m.label().to_string(), theme::TEXT),
        (check.to_string(), theme::MUTED),
        (format!("max {}", m.format(top)), theme::MUTED),
    ]
    .into_iter()
    .enumerate()
    {
        names.text(
            r.left_top() + vec2(6.0, 8.0 + 17.0 * i as f32),
            Align2::LEFT_TOP,
            t,
            FontId::proportional(12.0),
            c,
        );
    }
    let card = Rect::from_x_y_ranges(bar.x_range(), r.shrink2(vec2(0.0, 3.0)).y_range());
    p.rect_filled(card, 2.0, theme::CARD);
    let plot = card.shrink2(vec2(0.0, 6.0));
    let x = |at: Ms| plot.left() + ((at as f64 - view.0) / (view.1 - view.0)) as f32 * plot.width();
    let y = |val: f64| plot.bottom() - (val / (top * 1.1).max(0.001)) as f32 * plot.height();
    let p = p.with_clip_rect(plot.expand(1.0));
    // Not more points than there are pixels.
    let step = (v.len() / (plot.width() as usize).max(1)).max(1);
    let band: Color32 = theme::ACCENT.gamma_multiply(0.3);
    let mut line: Vec<egui::Pos2> = Vec::new();
    let mut before: Option<Ms> = None;
    for c in v.chunks(step) {
        let lo = c.iter().map(|q| q.min).fold(f64::INFINITY, f64::min);
        let hi = c.iter().map(|q| q.max).fold(0.0, f64::max);
        let avg = c.iter().map(|q| q.avg).sum::<f64>() / c.len() as f64;
        let at = c[0].at;
        // No measurements for a while: a gap.
        if before.is_some_and(|b| at.saturating_sub(b) > 40_000 * step as Ms) {
            p.add(egui::Shape::line(
                std::mem::take(&mut line),
                Stroke::new(1.5, theme::ACCENT),
            ));
        }
        before = Some(at);
        let px = x(at);
        p.line_segment([pos2(px, y(lo)), pos2(px, y(hi))], Stroke::new(2.0, band));
        line.push(pos2(px, y(avg)));
    }
    p.add(egui::Shape::line(line, Stroke::new(1.5, theme::ACCENT)));
}
