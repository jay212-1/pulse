//! The discovery page: devices that announce themselves (mDNS, NDI) or
//! answer (ArtPoll, console queries, an optional ping sweep), held against
//! the inventory. New ones are added with one click, with the preset that
//! suits them; devices the inventory expects but nobody saw are listed too.

use crate::app::{ago, now_ms, App, Page};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use crate::ui_kit::{self, c, r};
use egui::RichText;
use pulse_core::discovery::{Candidate, Report};
use pulse_core::Preset;
use pulse_net::found::Listener;
use pulse_net::Nic;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

#[derive(Default)]
pub struct DiscoveryState {
    /// The preset chosen for a new device (else the suggested one).
    pub presets: BTreeMap<Ipv4Addr, Preset>,
    /// Interface for the sweep (name).
    pub sweep_nic: String,
    /// "Ping … addresses?" is asked.
    pub confirm_sweep: bool,
}

/// What the page shows, read from the monitor in one go.
struct View {
    report: Report,
    mdns: Listener,
    artnet: Listener,
    last_scan: Option<u64>,
    sweep: Option<pulse_net::found::Sweep>,
    nics: Vec<Nic>,
}

fn listener_text(l: &Listener, on: &str) -> (String, egui::Color32) {
    match l {
        Listener::Off => ("off".into(), theme::MUTED),
        Listener::On(_) => (on.into(), theme::OK),
        Listener::Failed(e) => (e.clone(), theme::WARN),
    }
}

impl App {
    /// New devices found (for the navigation badge).
    pub fn discovered_new(&self) -> usize {
        let (Some(m), Some(p)) = (&self.monitor, self.profile()) else {
            return 0;
        };
        m.found(|f| f.report(p).new.len())
    }

    /// The discovery report right now.
    pub fn discovery_report(&self) -> Option<Report> {
        let m = self.monitor.as_ref()?;
        let p = self.profile()?;
        Some(m.found(|f| f.report(p)))
    }

    fn add_found(&mut self, cands: &[Candidate]) {
        let presets = self.discovery.presets.clone();
        let mut names = Vec::new();
        self.edit(|p| {
            for c in cands {
                let mut c = c.clone();
                if let Some(pr) = presets.get(&c.address) {
                    c.preset = *pr;
                }
                p.add_candidate(&c);
                names.push(c.name.clone());
            }
        });
        match names.as_slice() {
            [] => {}
            [one] => self.say(format!("Added {one} to the inventory"), theme::OK),
            many => self.say(
                format!("Added {} devices to the inventory", many.len()),
                theme::OK,
            ),
        }
    }

