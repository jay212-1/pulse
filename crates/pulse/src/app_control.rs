//! Waking computers and switching projectors from the window: the card of a device, and the actions
//! for an area, for ticked devices and for all. Everything goes through
//! [`App::act`]: only on a click, and not in Show mode.

use crate::app::{now_ms, App, Mode, Page};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit;
use egui::RichText;
use pulse_core::control::{self, Act, Action, Stage};
use pulse_core::model::{Device, DeviceKind, Id};
use pulse_core::pjlink::{self, Before, Command, Power, Reading};
use pulse_core::status::DeviceState;
use pulse_core::wol::Mac;
use std::collections::BTreeMap;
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
    confirm: Option<Confirm>,
}

/// Where the question stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Card,
    Monitor,
    Selected,
}

/// Switching off is asked about every time.
struct Confirm {
    projectors: Vec<Id>,
    place: Place,
    /// Asked here; anywhere else the question is gone.
    mode: Mode,
    page: Page,
}

/// Devices of a group, by what can be done to them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// Have a MAC address.
    pub wakeable: Vec<Id>,
    /// Of those, the ones that do not answer.
    pub asleep: Vec<Id>,
    /// Projectors with a PJLink check.
    pub projectors: Vec<Id>,
    /// Their inputs, as far as known, and who has them.
    pub inputs: BTreeMap<String, Vec<Id>>,
}

