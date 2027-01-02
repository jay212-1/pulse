//! The inventory editor: a list of all devices (several can be selected,
//! for bulk changes), and for one device its fields, hysteresis and checks.
//! Every change goes to the monitor at once and is saved shortly after.

use crate::app::{App, Page};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{self, c as col, r as rad, ts};
use egui::{vec2, RichText, Sense};
use pulse_core::model::{
    Check, CheckKind, ConsoleModel, Criticality, Device, DeviceKind, Id, Profile, AREAS,
};
use pulse_core::timecode::Source;
use pulse_core::wol::Mac;
use pulse_core::Preset;
use pulse_core::Status;
use pulse_net::Nic;
use sm_timecode::FrameRate;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct InventoryState {
    pub selection: BTreeSet<Id>,
    /// "Delete …?" is asked.
    pub confirm_delete: bool,
    /// Area typed for the selected devices.
    pub bulk_area: String,
}

impl InventoryState {
    pub fn select_only(&mut self, id: Id) {
        self.selection.clear();
        self.selection.insert(id);
        self.confirm_delete = false;
    }
}

/// The areas to choose from: the usual ones and the profile's own.
fn area_choices(p: &Profile) -> Vec<String> {
    let mut out: Vec<String> = AREAS.iter().map(|a| a.to_string()).collect();
    for a in p.areas() {
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

impl App {
    pub(crate) fn inventory_page(&mut self, ui: &mut egui::Ui) {
        let Some(profile) = self.profile().cloned() else {
            return;
        };
        let statuses: Vec<(Id, Status)> = self
            .monitor
            .as_ref()
            .map(|m| {
                m.with(|s| {
                    s.profile
                        .devices
                        .iter()
                        .map(|d| {
                            (
                                d.id,
                                s.engine.device(d.id).map(|x| x.status).unwrap_or_default(),
                            )
                        })
                        .collect()
                })
            })
            .unwrap_or_default();
        self.inventory
            .selection
            .retain(|id| profile.device(*id).is_some());

        let n = profile.devices.len();
        look::page(
            ui,
            Page::Inventory.icon(),
            "Inventory",
            &format!("{n} device{}", if n == 1 { "" } else { "s" }),
        );
        self.inventory_toolbar(ui, &profile);
        ui.add_space(8.0);

        let editor_w = 420.0_f32.min(ui.available_width() * 0.45);
        egui::Panel::right("inventory_editor")
            .resizable(false)
            .exact_size(editor_w)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 14,
                ..Default::default()
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("inventory_editor_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.inventory_editor(ui, &profile));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("inventory_list")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.inventory_list(ui, &profile, &statuses));
            });
    }

    fn inventory_toolbar(&mut self, ui: &mut egui::Ui, profile: &Profile) {
        let sel: Vec<Id> = self.inventory.selection.iter().copied().collect();
        look::flow(ui, |ui| {
            let b = button(Icon::Plus, "Add device").primary();
            look::menu(ui, b, |ui| {
                for k in DeviceKind::ALL {
                    if ui.button(k.label()).clicked() {
                        ui.close();
                        let mut new = 0;
                        self.edit(|p| {
                            new = p.add_device(k, &format!("New {}", k.label().to_lowercase()), "")
                        });
                        if new != 0 {
                            self.inventory.select_only(new);
                        }
                    }
                }
            });
            look::menu(ui, button(Icon::Plus, "Add from preset"), |ui| {
                for pr in Preset::ALL {
                    if ui.button(pr.label()).on_hover_text(pr.hint()).clicked() {
                        ui.close();
                        let mut new = 0;
                        self.edit(|p| new = p.add_preset(pr, pr.default_name(), ""));
                        if new != 0 {
                            self.inventory.select_only(new);
                        }
                    }
                }
            });
            if ui
                .add(button(Icon::Import, "Import from Blueprint…"))
                .on_hover_text("Take over the devices of a Showtime exchange file (Blueprint: Production > Export exchange file). Devices already here only get what they lack.")
                .clicked()
            {
                self.import_exchange(None);
            }
        });
        ui.add_space(6.0);
        // What is done with the devices that are ticked.
        look::flow(ui, |ui| {
            let any = !sel.is_empty();
            if ui
                .add_enabled(
                    !profile.devices.is_empty(),
                    button(Icon::Check, "Select all").quiet().small(),
                )
                .clicked()
            {
                self.inventory.selection = profile.devices.iter().map(|d| d.id).collect();
            }
            if ui
                .add_enabled(any, button(Icon::Close, "Select none").quiet().small())
                .clicked()
            {
                self.inventory.selection.clear();
                self.inventory.confirm_delete = false;
            }
            if ui
                .add_enabled(any, button(Icon::Duplicate, "Duplicate").quiet().small())
                .on_hover_text("A copy of each selected device, with its checks")
                .clicked()
            {
                let mut made = Vec::new();
                self.edit(|p| {
                    for id in &sel {
                        if let Some(n) = p.duplicate(*id) {
                            made.push(n);
                        }
                    }
                });
                self.inventory.selection = made.into_iter().collect();
            }
            if ui
                .add_enabled(any, button(Icon::Trash, "Delete…").quiet().small())
                .clicked()
            {
                self.inventory.confirm_delete = true;
            }
        });
        if self.inventory.confirm_delete && !sel.is_empty() {
            ui.add_space(6.0);
            ui_kit::banner(theme::ERROR)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let n = sel.len();
                        ui.label(format!(
                            "Delete {n} device{} with their checks?",
                            if n == 1 { "" } else { "s" }
                        ));
                        if ui
                            .add(button(Icon::Trash, "Delete").danger().small())
                            .clicked()
                        {
                            self.edit(|p| p.devices.retain(|d| !sel.contains(&d.id)));
                            if self.selected.is_some_and(|s| sel.contains(&s)) {
                                self.selected = None;
                            }
                            self.inventory.selection.clear();
                            self.inventory.confirm_delete = false;
                        }
                        if ui.add(button(Icon::Close, "Cancel").small()).clicked() {
                            self.inventory.confirm_delete = false;
                        }
                    });
                });
        }
    }

    fn inventory_list(&mut self, ui: &mut egui::Ui, profile: &Profile, statuses: &[(Id, Status)]) {
        if profile.devices.is_empty() {
            look::empty(
                ui,
                Icon::Table,
                "No devices yet",
                "Add them one by one, or from a preset with its checks.",
            );
            return;
        }
        let mut click: Option<(Id, bool)> = None;
        let mut toggle: Option<Id> = None;
        // Narrow: kind and area only in the editor; the checks always take what is left, cut with "…".
        let width = ui.available_width();
        let wide = width >= 620.0;
        let narrow = width < 470.0;
        // Row 0 is the head.
        let marked: Vec<bool> = std::iter::once(false)
            .chain(
                profile
                    .devices
                    .iter()
                    .map(|d| self.inventory.selection.contains(&d.id)),
            )
            .collect();
        egui::Grid::new("inventory_grid")
            .with_row_color(move |row, _| match marked.get(row) {
                Some(true) => Some(theme::SELECT),
                _ if row > 0 && row % 2 == 0 => Some(theme::PANEL),
                _ => None,
            })
            .min_col_width(18.0)
            .num_columns(if wide {
                9
            } else if narrow {
                5
            } else {
                7
            })
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                let heads: &[&str] = if wide {
                    &[
                        "",
                        "",
                        "Name",
                        "Kind",
                        "Area",
                        "Address",
                        "Criticality",
                        "On",
                        "Checks",
                    ]
                } else if narrow {
                    &["", "", "Name", "Address", "Checks"]
                } else {
                    &["", "", "Name", "Address", "Criticality", "On", "Checks"]
                };
                for h in heads {
                    ui.label(ui_kit::meta(*h));
                }
                ui.end_row();
                for d in &profile.devices {
                    let on = self.inventory.selection.contains(&d.id);
                    let mut c = on;
                    if look::tick_only(ui, &mut c, &format!("Select {}", d.name))
                        .on_hover_text("Select for bulk changes")
                        .changed()
                    {
                        toggle = Some(d.id);
                    }
                    let st = statuses
                        .iter()
                        .find(|(id, _)| *id == d.id)
                        .map(|(_, s)| *s)
                        .unwrap_or_default();
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    theme::status_symbol(ui.painter(), r, st);
                    let name = if d.name.trim().is_empty() {
                        "(no name)"
                    } else {
                        &d.name
                    };
                    let r = ui
                        .scope(|ui| {
                            ui.set_max_width(if wide { 180.0 } else { 140.0 });
                            ui.add(
                                egui::Button::new(ui_kit::strong(name))
                                    .frame(false)
                                    .truncate(),
                            )
                        })
                        .inner
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.clicked() {
                        let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                        click = Some((d.id, add));
                    }
                    if wide {
                        ui.label(d.kind.label());
                        // Its own room: a cut label alone leaves the column almost none.
                        ui.scope(|ui| {
                            ui.set_max_width(110.0);
                            let cut = ui.painter().layout_no_wrap(
                                d.area.clone(),
                                egui::FontId::proportional(ts::BODY),
                                theme::TEXT,
                            );
                            ui.set_min_width(cut.size().x.min(110.0));
                            ui.add(egui::Label::new(&d.area).truncate());
                        });
                    }
                    ui.label(RichText::new(&d.address).monospace());
                    if !narrow {
                        ui.label(d.criticality.label());
                    }
                    let checks: Vec<String> = d
                        .checks
                        .iter()
                        .filter(|c| c.enabled)
                        .map(|c| c.kind.label())
                        .collect();
                    if !narrow {
                        ui.label(if d.enabled { "yes" } else { "no" });
                    }
                    ui.add(egui::Label::new(RichText::new(checks.join(", ")).small()).truncate());
                    ui.end_row();
                }
            });
        if let Some(id) = toggle {
            if !self.inventory.selection.remove(&id) {
                self.inventory.selection.insert(id);
            }
            self.inventory.confirm_delete = false;
        }
        if let Some((id, add)) = click {
            if add {
                if !self.inventory.selection.remove(&id) {
                    self.inventory.selection.insert(id);
                }
            } else {
                self.inventory.select_only(id);
            }
        }
    }

    fn inventory_editor(&mut self, ui: &mut egui::Ui, profile: &Profile) {
        let sel: Vec<Id> = self.inventory.selection.iter().copied().collect();
        match sel.as_slice() {
            [] => {
                look::group(ui, "Edit");
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Click a device to edit it, or tick several to change them together.",
                    )
                    .color(theme::MUTED),
                );
            }
            [id] => {
                if let Some(d) = profile.device(*id) {
                    let mut d = d.clone();
                    let nics = self.nics();
                    device_form(ui, &mut d, profile, &nics);
                    let state = self
                        .monitor
                        .as_ref()
                        .and_then(|m| m.with(|s| s.engine.device(*id).cloned()));
                    let found = state.and_then(|st| self.suggested_mac(ui.ctx(), &d, &st));
                    if profile.device(*id) != Some(&d) {
                        self.edit(|p| {
                            if let Some(x) = p.device_mut(d.id) {
                                *x = d;
                            }
                        });
                    }
                    if let (Some(found), Some(d)) =
                        (found, self.profile().and_then(|p| p.device(*id)).cloned())
                    {
                        ui.add_space(6.0);
                        self.mac_suggestion(ui, &d, found);
                    }
                    ui.add_space(10.0);
                    self.check_list(ui, *id, profile);
                }
            }
            many => self.bulk_form(ui, many, profile),
        }
    }

    fn check_list(&mut self, ui: &mut egui::Ui, id: Id, profile: &Profile) {
        let Some(d) = profile.device(id) else { return };
        // Beside the title: at hand however many checks there are.
        ui.horizontal(|ui| {
            look::group(ui, "Checks");
            ui.add_space(8.0);
            look::menu(ui, button(Icon::Plus, "Add check").small(), |ui| {
                for k in CheckKind::templates() {
                    if ui
                        .button(k.kind_label())
                        .on_hover_text(check_hint(&k))
                        .clicked()
                    {
                        ui.close();
                        self.edit(|p| {
                            p.add_check(id, k.clone());
                        });
                    }
                }
            });
        });
        let nics = self.nics();
        let mut remove = None;
        for c in &d.checks {
            let mut c2 = c.clone();
            let gone = check_form(ui, &mut c2, &nics);
            if gone {
                remove = Some(c.id);
            } else if c2 != *c {
                self.edit(|p| {
                    if let Some(x) = p
                        .device_mut(id)
                        .and_then(|d| d.checks.iter_mut().find(|x| x.id == c2.id))
                    {
                        *x = c2;
                    }
                });
            }
        }
        if let Some(cid) = remove {
            self.edit(|p| {
                if let Some(d) = p.device_mut(id) {
                    d.checks.retain(|c| c.id != cid);
                }
            });
        }
    }

    fn bulk_form(&mut self, ui: &mut egui::Ui, sel: &[Id], profile: &Profile) {
        ui.label(
            RichText::new(format!("{} devices selected", sel.len()))
                .size(ts::TITLE)
                .color(col::TEXT_STRONG),
        );
        ui.label(RichText::new("Changes apply to all of them.").color(theme::MUTED));
        self.selected_actions(ui, sel);
        ui.add_space(10.0);
        let apply = |app: &mut App, f: &dyn Fn(&mut Device)| {
            app.edit(|p| {
                for d in p.devices.iter_mut().filter(|d| sel.contains(&d.id)) {
                    f(d);
                }
            });
        };
        look::group(ui, "Area");
        look::flow(ui, |ui| {
            let mut pick = None;
            egui::ComboBox::from_id_salt("bulk_area")
                .selected_text("Choose")
                .width(90.0)
                .show_ui(ui, |ui| {
                    for a in area_choices(profile) {
                        if ui.selectable_label(false, &a).clicked() {
                            pick = Some(a);
                        }
                    }
                });
            if let Some(a) = pick {
                apply(self, &|d| d.area = a.clone());
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.inventory.bulk_area)
                    .hint_text("Other area")
                    .desired_width(100.0),
            );
            let a = self.inventory.bulk_area.trim().to_string();
            if ui
                .add_enabled(!a.is_empty(), button(Icon::Check, "Set area").small())
                .clicked()
            {
                apply(self, &|d| d.area = a.clone());
                self.inventory.bulk_area.clear();
            }
        });
        ui.add_space(8.0);
        look::group(ui, "Criticality");
        look::flow(ui, |ui| {
            for c in Criticality::ALL {
                if ui
                    .add(button(criticality_icon(c), c.label()).small())
                    .clicked()
                {
                    apply(self, &|d| d.criticality = c);
                }
            }
        });
        ui.add_space(8.0);
        look::group(ui, "Checking");
        look::flow(ui, |ui| {
            if ui.add(button(Icon::Eye, "Enable").small()).clicked() {
                apply(self, &|d| d.enabled = true);
            }
            if ui
                .add(button(Icon::EyeOff, "Disable").small())
                .on_hover_text("Not checked, grey, never colours the light")
                .clicked()
            {
                apply(self, &|d| d.enabled = false);
            }
        });
        if switches(profile).next().is_some() {
            ui.add_space(8.0);
            look::group(ui, "Behind (connected to)");
            look::flow(ui, |ui| {
                if ui.add(button(Icon::Close, "Nothing").small()).clicked() {
                    apply(self, &|d| d.behind = None);
                }
                for s in switches(profile) {
                    if ui
                        .add(button(Icon::Network, s.name.as_str()).small())
                        .clicked()
                    {
                        apply(self, &|d| d.behind = (d.id != s.id).then_some(s.id));
                    }
                }
            });
        }
        ui.add_space(8.0);
        look::group(ui, "Limits of all their checks");
        look::flow(ui, |ui| {
            if ui
                .add(button(Icon::Link, "Wired").small())
                .on_hover_text("Strict: a cable answers fast and loses nothing")
                .clicked()
            {
                apply(self, &|d| {
                    d.checks
                        .iter_mut()
                        .for_each(|c| c.thresholds = pulse_core::model::Thresholds::wired())
                });
            }
            if ui
                .add(button(Icon::Pulse, "Wi-Fi").small())
                .on_hover_text("Tolerant: radio is slower and loses a packet now and then")
                .clicked()
            {
                apply(self, &|d| {
                    d.checks
                        .iter_mut()
                        .for_each(|c| c.thresholds = pulse_core::model::Thresholds::wifi())
                });
            }
        });
    }
}

