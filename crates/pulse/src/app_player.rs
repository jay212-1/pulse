//! NDI Screen in the detail panel: what the player shows, and choosing its
//! source, display and fit, switching the output and the test pattern.
//! The only place where Pulse changes a device, and only on a click.

use crate::app::{now_ms, App};
use crate::theme;
use egui::RichText;
use pulse_core::model::{CheckKind, Device, Id};
use pulse_core::player::{self, Change, Fit, Status};
use pulse_core::probe::Outcome;
use pulse_core::status::DeviceState;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

struct Pending {
    device: Id,
    rx: Receiver<Result<Status, String>>,
}

#[derive(Default)]
pub struct PlayerCtl {
    pending: Option<Pending>,
    /// The answer to the last change: device, when (ms), status.
    latest: Option<(Id, u64, Status)>,
    error: Option<(Id, String)>,
}

impl PlayerCtl {
    fn busy(&self, id: Id) -> bool {
        self.pending.as_ref().is_some_and(|p| p.device == id)
    }
}

/// The player check of a device: its id and port.
pub fn player_check(d: &Device) -> Option<(Id, u16)> {
    d.checks.iter().find_map(|c| match c.kind {
        CheckKind::NdiPlayer { port } if c.enabled => Some((c.id, port.unwrap_or(player::PORT))),
        _ => None,
    })
}

fn outcome_color(o: Outcome) -> egui::Color32 {
    match o {
        Outcome::Ok => theme::OK,
        Outcome::Degraded => theme::WARN,
        _ => theme::ERROR,
    }
}

impl App {
    /// The source the last change's answer names (for tests).
    pub fn player_shows(&self, source: &str) -> bool {
        self.player
            .latest
            .as_ref()
            .is_some_and(|(_, _, s)| s.source == source)
    }