    pub(crate) fn discovery_page(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.monitor else { return };
        let Some(profile) = self.profile().cloned() else {
            return;
        };
        let v = m.found(|f| View {
            report: f.report(&profile),
            mdns: f.mdns_state.clone(),
            artnet: f.artnet_state.clone(),
            last_scan: f.last_scan,
            sweep: f.sweep.clone(),
            nics: f.nics.clone(),
        });
        let now = now_ms();

        look::page(
            ui,
            Page::Discovery.icon(),
            "Discovery",
            "Devices that announce themselves or answer. Add them with one click.",
        );
        look::flow(ui, |ui| {
            let (t, c) = listener_text(&v.mdns, "listening");
            ui.label(RichText::new("mDNS / NDI / Dante:").color(theme::MUTED));
            ui.label(RichText::new(t).color(c));
            ui.add_space(12.0);
            let (t, c) = listener_text(&v.artnet, "listening");
            ui.label(RichText::new("Art-Net:").color(theme::MUTED));
            ui.label(RichText::new(t).color(c));
            ui.add_space(12.0);
            ui.label(RichText::new("Consoles:").color(theme::MUTED));
            ui.label(match v.last_scan {
                Some(t) => format!("asked {}", ago(now, t)),
                None => "asking…".into(),
            });
            ui.add_space(12.0);
            if ui
                .add(button(Icon::Refresh, "Search again").small())
                .on_hover_text("Asks consoles and Art-Net nodes again (one broadcast each)")
                .clicked()
            {
                if let Some(m) = &self.monitor {
                    m.scan();
                }
            }
        });
        ui.add_space(8.0);
        self.sweep_box(ui, &v);
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .id_salt("discovery_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.new_list(ui, &v.report.new, now);
                ui.add_space(12.0);
                known_list(ui, &v.report, &profile);
                ui.add_space(12.0);
                missing_list(ui, &v.report);
            });
    }

    fn sweep_box(&mut self, ui: &mut egui::Ui, v: &View) {
        let lan: Vec<&Nic> = v.nics.iter().filter(|n| n.up && !n.loopback).collect();
        // Nothing chosen (or it is gone): all of them.
        if !lan.iter().any(|n| n.label() == self.discovery.sweep_nic) {
            self.discovery.sweep_nic.clear();
        }
        let all = "All networks".to_string();
        let nics: Vec<&Nic> = lan
            .iter()
            .filter(|n| {
                self.discovery.sweep_nic.is_empty() || n.label() == self.discovery.sweep_nic
            })
            .copied()
            .collect();
        ui_kit::card()
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let running = v.sweep.as_ref().is_some_and(|s| s.finished.is_none());
                ui.horizontal(|ui| {
                    look::group(ui, "Ping sweep");
                    ui_kit::line(
                        ui,
                        ui_kit::meta("Finds devices that announce nothing: pings every address once, 20 per second."),
                    );
                });
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("sweep_nic")
                        .selected_text(match nics.as_slice() {
                            [] => "no network".into(),
                            [n] => n.label(),
                            _ => all.clone(),
                        })
                        .show_ui(ui, |ui| {
                            if lan.len() > 1 {
                                ui.selectable_value(&mut self.discovery.sweep_nic, String::new(), all);
                            }
                            for n in &lan {
                                ui.selectable_value(&mut self.discovery.sweep_nic, n.label(), n.label());
                            }
                        });
                    if running {
                        if ui
                            .add(button(Icon::Stop, "Stop sweep").danger().small())
                            .clicked()
                        {
                            if let Some(m) = &self.monitor {
                                m.cancel_sweep();
                            }
                        }
                    } else if ui
                        .add_enabled(!nics.is_empty(), button(Icon::Network, "Scan…").small())
                        .clicked()
                    {
                        self.discovery.confirm_sweep = true;
                    }
                    if let Some(s) = &v.sweep {
                        look::progress(ui, s.done, s.total, 90.0, &format!("{} of {}", s.done, s.total));
                        ui_kit::line(
                            ui,
                            RichText::new(format!(
                                "{}: {} answered{}",
                                s.nets.iter().map(|n| n.label()).collect::<Vec<_>>().join(", "),
                                s.answered.len(),
                                if s.cancelled { ", stopped" } else { "" }
                            ))
                            .color(theme::MUTED),
                        );
                    }
                });
                if self.discovery.confirm_sweep && !running && !nics.is_empty() {
                    let hosts: usize = nics.iter().map(|n| n.net().hosts().len()).sum();
                    let nets: Vec<String> = nics
                        .iter()
                        .map(|n| format!("{} ({})", n.net().label(), n.name))
                        .collect();
                    let own = nics.iter().any(|n| n.ip.is_link_local());
                    ui.add_space(4.0);
                    egui::Frame::new()
                        .fill(c::dim(theme::WARN))
                        .stroke(egui::Stroke::new(1.0, ui_kit::mix(c::BG1, theme::WARN, 0.6)))
                        .corner_radius(r::M)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.label(format!(
                                "Ping {hosts} addresses of {}? It takes about {:.0} s. Only scan networks you are allowed to.",
                                nets.join(", "),
                                hosts as f64 / pulse_net::discovery::SWEEP_RATE
                            ));
                            if own {
                                ui.label(ui_kit::meta(
                                    "Networks without DHCP (169.254.x.x) have 65,000 addresses: only those near this computer's are pinged. Dante, NDI and consoles are found there without a sweep.",
                                ));
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .add(button(Icon::Play, "Start sweep").primary().small())
                                    .clicked()
                                {
                                    if let Some(m) = &self.monitor {
                                        m.sweep(nics.iter().map(|n| (n.net(), Some(n.ip))).collect());
                                    }
                                    self.discovery.confirm_sweep = false;
                                }
                                if ui.add(button(Icon::Close, "Cancel").small()).clicked() {
                                    self.discovery.confirm_sweep = false;
                                }
                            });
                        });
                }
            });
    }

    fn new_list(&mut self, ui: &mut egui::Ui, new: &[Candidate], now: u64) {
        ui.horizontal(|ui| {
            look::group(ui, &format!("New ({})", new.len()));
            if new.len() > 1
                && ui
                    .add(button(Icon::Plus, format!("Add all {} new", new.len())).small())
                    .clicked()
            {
                self.add_found(new);
            }
        });
        if new.is_empty() {
            ui.label(
                RichText::new("Nothing new: every device found is in the inventory.")
                    .color(theme::MUTED),
            );
            return;
        }
        let mut add = None;
        // The details take what the other columns leave.
        let detail_w = (ui.available_width() - 700.0).max(120.0);
        egui::Grid::new("discovery_new")
            .striped(true)
            .num_columns(6)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                for h in ["Name", "Address", "Found via", "Details", "Add as", ""] {
                    ui.label(RichText::new(h).small().color(theme::MUTED));
                }
                ui.end_row();
                for c in new {
                    cell(ui, 150.0, ui_kit::strong(&c.name));
                    ui.label(RichText::new(c.address.to_string()).monospace());
                    cell(ui, 90.0, RichText::new(c.via_label()));
                    let mut details = c.details.join("; ");
                    if !details.is_empty() {
                        details.push_str(" · ");
                    }
                    cell(
                        ui,
                        detail_w,
                        ui_kit::meta(format!("{details}seen {}", ago(now, c.last))),
                    );
                    let chosen = self
                        .discovery
                        .presets
                        .get(&c.address)
                        .copied()
                        .unwrap_or(c.preset);
                    let mut pick = chosen;
                    egui::ComboBox::from_id_salt(("preset", u32::from(c.address)))
                        .selected_text(pick.label())
                        .width(160.0)
                        .show_ui(ui, |ui| {
                            for pr in Preset::ALL {
                                ui.selectable_value(&mut pick, pr, pr.label())
                                    .on_hover_text(pr.hint());
                            }
                        });
                    if pick != chosen {
                        self.discovery.presets.insert(c.address, pick);
                    }
                    if ui
                        .add(button(Icon::Plus, "Add").small())
                        .on_hover_text(format!("Add {} to the inventory", c.name))
                        .clicked()
                    {
                        add = Some(c.clone());
                    }
                    ui.end_row();
                }
            });
        if let Some(c) = add {
            self.add_found(&[c]);
        }
    }
}

