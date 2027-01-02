//! The window: the open profile, its monitor, the pages (monitor,
//! inventory, event log), the File menu, the navigation and the status bar.

use crate::app_diagnose::DiagnoseState;
use crate::app_discovery::DiscoveryState;
use crate::app_history::HistoryState;
use crate::app_inventory::InventoryState;
use crate::app_preshow::PreShowState;
use crate::app_show::ShowState;
use crate::app_start::StartState;
use crate::look;
use crate::settings::Settings;
use crate::theme;
use crate::ui_buttons::{self, button, icon_only, Icon};
use crate::ui_kit::{self, c, r, ts};
use egui::{pos2, vec2, Align2, FontId, Rect, RichText, Sense, ViewportCommand};
use pulse_core::events::Filter;
use pulse_core::model::{Id, Profile};
use pulse_core::status::Ms;
use pulse_core::Status;
use pulse_net::{Monitor, Options};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A change is written this long after the last edit.
const SAVE_AFTER: Duration = Duration::from_millis(800);
/// After a failed save, the next try by itself.
const SAVE_AGAIN: Duration = Duration::from_secs(5);
/// Closing again within this time closes although the changes cannot be saved.
const CLOSE_ANYWAY: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Monitor,
    PreShow,
    Inventory,
    Discovery,
    Log,
    History,
}

impl Page {
    /// Its symbol, in the navigation and beside its title.
    pub fn icon(self) -> Icon {
        match self {
            Page::Monitor => Icon::Grid,
            Page::PreShow => Icon::Check,
            Page::Inventory => Icon::Table,
            Page::Discovery => Icon::Search,
            Page::Log => Icon::List,
            Page::History => Icon::Clock,
        }
    }
}

/// CHECK (set up and check), SHOW (calm, during the show), DIAGNOSE (graphs and tools).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Check,
    Show,
    Diagnose,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Check, Mode::Show, Mode::Diagnose];
    pub fn label(self) -> &'static str {
        match self {
            Mode::Check => "Check",
            Mode::Show => "Show",
            Mode::Diagnose => "Diagnose",
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Mode::Check => Icon::Settings,
            Mode::Show => Icon::Play,
            Mode::Diagnose => Icon::Pulse,
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Mode::Check => {
                "Set up and check: monitor, pre-show check, inventory, discovery, log, show history"
            }
            Mode::Show => "During the show: calm, only problems large, no dialogs",
            Mode::Diagnose => "One device in depth: graphs, raw data, hints, port test, traceroute",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Area,
    Status,
    Name,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Area, Sort::Status, Sort::Name];
    pub fn label(self) -> &'static str {
        match self {
            Sort::Area => "By area",
            Sort::Status => "Problems first",
            Sort::Name => "By name",
        }
    }
}

/// What the monitor page shows.
#[derive(Clone, Debug, Default)]
pub struct TileFilter {
    pub text: String,
    pub problems_only: bool,
    pub area: Option<String>,
    pub sort: Sort,
}

/// The open profile.
pub struct Doc {
    pub profile: Profile,
    /// `None`: not saved yet (the demo).
    pub path: Option<PathBuf>,
    pub dirty: bool,
    changed: Instant,
}

impl Doc {
    pub fn title(&self) -> String {
        if !self.profile.name.trim().is_empty() {
            return self.profile.name.clone();
        }
        self.path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into())
    }
}