impl Group {
    fn is_empty(&self) -> bool {
        self.wakeable.is_empty() && self.projectors.is_empty()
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
                if d.projector().is_some() {
                    g.projectors.push(d.id);
                    let r = s.engine.device(d.id).map(|st| reading(d, st));
                    for i in r.into_iter().flat_map(|r| r.inputs) {
                        g.inputs.entry(i).or_default().push(d.id);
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
            if !g.wakeable.is_empty()
                && ui
                    .button("Wake computers")
                    .on_hover_text("Those with a MAC address that do not answer")
                    .clicked()
            {
                ui.close();
                self.wake(&g);
            }
            if g.projectors.is_empty() {
                return;
            }
            for (text, command) in [
                ("Projectors: power on", Command::Power(true)),
                ("Projectors: power off…", Command::Power(false)),
                ("Projectors: picture off", Command::Mute(true)),
                ("Projectors: picture on", Command::Mute(false)),
            ] {
                if ui.button(text).clicked() {
                    ui.close();
                    self.switch(g.projectors.clone(), command, Place::Monitor);
                }
            }
            for (i, ids) in &g.inputs {
                let text = format!("Projectors: input {}", pjlink::input(i));
                if ui.button(text).clicked() {
                    ui.close();
                    self.switch(ids.clone(), Command::Input(i.clone()), Place::Monitor);
                }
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
            if !g.wakeable.is_empty()
                && ui
                    .add(button(Icon::Power, "Wake").small())
                    .on_hover_text("Those with a MAC address that do not answer (Wake-on-LAN)")
                    .clicked()
            {
                self.wake(&g);
            }
            if g.projectors.is_empty() {
                return;
            }
            for (icon, text, command) in COMMANDS {
                if ui
                    .add(button(icon, text).small())
                    .on_hover_text("The projectors among them, over PJLink")
                    .clicked()
                {
                    self.switch(g.projectors.clone(), command, Place::Selected);
                }
            }
            if !g.inputs.is_empty() {
                egui::ComboBox::from_id_salt("projectors_input")
                    .selected_text("Input")
                    .show_ui(ui, |ui| {
                        for (i, ids) in &g.inputs {
                            if ui.selectable_label(false, pjlink::input(i)).clicked() {
                                let c = Command::Input(i.clone());
                                self.switch(ids.clone(), c, Place::Selected);
                            }
                        }
                    });
            }
        });
        self.confirm_off(ui, Place::Selected, &g.projectors);
    }

    /// A command to projectors; switching off is asked about first.
    fn switch(&mut self, projectors: Vec<Id>, command: Command, place: Place) {
        if self.mode != Mode::Show && command == Command::Power(false) {
            self.control.confirm = Some(Confirm {
                projectors,
                place,
                mode: self.mode,
                page: self.page,
            });
            return;
        }
        self.control.confirm = None;
        self.act(projectors, Act::Projector(command));
    }

    /// "Switch off …?", with the names. `shown`: who it may be about here.
    pub(crate) fn confirm_off(&mut self, ui: &mut egui::Ui, place: Place, shown: &[Id]) {
        let Some(c) = self.control.confirm.as_ref() else {
            return;
        };
        if c.mode != self.mode || c.page != self.page {
            self.control.confirm = None;
            return;
        }
        if c.place != place {
            return;
        }
        let ids = c.projectors.clone();
        if ids.iter().any(|id| !shown.contains(id)) {
            self.control.confirm = None;
            return;
        }
        let names: Vec<String> = self
            .profile()
            .map(|p| ids.iter().filter_map(|id| p.device(*id)))
            .into_iter()
            .flatten()
            .map(|d| d.name.clone())
            .collect();
        ui.add_space(6.0);
        ui_kit::banner(theme::WARN)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.label(match names.as_slice() {
                    [one] => format!("Switch off {one}?"),
                    _ => format!("Switch off {} projectors: {}?", ids.len(), names.join(", ")),
                });
                ui.label(ui_kit::meta(if names.len() == 1 {
                    "It has to cool down before it can be switched on again."
                } else {
                    "They have to cool down before they can be switched on again."
                }));
                look::flow(ui, |ui| {
                    if ui
                        .add(button(Icon::Power, "Switch off").danger().small())
                        .clicked()
                    {
                        self.control.confirm = None;
                        self.act(ids, Act::Projector(Command::Power(false)));
                    }
                    if ui.add(button(Icon::Close, "Cancel").small()).clicked() {
                        self.control.confirm = None;
                    }
                });
            });
        ui.add_space(6.0);
    }

    /// The card that switches a projector with a PJLink check.
    pub(crate) fn projector_panel(&mut self, ui: &mut egui::Ui, d: &Device, st: &DeviceState) {
        if d.projector().is_none() {
            return;
        }
        let locked = self.mode == Mode::Show;
        let r = reading(d, st);
        let asked = d
            .projector()
            .and_then(|c| st.checks.get(&c.id))
            .is_some_and(|c| c.last.is_some());
        let last = self.action(d.id).filter(|a| a.act != Act::Wake);
        let sending = last.as_ref().is_some_and(|a| a.stage == Stage::Sending);
        ui.add_space(10.0);
        look::group(ui, "Projector");
        ui_kit::card()
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(match r.power {
                        Some(Power::On) if r.picture_muted => "On, picture off",
                        Some(Power::On) => "On",
                        Some(Power::Standby) => "Off",
                        Some(Power::WarmingUp) => "Warming up",
                        Some(Power::Cooling) => "Cooling down",
                        None if !asked => "Not asked yet",
                        None => "Does not say whether it is on",
                    })
                    .strong(),
                );
                // Why it cannot be done now, if so.
                let why = |c: &Command| match pjlink::before(c, r.power) {
                    _ if locked => Some(LOCKED.to_string()),
                    _ if sending => Some("The last command is on its way".into()),
                    Before::Send => None,
                    Before::Fine(w) | Before::No(w) => Some(format!("Not now: {w}")),
                };
                let mut wanted = None;
                look::flow(ui, |ui| {
                    for (icon, text, command) in COMMANDS {
                        let no = why(&command);
                        if ui
                            .add_enabled(no.is_none(), button(icon, text).small())
                            .on_disabled_hover_text(no.unwrap_or_default())
                            .clicked()
                        {
                            wanted = Some(command);
                        }
                    }
                });
                if !r.inputs.is_empty() {
                    ui.horizontal(|ui| {
                        let l = ui.label(RichText::new("Input").color(theme::MUTED));
                        let no = why(&Command::Input(r.inputs[0].clone()));
                        ui.add_enabled_ui(no.is_none(), |ui| {
                            egui::ComboBox::from_id_salt(("projector_input", d.id))
                                .selected_text(if r.input.is_empty() { "–" } else { &r.input })
                                .show_ui(ui, |ui| {
                                    for i in &r.inputs {
                                        let name = pjlink::input(i);
                                        if ui.selectable_label(name == r.input, name).clicked() {
                                            wanted = Some(Command::Input(i.clone()));
                                        }
                                    }
                                })
                                .response
                                .labelled_by(l.id);
                        });
                    });
                }
                if let Some(c) = wanted {
                    self.switch(vec![d.id], c, Place::Card);
                }
                if let Some(a) = &last {
                    action_line(ui, a);
                }
                if matches!(r.power, Some(Power::WarmingUp | Power::Cooling)) {
                    ui.label(ui_kit::meta("It takes no commands until that is over."));
                }
                if locked {
                    ui.label(ui_kit::meta(LOCKED));
                }
            });
        self.confirm_off(ui, Place::Card, &[d.id]);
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

/// The commands with a button of their own.
const COMMANDS: [(Icon, &str, Command); 4] = [
    (Icon::Power, "Power on", Command::Power(true)),
    (Icon::Power, "Power off…", Command::Power(false)),
    (Icon::EyeOff, "Picture off", Command::Mute(true)),
    (Icon::Eye, "Picture on", Command::Mute(false)),
];

/// What the projector last said over PJLink.
fn reading(d: &Device, st: &DeviceState) -> Reading {
    d.projector()
        .and_then(|c| st.checks.get(&c.id)?.last.as_ref())
        .map(|r| Reading::from_raw(&r.raw))
        .unwrap_or_default()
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