fn known_list(ui: &mut egui::Ui, r: &Report, p: &pulse_core::Profile) {
    look::group(ui, &format!("In the inventory ({})", r.known.len()));
    if r.known.is_empty() {
        ui.label(
            RichText::new("None of the inventory's devices was found yet.").color(theme::MUTED),
        );
        return;
    }
    egui::Grid::new("discovery_known")
        .striped(true)
        .num_columns(3)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for c in &r.known {
                let name = c
                    .device
                    .and_then(|id| p.device(id))
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| c.name.clone());
                ui.label(name);
                ui.label(RichText::new(c.address.to_string()).monospace());
                ui.label(RichText::new(c.via_label()).color(theme::MUTED));
                ui.end_row();
            }
        });
}

fn missing_list(ui: &mut egui::Ui, r: &Report) {
    look::group(ui, &format!("Expected, not seen ({})", r.missing.len()));
    if r.missing.is_empty() {
        ui.label(
            RichText::new("Every device that should announce itself or answer was seen.")
                .color(theme::MUTED),
        );
        return;
    }
    egui::Grid::new("discovery_missing")
        .striped(true)
        .num_columns(3)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for m in &r.missing {
                ui.label(RichText::new(&m.name).color(theme::WARN));
                ui.label(RichText::new(&m.address).monospace());
                ui.label(RichText::new(format!("expected via {}", m.expected)).color(theme::MUTED));
                ui.end_row();
            }
        });
}

/// A cell of a list, cut with "…" at `w`.
fn cell(ui: &mut egui::Ui, w: f32, text: RichText) {
    ui.scope(|ui| {
        ui.set_max_width(w);
        ui_kit::line(ui, text);
    });
}