/// What devices can be behind of.
fn switches(p: &Profile) -> impl Iterator<Item = &Device> {
    p.devices.iter().filter(|d| {
        matches!(
            d.kind,
            DeviceKind::Switch | DeviceKind::AccessPoint | DeviceKind::Router
        )
    })
}

fn criticality_icon(c: Criticality) -> Icon {
    match c {
        Criticality::Critical => Icon::Warning,
        Criticality::Important => Icon::Flag,
        Criticality::Optional => Icon::Info,
    }
}

/// The fields of one device.
fn device_form(ui: &mut egui::Ui, d: &mut Device, profile: &Profile, nics: &[Nic]) {
    ui_kit::line(
        ui,
        RichText::new(if d.name.is_empty() { "Device" } else { &d.name })
            .size(ts::TITLE)
            .color(col::TEXT_STRONG),
    );
    ui.add_space(6.0);
    // Beside the words on the left.
    let room = ui.available_width() - 88.0;
    egui::Grid::new(("device_form", d.id))
        .num_columns(2)
        .spacing([12.0, 8.0])
        .min_col_width(74.0)
        .show(ui, |ui| {
            let l = ui.label(RichText::new("Name").color(theme::MUTED));
            ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(220.0)).labelled_by(l.id);
            ui.end_row();
            ui.label(RichText::new("Kind").color(theme::MUTED));
            egui::ComboBox::from_id_salt(("kind", d.id))
                .selected_text(d.kind.label())
                .show_ui(ui, |ui| {
                    for k in DeviceKind::ALL {
                        ui.selectable_value(&mut d.kind, k, k.label());
                    }
                });
            ui.end_row();
            ui.label(RichText::new("Area").color(theme::MUTED));
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("area", d.id))
                    .selected_text(d.area.clone())
                    .show_ui(ui, |ui| {
                        for a in area_choices(profile) {
                            let v = a.clone();
                            ui.selectable_value(&mut d.area, v, a);
                        }
                    });
                ui.add(egui::TextEdit::singleline(&mut d.area).desired_width(100.0).hint_text("or type"));
            });
            ui.end_row();
            let l = ui.label(RichText::new("Address").color(theme::MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut d.address)
                    .hint_text("IP address or host name")
                    .desired_width(220.0)
                    .font(egui::TextStyle::Monospace),
            )
            .labelled_by(l.id);
            ui.end_row();
            let l = ui.label(RichText::new("MAC").color(theme::MUTED));
            ui.vertical(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut d.mac)
                        .hint_text("optional, to wake it")
                        .desired_width(220.0)
                        .font(egui::TextStyle::Monospace),
                )
                .labelled_by(l.id)
                .on_hover_text("With its MAC address Pulse can wake a computer over the network (Wake-on-LAN)");
                if !d.mac.trim().is_empty() && Mac::parse(&d.mac).is_none() {
                    ui.label(ui_kit::meta("No MAC address, like 00:1B:21:0A:BC:05").color(theme::WARN));
                }
            });
            ui.end_row();
            ui.label(RichText::new("Interface").color(theme::MUTED));
            interface_choice(ui, ("iface", d.id), &mut d.interface, nics, "The system's choice")
                .on_hover_text("Network interface to check from. If it is down, the checks say so instead of turning red.");
            ui.end_row();
            ui.label(RichText::new("Criticality").color(theme::MUTED));
            egui::ComboBox::from_id_salt(("criticality", d.id))
                .selected_text(d.criticality.label())
                .show_ui(ui, |ui| {
                    for c in Criticality::ALL {
                        ui.selectable_value(&mut d.criticality, c, c.label());
                    }
                })
                .response
            .on_hover_text("Critical down: red. Important down or critical degraded: yellow. Optional: at most yellow.");
            ui.end_row();
            ui.label(RichText::new("Behind").color(theme::MUTED));
            let name = |id: Id| profile.device(id).map(|x| x.name.clone());
            egui::ComboBox::from_id_salt(("behind", d.id))
                .selected_text(d.behind.and_then(name).unwrap_or_else(|| "Nothing".into()))
                .truncate()
                .width(room.min(200.0))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut d.behind, None, "Nothing");
                    for s in switches(profile).filter(|s| s.id != d.id) {
                        ui.selectable_value(&mut d.behind, Some(s.id), &s.name);
                    }
                })
                .response
                .on_hover_text("The switch or access point it is connected to. When that is down, Pulse raises one alarm there instead of one per device.");
            ui.end_row();
            ui.label(RichText::new("Checked").color(theme::MUTED));
            look::tick(ui, &mut d.enabled, "Enabled");
            ui.end_row();
            ui.label(RichText::new("Debounce").color(theme::MUTED));
            ui.vertical(|ui| {
                let red = |ui: &mut egui::Ui, d: &mut Device| {
                    ui.label("red after");
                    ui.add(egui::DragValue::new(&mut d.hysteresis.fail_after).range(1..=20));
                };
                let green = |ui: &mut egui::Ui, d: &mut Device| {
                    ui.add(egui::DragValue::new(&mut d.hysteresis.ok_after).range(1..=20));
                };
                if room > 290.0 {
                    ui.horizontal(|ui| {
                        red(ui, d);
                        ui.label("failures, green after");
                        green(ui, d);
                    });
                } else {
                    ui.horizontal(|ui| {
                        red(ui, d);
                        ui.label("failures");
                    });
                    ui.horizontal(|ui| {
                        ui.label("green after");
                        green(ui, d);
                    });
                }
            });
            ui.end_row();
            ui.label(RichText::new("Notes").color(theme::MUTED));
            ui.add(egui::TextEdit::multiline(&mut d.notes).desired_rows(2).desired_width(220.0));
            ui.end_row();
        });
}

