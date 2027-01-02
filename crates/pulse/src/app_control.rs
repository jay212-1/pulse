//! Waking computers from the window: the card of a device, and the actions
//! for an area, for ticked devices and for all. Everything goes through
//! [`App::act`]: only on a click, and not in Show mode.

use crate::app::{now_ms, App, Mode};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit;
use egui::RichText;
use pulse_core::control::{self, Act, Action, Stage};
use pulse_core::model::{Device, DeviceKind, Id};
use pulse_core::status::DeviceState;
use pulse_core::wol::Mac;
use std::net::Ipv4Addr;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// The table of neighbours is read again after so long, while it is shown.
const LOOK_AGAIN: Duration = Duration::from_secs(10);

const LOCKED: &str = "Locked in Show mode. Switch to Check or Diagnose.";

/// The MAC address the network shows for the device being looked at.
#[derive(Default)]
pub struct ControlState {
    /// Asked for this device at this address.
    asked: Option<(Id, String, Instant)>,
    rx: Option<Receiver<Option<Mac>>>,
    found: Option<Mac>,
}

/// Devices of a group, by what can be done to them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// Have a MAC address.
    pub wakeable: Vec<Id>,
    /// Of those, the ones that do not answer.
    pub asleep: Vec<Id>,
}

impl Group {
    fn is_empty(&self) -> bool {
        self.wakeable.is_empty()
    }
}

impl App {
    /// Do something to devices. The one way from the window to a device
    /// (beside NDI Screen's card); in Show mode it is locked.
    pub fn act(&mut self, devices: Vec<Id>, act: Act) {
        if self.mode == Mode::Show {
            self.say(LOCKED.into(), theme::WARN);
            return;
        }
        if let (false, Some(m)) = (devices.is_empty(), &self.monitor) {
            m.act(devices, act);
        }
    }

    /// What can be done to the devices `pick` chooses (not to ones switched
    /// off in the inventory).
    pub fn group(&self, pick: impl Fn(&Device) -> bool) -> Group {
        let Some(m) = &self.monitor else {
            return Group::default();
        };
        m.with(|s| {
            let mut g = Group::default();
            for d in s.profile.devices.iter().filter(|d| d.enabled && pick(d)) {
                if control::can_wake(d) {
                    g.wakeable.push(d.id);
                    let awake = s
                        .engine
                        .device(d.id)
                        .is_some_and(|st| control::answers(d, st, 0));
                    if !awake {
                        g.asleep.push(d.id);
                    }
                }
            }
            g
        })
    }

    /// Wake the ones that do not answer, and say how many.
    fn wake(&mut self, g: &Group) {
        let n = g.asleep.len();
        let of = g.wakeable.len();
        let text = match n {
            0 => "Nothing to wake: every computer with a MAC address answers.".into(),
            _ if n == of => format!("Waking {n} computer{}", if n == 1 { "" } else { "s" }),
            _ => format!("Waking {n} of {of} computers, the others answer"),
        };
        self.act(g.asleep.clone(), Act::Wake);
        if self.mode != Mode::Show {
            self.say(text, theme::MUTED);
        }
    }

    /// "Wake all" on the monitor page; nothing if no device has a MAC address.
    pub(crate) fn wake_all_button(&mut self, ui: &mut egui::Ui, g: &Group, small: bool) {
        if g.wakeable.is_empty() {
            return;
        }
        let b = if small {
            icon_only(Icon::Power, "Wake all")
        } else {
            button(Icon::Power, "Wake all")
        };
        if ui
            .add(b.small())
            .on_hover_text(
                "Wakes every computer with a MAC address that does not answer (Wake-on-LAN)",
            )
            .clicked()
        {
            self.wake(g);
        }
    }

    /// What can be done to all devices of an area, behind a button at its title.
    pub(crate) fn area_actions(&mut self, ui: &mut egui::Ui, area: &str) {
        let g = self.group(|d| d.area == area);
        if g.is_empty() {
            return;
        }
        let name = if area.trim().is_empty() {
            "(no area)"
        } else {
            area
        };
        let b = icon_only(Icon::Power, format!("Actions for {name}"));
        look::menu(ui, b.quiet().small(), |ui| {
            if ui
                .button("Wake computers")
                .on_hover_text("Those with a MAC address that do not answer")
                .clicked()
            {
                ui.close();
                self.wake(&g);
            }
        });
    }

    /// What can be done to the ticked devices.
    pub(crate) fn selected_actions(&mut self, ui: &mut egui::Ui, ids: &[Id]) {
        let g = self.group(|d| ids.contains(&d.id));
        if g.is_empty() {
            return;
        }
        ui.add_space(8.0);
        look::group(ui, "Do now");
        look::flow(ui, |ui| {
            if ui
                .add(button(Icon::Power, "Wake").small())
                .on_hover_text("Those with a MAC address that do not answer (Wake-on-LAN)")
                .clicked()
            {
                self.wake(&g);
            }
        });
    }