pub struct App {
    pub settings: Settings,
    pub doc: Option<Doc>,
    pub monitor: Option<Monitor>,
    pub page: Page,
    pub mode: Mode,
    /// Device in the detail panel.
    pub selected: Option<Id>,
    pub tiles: TileFilter,
    pub log_filter: Filter,
    pub start: StartState,
    pub inventory: InventoryState,
    pub history: HistoryState,
    pub discovery: DiscoveryState,
    pub preshow: PreShowState,
    pub show: ShowState,
    pub diagnose: DiagnoseState,
    /// Reports go here (default: next to the profile, in "Reports").
    pub report_dir: Option<PathBuf>,
    /// The monitor was told the discovery page is open.
    discovering: bool,
    /// This computer's interfaces (refreshed now and then).
    nics: (Vec<pulse_net::Nic>, Option<Instant>),
    /// Note typed for an acknowledgement.
    pub ack_note: String,
    /// Changes sent to NDI Screen players from the detail panel.
    pub player: crate::app_player::PlayerCtl,
    /// Waking computers (and the MAC address the network shows).
    pub control: crate::app_control::ControlState,
    /// This computer's table of neighbours (tests: their own).
    pub neighbours: crate::app_control::Neighbours,
    /// File dialogs (off in tests).
    pub dialogs: bool,
    /// The demo's simulated devices.
    sim: Option<pulse_sim::Sim>,
    /// The demo's scenario (something goes wrong now and then; off in tests).
    pub demo_events: bool,
    /// Discovery on this computer's networks (mDNS, broadcasts; off in tests).
    pub lan: bool,
    /// A short message in the status bar: text, colour, when.
    pub notice: Option<(String, egui::Color32, Instant)>,
    /// A recording gets its file after so long (tests: sooner).
    pub record_after: Ms,
    /// The status page, while switched on.
    pub status_page: Option<pulse_net::status_page::StatusPage>,
    /// What the status page shows (the open profile's monitor).
    page_source: pulse_net::status_page::Source,
    /// Closing failed because the changes could not be saved, and when.
    unsaved_since: Option<Instant>,
    ctx: egui::Context,
}

impl App {
    pub fn new(ctx: &egui::Context, open: Option<PathBuf>) -> Self {
        theme::apply(ctx);
        let mut app = App {
            settings: Settings::load(),
            doc: None,
            monitor: None,
            page: Page::Monitor,
            mode: Mode::Check,
            selected: None,
            tiles: TileFilter::default(),
            log_filter: Filter::default(),
            start: StartState::default(),
            inventory: InventoryState::default(),
            history: HistoryState::default(),
            discovery: DiscoveryState::default(),
            preshow: PreShowState::default(),
            show: ShowState::default(),
            diagnose: DiagnoseState::default(),
            report_dir: None,
            discovering: false,
            nics: (Vec::new(), None),
            ack_note: String::new(),
            player: Default::default(),
            control: Default::default(),
            neighbours: pulse_net::neighbours::table,
            dialogs: true,
            lan: true,
            sim: None,
            demo_events: true,
            notice: None,
            record_after: pulse_net::recorder::KEEP_AFTER_MS,
            status_page: None,
            page_source: Arc::default(),
            unsaved_since: None,
            ctx: ctx.clone(),
        };
        if app.settings.status_page {
            app.set_status_page(true);
        }
        if let Some(p) = open {
            app.open(Some(p));
        }
        app
    }

    // ------------------------------------------------------------ profile

    /// Watch `profile` (stops the previous monitor).
    pub fn start_document(&mut self, profile: Profile, path: Option<PathBuf>) {
        self.monitor = None;
        self.sim = None;
        self.discovering = false;
        self.mode = Mode::Check;
        self.preshow = PreShowState::default();
        self.show = ShowState::default();
        self.control = Default::default();
        let ctx = self.ctx.clone();
        let mut opts = Options {
            on_change: Some(Arc::new(move || ctx.request_repaint())),
            ..Options::default()
        };
        if !self.lan {
            opts.lan = false;
            opts.mdns = false;
            opts.artnet_port = 0;
            opts.sacn_port = 0;
        }
        self.monitor = match Monitor::start(profile.clone(), opts) {
            Ok(m) => Some(m),
            Err(e) => {
                self.say(format!("Could not start monitoring: {e}"), theme::ERROR);
                None
            }
        };
        self.sync_page_source();
        self.doc = Some(Doc {
            profile,
            path,
            dirty: false,
            changed: Instant::now(),
        });
        self.page = Page::Monitor;
        self.selected = None;
        self.tiles = TileFilter::default();
        self.log_filter = Filter::default();
        self.inventory = InventoryState::default();
        self.history = HistoryState::default();
        self.record();
    }

    /// The demo venue on the simulator (without it: the plain demo profile).
    pub fn open_demo(&mut self) {
        match pulse_sim::demo::start() {
            Ok((profile, sim)) => {
                self.start_document(profile, None);
                if let Some(m) = &self.monitor {
                    sim.attach(m.found_handle());
                }
                if self.demo_events {
                    let (steps, period) = pulse_sim::demo::scenario();
                    sim.scenario(steps, period);
                }
                self.sim = Some(sim);
            }
            Err(e) => {
                self.start_document(pulse_core::demo::profile(), None);
                self.say(format!("Simulator not available: {e}"), theme::WARN);
            }
        }
    }