    /// Picks up the answer of a change that was sent.
    fn poll_player(&mut self) {
        let Some(p) = &self.player.pending else {
            return;
        };
        let device = p.device;
        let got = match p.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the request ended without an answer".into()),
        };
        self.player.pending = None;
        match got {
            Ok(st) => {
                self.player.latest = Some((device, now_ms(), st));
                self.player.error = None;
            }
            Err(e) => self.player.error = Some((device, e)),
        }
        if let Some(m) = &self.monitor {
            m.check_now(Some(device));
        }
    }

    fn send_player(&mut self, ctx: &egui::Context, d: &Device, port: u16, change: Change) {
        if self.player.pending.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let address = d.address.clone();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("player".into())
            .spawn(move || {
                let r = pulse_net::player::send(&address, port, &change, Duration::from_secs(4));
                let _ = tx.send(r);
                ctx.request_repaint();
            });
        match started {
            Ok(_) => {
                self.player.pending = Some(Pending { device: d.id, rx });
                self.player.error = None;
            }
            Err(e) => self.player.error = Some((d.id, e.to_string())),
        }
    }

    /// The NDI Screen card of a device with a player check.
    pub(crate) fn player_panel(&mut self, ui: &mut egui::Ui, d: &Device, st: &DeviceState) {
        self.poll_player();
        let Some((check, port)) = player_check(d) else {
            return;
        };
        let from_check = st.checks.get(&check).and_then(|c| {
            let s: Status = serde_json::from_str(&c.last.as_ref()?.raw).ok()?;
            Some((c.last_at.unwrap_or(0), s))
        });
        let from_change = self
            .player
            .latest
            .as_ref()
            .filter(|(id, _, _)| *id == d.id)
            .map(|(_, at, s)| (*at, s.clone()));
        // The newer of the two.
        let status = match (from_check, from_change) {
            (Some(a), Some(b)) => Some(if b.0 > a.0 { b.1 } else { a.1 }),
            (a, b) => a.or(b).map(|x| x.1),
        };
        let busy = self.player.busy(d.id);
        let error = self
            .player
            .error
            .as_ref()
            .filter(|(id, _)| *id == d.id)
            .map(|(_, e)| e.clone());

        ui.add_space(10.0);
        ui.label(RichText::new("NDI Screen").small().color(theme::MUTED));
        let mut change: Option<Change> = None;
        egui::Frame::new()
            .fill(theme::CARD)
            .stroke(egui::Stroke::new(1.0, theme::LINE))
            .corner_radius(crate::ui_kit::r::M)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let Some(s) = status else {
                    ui.label(RichText::new("No answer from the player yet.").color(theme::MUTED));
                    return;
                };
                let (o, msg) = player::judge(&s);
                ui.label(RichText::new(msg).strong().color(outcome_color(o)));
                ui.add_space(4.0);
                ui.add_enabled_ui(!busy, |ui| {
                    egui::Grid::new(("player", d.id))
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Source").color(theme::MUTED));
                            let shown = if s.source.is_empty() {
                                "None (black)".to_string()
                            } else {
                                s.source.clone()
                            };
                            egui::ComboBox::from_id_salt(("player_source", d.id))
                                .selected_text(shown)
                                .width(260.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(s.source.is_empty(), "None (black)")
                                        .clicked()
                                    {
                                        change = Some(Change {
                                            source: Some(String::new()),
                                            ..Change::default()
                                        });
                                    }
                                    for src in &s.sources {
                                        if ui.selectable_label(*src == s.source, src).clicked() {
                                            change = Some(Change {
                                                source: Some(src.clone()),
                                                ..Change::default()
                                            });
                                        }
                                    }
                                    if !s.source.is_empty() && !s.sources.contains(&s.source) {
                                        ui.label(
                                            RichText::new(format!("{} (not seen now)", s.source))
                                                .color(theme::WARN),
                                        );
                                    }
                                    if s.sources.is_empty() {
                                        ui.label(
                                            RichText::new("The player sees no NDI sources.")
                                                .color(theme::MUTED),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("Display").color(theme::MUTED));
                            let shown = if s.display.is_empty() {
                                match &s.on_display {
                                    Some(on) => format!("Automatic ({on})"),
                                    None => "Automatic".to_string(),
                                }
                            } else {
                                s.displays
                                    .iter()
                                    .find(|x| x.name == s.display)
                                    .map(player::display_label)
                                    .unwrap_or_else(|| format!("{} (not connected)", s.display))
                            };
                            egui::ComboBox::from_id_salt(("player_display", d.id))
                                .selected_text(shown)
                                .width(260.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(s.display.is_empty(), "Automatic")
                                        .on_hover_text("The last display that is not the main one")
                                        .clicked()
                                    {
                                        change = Some(Change {
                                            display: Some(String::new()),
                                            ..Change::default()
                                        });
                                    }
                                    for x in &s.displays {
                                        if ui
                                            .selectable_label(
                                                x.name == s.display,
                                                player::display_label(x),
                                            )
                                            .clicked()
                                        {
                                            change = Some(Change {
                                                display: Some(x.name.clone()),
                                                ..Change::default()
                                            });
                                        }
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("Picture").color(theme::MUTED));
                            egui::ComboBox::from_id_salt(("player_fit", d.id))
                                .selected_text(s.fit.label())
                                .width(260.0)
                                .show_ui(ui, |ui| {
                                    for f in Fit::ALL {
                                        if ui.selectable_label(f == s.fit, f.label()).clicked() {
                                            change = Some(Change {
                                                fit: Some(f),
                                                ..Change::default()
                                            });
                                        }
                                    }
                                });
                            ui.end_row();
                        });
                    ui.horizontal(|ui| {
                        let mut output = s.output;
                        if ui
                            .checkbox(&mut output, "Output on")
                            .on_hover_text("Off: the display shows the computer's desktop")
                            .changed()
                        {
                            change = Some(Change {
                                output: Some(output),
                                ..Change::default()
                            });
                        }
                        let mut test = s.test;
                        if ui
                            .checkbox(&mut test, "Test pattern")
                            .on_hover_text(
                                "Colour bars instead of the source, to find the right display",
                            )
                            .changed()
                        {
                            change = Some(Change {
                                test: Some(test),
                                ..Change::default()
                            });
                        }
                        if busy {
                            ui.spinner();
                        }
                    });
                });
                if let Some(e) = &error {
                    ui.label(RichText::new(format!("Not changed: {e}")).color(theme::ERROR));
                }
                ui.label(
                    RichText::new(format!(
                        "NDI Screen {} on {} · {:.0} fps on the display",
                        s.version, s.host, s.shown_fps
                    ))
                    .small()
                    .color(theme::MUTED),
                );
            });
        if let Some(c) = change {
            self.send_player(ui.ctx(), d, port, c);
        }
    }
}