    /// The last action on a device.
    fn action(&self, id: Id) -> Option<Action> {
        self.monitor
            .as_ref()
            .and_then(|m| m.with(|s| s.actions.get(&id).cloned()))
    }

    /// The card that wakes a device. Shown for computers, and for anything
    /// with a MAC address.
    pub(crate) fn wake_panel(&mut self, ui: &mut egui::Ui, d: &Device, st: &DeviceState) {
        let computer = matches!(d.kind, DeviceKind::Computer | DeviceKind::NdiPlayer);
        if !computer && d.mac.trim().is_empty() {
            return;
        }
        let locked = self.mode == Mode::Show;
        let mac = Mac::parse(&d.mac);
        let last = self.action(d.id).filter(|a| a.act == Act::Wake);
        ui.add_space(10.0);
        look::group(ui, "Wake over the network");
        ui_kit::card()
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let waiting = last.as_ref().is_some_and(Action::running);
                    if ui
                        .add_enabled(
                            mac.is_some() && !locked && !waiting,
                            button(Icon::Power, "Wake").small(),
                        )
                        .on_hover_text("Sends the computer a magic packet (Wake-on-LAN)")
                        .on_disabled_hover_text(if locked {
                            LOCKED
                        } else if waiting {
                            "Waiting for it to answer"
                        } else {
                            "Needs the device's MAC address"
                        })
                        .clicked()
                    {
                        self.act(vec![d.id], Act::Wake);
                    }
                    if waiting {
                        ui.spinner();
                    }
                    match mac {
                        Some(m) => ui.label(ui_kit::mono(m.to_string()).color(theme::MUTED)),
                        None if d.mac.trim().is_empty() => {
                            ui.label(RichText::new("No MAC address yet").color(theme::MUTED))
                        }
                        None => ui.label(
                            RichText::new(format!("{} is no MAC address", d.mac.trim()))
                                .color(theme::WARN),
                        ),
                    };
                });
                if let Some(a) = &last {
                    action_line(ui, a);
                }
                if let Some(found) = self.suggested_mac(ui.ctx(), d, st) {
                    self.mac_suggestion(ui, d, found);
                }
                if locked {
                    ui.label(ui_kit::meta(LOCKED));
                }
            });
    }

    /// Takes over what the network shows, on a click.
    pub(crate) fn mac_suggestion(&mut self, ui: &mut egui::Ui, d: &Device, found: Mac) {
        look::flow(ui, |ui| {
            ui.label(ui_kit::meta(format!("The network shows {found}")));
            if ui
                .add(button(Icon::Check, "Use this MAC").quiet().small())
                .on_hover_text("Puts it into the inventory")
                .clicked()
            {
                let id = d.id;
                self.edit(|p| {
                    if let Some(d) = p.device_mut(id) {
                        d.mac = found.to_string();
                    }
                });
            }
        });
    }

    /// The MAC address in this computer's table of neighbours, if the device
    /// has answered and its MAC is not entered (or another one is).
    pub(crate) fn suggested_mac(
        &mut self,
        ctx: &egui::Context,
        d: &Device,
        st: &DeviceState,
    ) -> Option<Mac> {
        let here = d
            .address
            .trim()
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
        if st.last_seen.is_none() || d.address.trim().is_empty() || here {
            return None;
        }
        let c = &mut self.control;
        if let Some(got) = c.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            c.rx = None;
            c.found = got;
        }
        let same = c
            .asked
            .as_ref()
            .is_some_and(|(id, a, _)| *id == d.id && *a == d.address);
        if !same {
            c.found = None;
        }
        let due = c
            .asked
            .as_ref()
            .is_none_or(|(_, _, t)| t.elapsed() > LOOK_AGAIN);
        if !same || (due && c.rx.is_none()) {
            c.asked = Some((d.id, d.address.clone(), Instant::now()));
            let (tx, rx) = channel();
            let (address, table, ctx) = (d.address.clone(), self.neighbours, ctx.clone());
            let started = std::thread::Builder::new()
                .name("pulse-neighbours".into())
                .spawn(move || {
                    let _ = tx.send(pulse_net::neighbours::mac_of(&address, &table()));
                    ctx.request_repaint();
                });
            c.rx = started.is_ok().then_some(rx);
        }
        c.found.filter(|m| Mac::parse(&d.mac) != Some(*m))
    }
}

/// How an action goes, or how it ended.
fn action_line(ui: &mut egui::Ui, a: &Action) {
    let now = now_ms();
    let color = match a.stage {
        Stage::Failed => theme::WARN,
        Stage::Done => theme::TEXT,
        _ => theme::ACCENT,
    };
    let mut text = a.line(now);
    if !a.running() {
        text = format!("{} {text}", crate::app::when(now, a.at));
    }
    ui.label(RichText::new(text).color(color));
}

/// Reads this computer's table of neighbours.
pub type Neighbours = fn() -> Vec<(Ipv4Addr, Mac)>;