    /// Open a profile (`None`: ask for one).
    pub fn open(&mut self, path: Option<PathBuf>) {
        let path = match path {
            Some(p) => p,
            None => {
                if !self.dialogs {
                    return;
                }
                let mut d = rfd::FileDialog::new()
                    .add_filter("Pulse profile", &[pulse_core::profile::EXTENSION]);
                if let Some(dir) = &self.settings.last_dir {
                    d = d.set_directory(dir);
                }
                match d.pick_file() {
                    Some(p) => p,
                    None => return,
                }
            }
        };
        // The open profile first gets its last edits written; it stays open when the other
        // file cannot be read.
        let read = pulse_core::profile::load(&path).and_then(|p| {
            let own = self.doc.as_ref().and_then(|d| d.path.as_ref()) == Some(&path);
            let edited = self.doc.as_ref().is_some_and(|d| d.dirty);
            if !self.save_pending() {
                return Ok(None);
            }
            if own && edited {
                return pulse_core::profile::load(&path).map(Some);
            }
            Ok(Some(p))
        });
        match read {
            Ok(None) => {}
            Ok(Some(p)) => {
                self.settings.remember(&path);
                self.start.error = None;
                self.start_document(p, Some(path));
            }
            Err(e) => {
                let msg = format!("Could not open {}: {e}", path.display());
                if self.doc.is_none() {
                    self.start.error = Some(msg);
                } else {
                    self.say(msg, theme::ERROR);
                }
            }
        }
    }