/// Pick an interface of this computer (or none); one that is gone stays listed.
fn interface_choice(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut String,
    nics: &[Nic],
    none: &str,
) -> egui::Response {
    let shown = if value.is_empty() {
        none.to_string()
    } else {
        match nics.iter().find(|n| n.name == *value) {
            Some(n) => n.label(),
            None => format!("{value} (not found)"),
        }
    };
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .truncate()
        .width(ui.available_width().min(200.0))
        .show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), none);
            for n in nics.iter().filter(|n| n.up) {
                ui.selectable_value(value, n.name.clone(), n.label());
            }
        })
        .response
}

/// What a kind of check does, for the hover text.
fn check_hint(k: &CheckKind) -> &'static str {
    match k {
        CheckKind::Ping => "ICMP echo: reachable, latency, jitter, loss",
        CheckKind::Tcp { .. } => "Opens a connection and closes it again at once; nothing is sent",
        CheckKind::Console { .. } => {
            "Asks the desk who it is (X32/M32, X Air, Wing); changes nothing"
        }
        CheckKind::ArtNetNode => "The node answers ArtPoll",
        CheckKind::ArtNetUniverse { .. } => {
            "DMX frames of a universe arrive, fast enough, from one sender"
        }
        CheckKind::Mdns { .. } => "The device announces a service (Dante: _netaudio-arc._udp)",
        CheckKind::Ndi { .. } => "The NDI source is announced and its port accepts connections",
        CheckKind::Interface { .. } => "A network interface of this computer is up",
        CheckKind::SacnUniverse { .. } => {
            "sACN (E1.31) frames of a universe arrive, fast enough; a backup at a lower priority is fine"
        }
        CheckKind::Snmp { .. } => {
            "Asks the switch over SNMP v2c (read-only): name, uptime, and a port's link and errors"
        }
        CheckKind::SwitchPorts { .. } => {
            "Reads all ports of the switch over SNMP v2c (read-only): load, speed, errors, power over Ethernet"
        }
        CheckKind::Agent { .. } => {
            "Asks Pulse Agent on the computer: CPU, memory, free disk, and that the named programs run"
        }
        CheckKind::ShowMaster { .. } => {
            "Asks Show Master (1.8.0 or newer) whether it is ready: audio files, audio device, dropouts, link; with a main computer's address also whether both run the same show"
        }
        CheckKind::NdiPlayer { .. } => {
            "Asks NDI Screen on the computer whether its source is on the display; choose source and display in the detail panel"
        }
        CheckKind::PjLink { .. } => {
            "Asks the projector over PJLink: on or standby, faults, lamp hours, input; switch it in the detail panel"
        }
        CheckKind::Timecode { .. } => {
            "Listens to MTC (joins the RTP-MIDI session at the device's address) or LTC on an audio input: frame rate, dropouts, jumps"
        }
    }
}

/// One check's settings; true if it should be removed.
fn check_form(ui: &mut egui::Ui, c: &mut Check, nics: &[Nic]) -> bool {
    let mut remove = false;
    ui_kit::card()
        .corner_radius(rad::M)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let small = ui.available_width() < 340.0;
            let ticks = |ui: &mut egui::Ui, c: &mut Check| {
                look::tick(ui, &mut c.enabled, "on");
                look::tick(ui, &mut c.critical, "critical")
                    .on_hover_text("Down here means the device is down (otherwise only degraded while other checks pass)");
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(c.kind.kind_label()).strong())
                    .on_hover_text(check_hint(&c.kind));
                match &mut c.kind {
                    CheckKind::Tcp { port } => {
                        ui.add(egui::DragValue::new(port).range(1..=65535));
                    }
                    CheckKind::Console { model, .. } => {
                        egui::ComboBox::from_id_salt(("console", c.id))
                            .selected_text(model.label())
                            .show_ui(ui, |ui| {
                                for m in ConsoleModel::ALL {
                                    ui.selectable_value(model, m, m.label());
                                }
                            });
                    }
                    _ => {}
                }
                if !small {
                    ticks(ui, c);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(icon_only(Icon::Trash, "Remove this check").quiet().small())
                        .clicked()
                    {
                        remove = true;
                    }
                });
            });
            if small {
                ui.horizontal(|ui| ticks(ui, c));
            }
            match &mut c.kind {
                CheckKind::ArtNetUniverse { universe, min_fps } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("universe").color(theme::MUTED));
                        ui.add(egui::DragValue::new(universe).range(0..=32767));
                        ui.label(RichText::new(pulse_core::artnet::universe_label(*universe)).small().color(theme::MUTED));
                        ui.label(RichText::new("at least").color(theme::MUTED));
                        ui.add(egui::DragValue::new(min_fps).range(1.0..=44.0).speed(0.5).suffix(" fps"));
                    });
                }
                CheckKind::Mdns { service, instance } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("service").color(theme::MUTED));
                        ui.add(egui::TextEdit::singleline(service).desired_width(150.0).font(egui::TextStyle::Monospace));
                        ui.label(RichText::new("name").color(theme::MUTED));
                        ui.add(egui::TextEdit::singleline(instance).hint_text("any at this address").desired_width(140.0));
                    });
                }
                CheckKind::Ndi { source } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("source").color(theme::MUTED));
                        ui.add(egui::TextEdit::singleline(source).hint_text("any at this address, or MACHINE (Name)").desired_width(260.0));
                    });
                }
                CheckKind::Interface { name } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("interface").color(theme::MUTED));
                        interface_choice(ui, ("check_iface", c.id), name, nics, "The device's interface");
                    });
                }
                CheckKind::SacnUniverse { universe, min_fps } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("universe").color(theme::MUTED));
                        ui.add(egui::DragValue::new(universe).range(1..=pulse_core::sacn::MAX_UNIVERSE));
                        ui.label(RichText::new("at least").color(theme::MUTED));
                        ui.add(egui::DragValue::new(min_fps).range(1.0..=44.0).speed(0.5).suffix(" fps"));
                    });
                }
                CheckKind::Snmp { community, if_index, .. } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("community").color(theme::MUTED));
                        ui.add(egui::TextEdit::singleline(community).desired_width(110.0).font(egui::TextStyle::Monospace));
                        ui.label(RichText::new("port").color(theme::MUTED));
                        ui.add(egui::DragValue::new(if_index).range(0..=100_000))
                            .on_hover_text("The switch's interface number (ifIndex); 0: only the switch itself");
                        if *if_index == 0 {
                            ui.label(RichText::new("switch only").small().color(theme::MUTED));
                        }
                    });
                }
                CheckKind::SwitchPorts { community, gigabit, max_load, .. } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("community").color(theme::MUTED));
                        ui.add(egui::TextEdit::singleline(community).desired_width(110.0).font(egui::TextStyle::Monospace));
                        ui.label(RichText::new("yellow over").color(theme::MUTED));
                        ui.add(egui::DragValue::new(max_load).range(1.0..=100.0).speed(0.5).suffix(" % load"));
                    });
                    look::flow(ui, |ui| {
                        let l = ui.label(RichText::new("must have 1 Gbit/s").color(theme::MUTED));
                        ui.add(egui::TextEdit::singleline(gigabit).hint_text("ports, e.g. 1-8, 24").desired_width(160.0))
                            .labelled_by(l.id)
                            .on_hover_text("These ports must be up at 1 Gbit/s or more (numbers as in the raw data of the check). Others at 100 Mbit/s are only mentioned.");
                    });
                }
                CheckKind::Agent { processes, min_free_gb, .. } => {
                    look::flow(ui, |ui| {
                        ui.label(RichText::new("programs").color(theme::MUTED));
                        let mut text = processes.join(",");
                        if ui
                            .add(egui::TextEdit::singleline(&mut text).hint_text("e.g. Show Master, Lantern").desired_width(220.0))
                            .on_hover_text("Programs that must run there, separated by commas")
                            .changed()
                        {
                            *processes = text.split(',').map(String::from).collect();
                            if processes.iter().all(|p| p.is_empty()) {
                                processes.clear();
                            }
                        }
                        ui.label(RichText::new("free disk at least").color(theme::MUTED));
                        ui.add(egui::DragValue::new(min_free_gb).range(0.0..=10_000.0).speed(0.5).suffix(" GB"));
                    });
                }
                CheckKind::ShowMaster { main, port } => {
                    look::flow(ui, |ui| {
                        let l = ui.label(RichText::new("backup of").color(theme::MUTED));
                        ui.add(
                            egui::TextEdit::singleline(main)
                                .hint_text("main computer's address, empty: none")
                                .desired_width(220.0)
                                .font(egui::TextStyle::Monospace),
                        )
                        .labelled_by(l.id)
                        .on_hover_text("On the backup computer: both are compared (same show, same version)");
                        ui.label(RichText::new("port").color(theme::MUTED));
                        let mut p = port.unwrap_or(pulse_core::show_master::PORT);
                        if ui.add(egui::DragValue::new(&mut p).range(1..=65535)).changed() {
                            *port = (p != pulse_core::show_master::PORT).then_some(p);
                        }
                    });
                }
                CheckKind::PjLink { password, must_be_on, .. } => {
                    look::flow(ui, |ui| {
                        let l = ui.label(RichText::new("password").color(theme::MUTED));
                        ui.add(egui::TextEdit::singleline(password).password(true).hint_text("empty: none").desired_width(140.0))
                            .labelled_by(l.id)
                            .on_hover_text("The projector's PJLink password. It is saved in the profile as plain text.");
                        look::tick(ui, must_be_on, "must be on")
                            .on_hover_text("Standby is a failure. Off: it just says \"in standby\"");
                    });
                }
                CheckKind::Timecode { source, rate, must_run } => timecode_form(ui, c.id, source, rate, must_run),
                _ => {}
            }
            look::flow(ui, |ui| {
                ui.label(RichText::new("every").color(theme::MUTED));
                let mut i = c.interval();
                if ui
                    .add(egui::DragValue::new(&mut i).range(0.5..=3600.0).speed(0.1).suffix(" s"))
                    .changed()
                {
                    c.interval_s = Some(i);
                }
                ui.label(RichText::new("timeout").color(theme::MUTED));
                let mut t = c.timeout_ms();
                if ui
                    .add(egui::DragValue::new(&mut t).range(50..=30_000).speed(10).suffix(" ms"))
                    .changed()
                {
                    c.timeout_ms = Some(t);
                }
            });
            if matches!(c.kind, CheckKind::Ping | CheckKind::Tcp { .. }) {
            look::flow(ui, |ui| {
                ui.label(RichText::new("yellow over").color(theme::MUTED));
                ui.add(egui::DragValue::new(&mut c.thresholds.latency_ms).range(0.1..=5000.0).speed(0.5).suffix(" ms"))
                    .on_hover_text("Latency");
                if c.kind == CheckKind::Ping {
                    ui.add(egui::DragValue::new(&mut c.thresholds.jitter_ms).range(0.1..=5000.0).speed(0.5).suffix(" ms jitter"));
                    ui.add(egui::DragValue::new(&mut c.thresholds.loss_pct).range(0.0..=100.0).speed(0.5).suffix(" % loss"));
                }
            });
            }
        });
    ui.add_space(4.0);
    remove
}