    /// Write the profile to `path` (or its own path). True if saved.
    pub fn save_to(&mut self, path: Option<&Path>) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        let Some(path) = path.map(Path::to_path_buf).or_else(|| doc.path.clone()) else {
            return false;
        };
        match pulse_core::profile::save(&doc.profile, &path) {
            Ok(()) => {
                let first = doc.path.is_none();
                doc.path = Some(path.clone());
                doc.dirty = false;
                self.unsaved_since = None;
                self.settings.remember(&path);
                if first {
                    self.record();
                }
                true
            }
            Err(e) => {
                // Not again in the next frame.
                doc.changed = Instant::now() + SAVE_AGAIN;
                self.say(format!("Could not save: {e}"), theme::ERROR);
                false
            }
        }
    }

    /// Write edits that are not written yet, before the profile is left. False: they could not
    /// be saved and the profile should stay open (asked again soon after, it may be left).
    fn save_pending(&mut self) -> bool {
        let pending = self
            .doc
            .as_ref()
            .is_some_and(|d| d.dirty && d.path.is_some());
        if !pending || self.save_to(None) {
            self.unsaved_since = None;
            return true;
        }
        if self
            .unsaved_since
            .is_some_and(|t| t.elapsed() < CLOSE_ANYWAY)
        {
            self.unsaved_since = None;
            return true;
        }
        self.unsaved_since = Some(Instant::now());
        let why = self
            .notice
            .as_ref()
            .map(|(t, _, _)| t.clone())
            .unwrap_or_default();
        self.say(
            format!("{why}. Use File > Save as, or close again to lose the changes."),
            theme::ERROR,
        );
        false
    }

    pub fn save(&mut self) {
        if self.doc.as_ref().is_some_and(|d| d.path.is_none()) {
            self.save_as();
        } else if self.save_to(None) {
            self.say("Saved".into(), theme::OK);
        }
    }

    /// Save under a new name (also: export the profile).
    pub fn save_as(&mut self) {
        if !self.dialogs {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let name = format!(
            "{}.{}",
            crate::app_start::clean_name(&doc.title()),
            pulse_core::profile::EXTENSION
        );
        let dir = doc
            .path
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(|| self.settings.last_dir.clone())
            .unwrap_or_else(crate::settings::default_profile_dir);
        let _ = std::fs::create_dir_all(&dir);
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Pulse profile", &[pulse_core::profile::EXTENSION])
            .set_directory(dir)
            .set_file_name(name)
            .save_file()
        {
            if self.save_to(Some(&p)) {
                self.say(format!("Saved as {}", p.display()), theme::OK);
            }
        }
    }

    /// Close the profile, its edits saved. False: they could not be saved, it stays open.
    pub fn close_profile(&mut self) -> bool {
        if !self.save_pending() {
            return false;
        }
        self.monitor = None;
        self.sim = None;
        self.doc = None;
        self.sync_page_source();
        true
    }

    fn new_profile(&mut self) {
        if self.close_profile() {
            self.open_new_form();
        }
    }

    /// The status page shows the monitor of the open profile.
    fn sync_page_source(&self) {
        if let Ok(mut s) = self.page_source.lock() {
            *s = self.monitor.as_ref().map(|m| m.shared_handle());
        }
    }

    /// Switch the status page on or off (and remember it). On this
    /// computer's networks on TCP 7470; without LAN (tests) on 127.0.0.1.
    pub fn set_status_page(&mut self, on: bool) {
        if on && self.status_page.is_none() {
            let (bind, port) = if self.lan {
                (
                    std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
                    pulse_net::status_page::PORT,
                )
            } else {
                (std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0)
            };
            match pulse_net::status_page::StatusPage::start(
                bind,
                port,
                self.page_source.clone(),
                self.lan,
            ) {
                Ok(p) => self.status_page = Some(p),
                Err(e) => {
                    self.say(
                        format!("Status page: cannot listen on TCP {port}: {e}"),
                        theme::ERROR,
                    );
                    return;
                }
            }
        } else if !on {
            self.status_page = None;
        }
        if self.settings.status_page != on {
            self.settings.status_page = on;
            self.settings.save();
        }
    }

    /// This computer's interfaces (re-read every few seconds).
    pub fn nics(&mut self) -> Vec<pulse_net::Nic> {
        if self
            .nics
            .1
            .is_none_or(|t| t.elapsed() > Duration::from_secs(3))
        {
            self.nics = (pulse_net::interfaces::list(), Some(Instant::now()));
        }
        self.nics.0.clone()
    }

    /// Take over the devices of a Showtime exchange file (from Blueprint).
    /// `None`: ask for the file.
    pub fn import_exchange(&mut self, path: Option<PathBuf>) {
        let path = match path {
            Some(p) => p,
            None => {
                if !self.dialogs {
                    return;
                }
                let mut d = rfd::FileDialog::new()
                    .add_filter("Showtime exchange file", &["json"])
                    .set_title("Import devices from Blueprint");
                if let Some(dir) = &self.settings.last_dir {
                    d = d.set_directory(dir);
                }
                match d.pick_file() {
                    Some(p) => p,
                    None => return,
                }
            }
        };
        let read = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| pulse_core::exchange::read(&t));
        match read {
            Ok(x) => {
                let mut r = pulse_core::exchange::Imported::default();
                self.edit(|p| r = p.import_exchange(&x));
                self.say(format!("Blueprint: {}", r.summary()), theme::MUTED);
            }
            Err(e) => self.say(format!("Cannot import: {e}"), theme::ERROR),
        }
    }

    /// Change the inventory: marks it unsaved and hands it to the monitor.
    pub fn edit(&mut self, f: impl FnOnce(&mut Profile)) {
        let Some(doc) = &mut self.doc else { return };
        let before = doc.profile.clone();
        f(&mut doc.profile);
        if doc.profile == before {
            return;
        }
        doc.dirty = true;
        doc.changed = Instant::now();
        if let Some(m) = &self.monitor {
            m.set_profile(doc.profile.clone());
        }
    }

    pub fn profile(&self) -> Option<&Profile> {
        self.doc.as_ref().map(|d| &d.profile)
    }

    pub(crate) fn say(&mut self, text: String, color: egui::Color32) {
        self.notice = Some((text, color, Instant::now()));
    }

    // ------------------------------------------------------------ frame

    /// Per frame, before drawing: shortcuts, dropped files, saving.
    pub fn logic(&mut self, ctx: &egui::Context) {
        let cmd = egui::Modifiers::COMMAND;
        let (save, open, new) = ctx.input_mut(|i| {
            (
                i.consume_key(cmd, egui::Key::S),
                i.consume_key(cmd, egui::Key::O),
                i.consume_key(cmd, egui::Key::N),
            )
        });
        if save {
            self.save();
        }
        if open {
            self.open(None);
        }
        if new {
            self.new_profile();
        }
        // Files dropped on the window or handed over by the system.
        let mut dropped = crate::open_files::take();
        dropped.extend(ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect::<Vec<_>>()
        }));
        if let Some(p) = dropped.into_iter().find(|p| {
            p.extension()
                .is_some_and(|e| e == pulse_core::profile::EXTENSION)
        }) {
            self.open(Some(p));
        }
        // Edits are written shortly after the last one.
        let due = self
            .doc
            .as_ref()
            .is_some_and(|d| d.dirty && d.path.is_some() && d.changed.elapsed() >= SAVE_AFTER);
        if due {
            self.save_to(None);
        }
        if self
            .doc
            .as_ref()
            .is_some_and(|d| d.dirty && d.path.is_some())
        {
            ctx.request_repaint_after(SAVE_AFTER);
        }
        self.preshow_progress();
        self.show_alerts();
        self.light_window(ctx);
        // The monitor listens to everything while the discovery page is open.
        let want = self.mode == Mode::Check && self.page == Page::Discovery && self.doc.is_some();
        if want != self.discovering {
            if let Some(m) = &self.monitor {
                m.set_discovery(want);
            }
            self.discovering = want;
        }
        if self.doc.is_some() {
            // "seen 3 s ago" keeps counting.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.doc.is_some() {
            ctx.send_viewport_cmd(if self.close_profile() {
                ViewportCommand::Close
            } else {
                ViewportCommand::CancelClose
            });
        }
    }

    pub fn ui_root(&mut self, ui: &mut egui::Ui) {
        if self.doc.is_none() {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::BG))
                .show(ui, |ui| self.start_page(ui));
            return;
        }
        egui::Panel::top("top_bar")
            .frame(
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ui, |ui| self.top_bar(ui));
        self.problem_banner(ui);
        egui::Panel::bottom("status_bar")
            .frame(
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 5)),
            )
            .show(ui, |ui| self.status_bar(ui));
        if self.mode == Mode::Check {
            egui::Panel::left("nav")
                .resizable(false)
                .exact_size(208.0)
                .frame(
                    egui::Frame::NONE
                        .fill(theme::PANEL)
                        .inner_margin(egui::Margin::symmetric(10, 12)),
                )
                .show(ui, |ui| self.nav(ui));
        }
        let detail_here = match self.mode {
            Mode::Check => self.page == Page::Monitor,
            Mode::Show => true,
            Mode::Diagnose => false,
        };
        if detail_here
            && self
                .selected
                .is_some_and(|id| self.profile().is_some_and(|p| p.device(id).is_some()))
        {
            // In a small window the lights keep at least half the room.
            let width = (ui.available_width() * 0.5).clamp(340.0, 380.0);
            egui::Panel::right("detail")
                .resizable(false)
                .exact_size(width)
                .frame(
                    egui::Frame::NONE
                        .fill(theme::PANEL)
                        .inner_margin(egui::Margin::symmetric(14, 12)),
                )
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.detail(ui));
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| match (self.mode, self.page) {
                (Mode::Show, _) => self.show_page(ui),
                (Mode::Diagnose, _) => self.diagnose_page(ui),
                (Mode::Check, Page::Monitor) => self.monitor_page(ui),
                (Mode::Check, Page::PreShow) => self.preshow_page(ui),
                (Mode::Check, Page::Inventory) => self.inventory_page(ui),
                (Mode::Check, Page::Discovery) => self.discovery_page(ui),
                (Mode::Check, Page::Log) => self.log_page(ui),
                (Mode::Check, Page::History) => self.history_page(ui),
            });
    }

    /// The last thing that went wrong, across the window, until it is read.
    fn problem_banner(&mut self, ui: &mut egui::Ui) {
        let Some((text, _, _)) = self
            .notice
            .clone()
            .filter(|(_, c, at)| *c == theme::ERROR && at.elapsed() < Duration::from_secs(15))
        else {
            return;
        };
        egui::Panel::top("problem_banner")
            .frame(
                egui::Frame::NONE
                    .fill(c::dim(theme::ERROR))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(icon_only(Icon::Close, "Hide").quiet().small())
                        .clicked()
                    {
                        self.notice = None;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        ui_buttons::paint(ui.painter(), rect, Icon::Warning, theme::ERROR);
                        ui.add(egui::Label::new(RichText::new(&text).color(c::TEXT_STRONG)).wrap());
                    });
                });
            });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            ui_buttons::paint(ui.painter(), rect, Icon::Pulse, theme::BRAND);
            ui.label(
                RichText::new("Pulse")
                    .color(c::TEXT_STRONG)
                    .size(ts::TITLE),
            );
            ui.add_space(6.0);
            look::menu(ui, button(Icon::File, "File").quiet(), |ui| {
                self.file_menu(ui);
            });
            let Some(doc) = &self.doc else { return };
            let title = doc.title();
            let saved = doc.path.is_some();
            // What is on the right keeps its place, a long title is cut.
            let room = (ui.available_width() - 640.0).max(60.0);
            ui.scope(|ui| {
                ui.set_max_width(room);
                let g = look::cut(ui.painter(), &title, ts::BODY, c::TEXT_STRONG, room);
                let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &title));
                ui.painter().galley(rect.min, g, c::TEXT_STRONG);
                resp.on_hover_text(if saved {
                    title.clone()
                } else {
                    format!("{title} (not saved)")
                });
            });
            if !saved {
                ui.label(ui_kit::meta("not saved"));
            }
            ui.add_space(8.0);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for m in Mode::ALL {
                    let on = self.mode == m;
                    if ui
                        .add(button(m.icon(), m.label()).selected(on))
                        .on_hover_text(m.hint())
                        .clicked()
                    {
                        self.mode = m;
                    }
                }
            });
            ui.add_space(8.0);
            let on = self.show.light_window;
            if ui
                .add(button(Icon::Screen, "Light window").selected(on))
                .on_hover_text("The traffic light in a window of its own, e.g. for a second monitor (F: fullscreen)")
                .clicked()
            {
                self.show.light_window = !on;
            }
            let method = self.monitor.as_ref().map(|m| m.with(|s| s.method.clone()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(m) = method {
                    let (text, color) = match &m {
                        pulse_net::Method::Icmp => ("Ping: ICMP", theme::MUTED),
                        pulse_net::Method::Tcp { .. } => ("Ping: TCP", theme::WARN),
                    };
                    ui.label(ui_kit::meta(text).color(color)).on_hover_text(format!(
                        "How Pulse pings: {}.\nICMP needs no administrator rights here; without it, Pulse tries a TCP connection to port 80 (a refused connection also proves the device is there).",
                        m.label()
                    ));
                }
            });
        });
    }

    fn file_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(220.0);
        if ui.button("Start screen").clicked() {
            ui.close();
            self.close_profile();
        }
        ui.separator();
        if ui
            .add(egui::Button::new("New profile…").shortcut_text("Cmd/Ctrl+N"))
            .clicked()
        {
            ui.close();
            self.new_profile();
        }
        if ui
            .add(egui::Button::new("Open…").shortcut_text("Cmd/Ctrl+O"))
            .clicked()
        {
            ui.close();
            self.open(None);
        }
        let recent = self.settings.recent.clone();
        ui.add_enabled_ui(!recent.is_empty(), |ui| {
            ui.menu_button("Open recent", |ui| {
                for p in &recent {
                    let name = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let r = ui
                        .add_enabled(p.is_file(), egui::Button::new(name))
                        .on_hover_text(p.display().to_string());
                    if r.clicked() {
                        ui.close();
                        self.open(Some(p.clone()));
                    }
                }
            });
        });
        ui.separator();
        if ui
            .add(egui::Button::new("Save").shortcut_text("Cmd/Ctrl+S"))
            .clicked()
        {
            ui.close();
            self.save();
        }
        if ui
            .button("Save as / export…")
            .on_hover_text("A copy of the profile for another computer or venue")
            .clicked()
        {
            ui.close();
            self.save_as();
        }
        ui.separator();
        if ui.button("Close profile").clicked() {
            ui.close();
            self.close_profile();
        }
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let (light, areas, devices, events) = match &self.monitor {
            Some(m) => m.with(|s| {
                (
                    s.overview.light,
                    s.overview
                        .areas
                        .iter()
                        .map(|a| (a.area.clone(), a.light))
                        .collect::<Vec<_>>(),
                    s.profile.devices.len(),
                    s.log.len(),
                )
            }),
            None => (Status::Unknown, Vec::new(), 0, 0),
        };
        ui.spacing_mut().item_spacing.y = 3.0;
        let monitor = self.page == Page::Monitor && self.tiles.area.is_none();
        if nav_item(
            ui,
            monitor,
            Sign::Page(Page::Monitor),
            "Monitor",
            "",
            Some(light),
        ) {
            self.page = Page::Monitor;
            self.tiles.area = None;
        }
        let preshow = match (&self.preshow.started, &self.preshow.finished) {
            (Some(_), None) => "runs",
            (Some(_), Some(_)) => "done",
            _ => "",
        };
        let new = self.discovered_new();
        let new = if new > 0 {
            format!("{new} new")
        } else {
            String::new()
        };
        for (page, label, count) in [
            (Page::PreShow, "Pre-show check", preshow.to_string()),
            (Page::Inventory, "Inventory", devices.to_string()),
            (Page::Discovery, "Discovery", new),
            (Page::Log, "Event log", events.to_string()),
            (Page::History, "Show history", String::new()),
        ] {
            if nav_item(ui, self.page == page, Sign::Page(page), label, &count, None) {
                self.page = page;
            }
        }
        if !areas.is_empty() {
            ui.add_space(14.0);
            look::group(ui, "Areas");
            ui.add_space(2.0);
            egui::ScrollArea::vertical()
                .id_salt("nav_areas")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for (area, l) in areas {
                        let on = self.page == Page::Monitor
                            && self.tiles.area.as_deref() == Some(area.as_str());
                        let name = if area.trim().is_empty() {
                            "(no area)"
                        } else {
                            &area
                        };
                        if nav_item(ui, on, Sign::Light(l), name, "", None) {
                            self.page = Page::Monitor;
                            self.tiles.area = if on { None } else { Some(area) };
                        }
                    }
                });
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let now = now_ms();
        let urls = match self.status_page.is_some() {
            true if self.lan => {
                let nics = self.nics();
                self.status_page
                    .as_ref()
                    .map(|p| p.urls(&nics))
                    .unwrap_or_default()
            }
            true => self
                .status_page
                .as_ref()
                .map(|p| vec![format!("http://127.0.0.1:{}/", p.port)])
                .unwrap_or_default(),
            false => Vec::new(),
        };
        ui.horizontal(|ui| {
            if let Some(m) = &self.monitor {
                let (devices, running, load, counts) = m.with(|s| {
                    (
                        s.profile.devices.len(),
                        s.running,
                        s.load,
                        s.overview.counts,
                    )
                });
                let small = |ui: &mut egui::Ui, t: String| {
                    ui.label(ui_kit::meta(t));
                };
                small(
                    ui,
                    format!(
                        "{devices} device{}: {} OK, {} warning, {} down, {} unknown",
                        if devices == 1 { "" } else { "s" },
                        counts.ok, counts.warn, counts.down, counts.unknown
                    ),
                );
                let secs = (now.saturating_sub(load.since) as f64 / 1000.0).max(1.0);
                small(
                    ui,
                    format!(
                        "{:.1} packets/s, {:.1} kB/s",
                        load.packet_rate(now),
                        load.bytes as f64 / 1024.0 / secs
                    ),
                );
                if running > 0 {
                    small(
                        ui,
                        format!(
                            "{running} check{} running",
                            if running == 1 { "" } else { "s" }
                        ),
                    );
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let on = self.status_page.is_some();
                let hover = if on {
                    if urls.is_empty() {
                        "Status page on, but this computer has no network address right now.".to_string()
                    } else {
                        format!(
                            "Read-only status page for phones and other computers:\n{}",
                            urls.join("\n")
                        )
                    }
                } else {
                    "A read-only status page on TCP 7470 for phones and other computers of the crew. Nothing can be changed there.".to_string()
                };
                if ui
                    .add(button(Icon::Link, "Status page").selected(on).height(24.0))
                    .on_hover_text(hover)
                    .clicked()
                {
                    self.set_status_page(!on);
                }
                if let Some(u) = urls.first() {
                    ui.label(RichText::new(u).monospace().size(ts::META).color(theme::ACCENT));
                }
                if let Some(d) = &self.doc {
                    let t = match (&d.path, d.dirty) {
                        (None, _) => "Demo – Save as… keeps a copy",
                        (Some(_), true) => "Saving…",
                        (Some(_), false) => "Saved",
                    };
                    ui.label(ui_kit::meta(t));
                }
                if let Some((text, color, at)) = &self.notice {
                    // What went wrong is in the banner on top.
                    if *color != theme::ERROR && at.elapsed() < Duration::from_secs(6) {
                        ui_kit::line(ui, ui_kit::meta(text).color(*color));
                    }
                }
            });
        });
    }
}