/// Where the timecode comes from and what it should be like.
fn timecode_form(
    ui: &mut egui::Ui,
    id: Id,
    source: &mut Source,
    rate: &mut Option<FrameRate>,
    must_run: &mut bool,
) {
    let muted = |t: &str| RichText::new(t).color(theme::MUTED);
    look::flow(ui, |ui| {
        let mtc = matches!(source, Source::Mtc { .. });
        if ui
            .add(button(Icon::Music, "MTC").selected(mtc).small())
            .on_hover_text("MIDI timecode from the RTP-MIDI session at the device's address (Show Master: Setup > MIDI)")
            .clicked()
            && !mtc
        {
            *source = Source::Mtc { port: None };
        }
        if ui
            .add(button(Icon::Sound, "LTC").selected(!mtc).small())
            .on_hover_text("On an audio input of this computer")
            .clicked()
            && mtc
        {
            *source = Source::Ltc {
                input: String::new(),
                channel: 0,
            };
        }
        match source {
            Source::Mtc { port } => {
                ui.label(muted("RTP-MIDI port"));
                let mut p = port.unwrap_or(pulse_core::timecode::RTP_PORT);
                if ui
                    .add(egui::DragValue::new(&mut p).range(1..=65534))
                    .changed()
                {
                    *port = (p != pulse_core::timecode::RTP_PORT).then_some(p);
                }
            }
            Source::Ltc { input, channel } => {
                egui::ComboBox::from_id_salt(("ltc_input", id))
                    .selected_text(if input.is_empty() {
                        "Default audio input"
                    } else {
                        input.as_str()
                    })
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(input, String::new(), "Default audio input");
                        for n in pulse_net::timecode::audio_inputs() {
                            ui.selectable_value(input, n.clone(), n);
                        }
                    });
                ui.label(muted("channel"));
                let mut ch = *channel + 1;
                if ui
                    .add(egui::DragValue::new(&mut ch).range(1..=256))
                    .changed()
                {
                    *channel = ch.max(1) - 1;
                }
            }
        }
    });
    look::flow(ui, |ui| {
        ui.label(muted("frame rate"));
        egui::ComboBox::from_id_salt(("tc_rate", id))
            .selected_text(rate.map(|r| r.label()).unwrap_or("any"))
            .width(80.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(rate, None, "any");
                for r in FrameRate::ALL {
                    ui.selectable_value(rate, Some(r), r.label());
                }
            });
        look::tick(ui, must_run, "must run").on_hover_text(
            "Stopped timecode is a failure. Off: it may stop, between songs for example",
        );
    });
}