/// What stands in the block of a navigation entry.
enum Sign {
    Page(Page),
    Light(Status),
}

/// A navigation entry, built like the buttons: a block with a symbol, the
/// word, on the right a count or the light. True if clicked.
fn nav_item(
    ui: &mut egui::Ui,
    on: bool,
    sign: Sign,
    label: &str,
    count: &str,
    light: Option<Status>,
) -> bool {
    const ROW: f32 = 30.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let light_of = match sign {
        Sign::Light(s) => Some(s),
        Sign::Page(_) => light,
    };
    let text = match (light_of, count) {
        (Some(s), _) => format!("{label}: {}", s.label()),
        (None, "") => label.to_string(),
        (None, n) => format!("{label}  ({n})"),
    };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, &text));
    let p = ui.painter();
    let hot = resp.hovered() || resp.has_focus();
    let body = match (on, hot) {
        (true, _) => theme::SELECT,
        (false, true) => theme::HOVER,
        (false, false) => theme::PANEL,
    };
    p.rect_filled(rect, r::M, body);
    let block = Rect::from_min_size(rect.min, vec2(ROW, ROW));
    let left = egui::CornerRadius {
        ne: 0,
        se: 0,
        ..egui::CornerRadius::same(r::M)
    };
    match sign {
        Sign::Page(page) => {
            let (fill, ink) = if on {
                (theme::BRAND, theme::ON_BRAND)
            } else {
                (ui_kit::mix(theme::PANEL, theme::BRAND, 0.13), theme::BRAND)
            };
            p.rect_filled(block, left, fill);
            ui_buttons::paint(p, block.shrink(8.0), page.icon(), ink);
        }
        Sign::Light(s) => {
            if on {
                ui_kit::row_edge(p, rect, theme::BRAND);
            }
            theme::status_symbol(p, block.shrink(7.5), s);
        }
    }
    let ink = if on { c::TEXT_STRONG } else { theme::TEXT };
    let mut right = rect.right() - 9.0;
    if let Some(s) = light {
        let sym = Rect::from_center_size(pos2(right - 7.0, rect.center().y), vec2(14.0, 14.0));
        theme::status_symbol(p, sym, s);
        right -= 20.0;
    }
    if !count.is_empty() {
        let g = p.text(
            pos2(right, rect.center().y),
            Align2::RIGHT_CENTER,
            count,
            FontId::proportional(ts::META),
            if count.chars().all(|x| x.is_ascii_digit()) {
                theme::MUTED
            } else {
                theme::BRAND
            },
        );
        right = g.left() - 6.0;
    }
    let x = block.right() + 9.0;
    let g = look::cut(p, label, ts::BODY, ink, right - x);
    p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Unix time now, in milliseconds.
pub fn now_ms() -> Ms {
    pulse_net::monitor::now_ms()
}

/// Local clock time: "21:42:05".
pub fn clock(ms: Ms) -> String {
    local(ms)
        .map(|t| t.format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

/// When something happened: the time, with the day when it was not today.
pub fn when(now: Ms, ms: Ms) -> String {
    match (local(now), local(ms)) {
        (Some(n), Some(t)) if n.date_naive() != t.date_naive() => {
            t.format("%d %b %H:%M").to_string()
        }
        _ => clock(ms),
    }
}

/// Local date and time for exports: "2026-11-21 21:42:05".
pub fn date_time(ms: Ms) -> String {
    local(ms)
        .map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

fn local(ms: Ms) -> Option<chrono::DateTime<chrono::Local>> {
    let t = chrono::DateTime::from_timestamp_millis(i64::try_from(ms).ok()?)?;
    Some(t.with_timezone(&chrono::Local))
}

/// "3 s ago", "4 min ago", "2 h ago".
pub fn ago(now: Ms, then: Ms) -> String {
    let s = now.saturating_sub(then) / 1000;
    match s {
        0..=59 => format!("{s} s ago"),
        60..=3599 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}
