//! UI tests: start screen, new profile, the demo on the monitor page (light,
//! reasons, tiles, detail, acknowledging), the inventory editor and the
//! event log. `PULSE_SHOTS=<folder>` saves pictures.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use pulse::{App, Page};
use pulse_core::Status;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// All tests share one settings folder (never the real one).
fn config() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("PULSE_CONFIG_DIR", &dir);
        dir
    })
}

fn harness() -> Harness<'static, App> {
    config();
    let mut app = App::new(&egui::Context::default(), None);
    app.dialogs = false;
    app.lan = false;
    app.demo_events = false;
    // New profiles go to a folder of their own (never the real Documents).
    app.start.location = tempfile::tempdir().unwrap().keep();
    let mut b = Harness::builder().with_size(egui::vec2(1400.0, 860.0));
    if std::env::var_os("PULSE_SHOTS").is_some() {
        b = b.wgpu();
    }
    let mut h = b.build_ui_state(
        |ui, app: &mut App| {
            app.logic(ui.ctx());
            app.ui_root(ui);
        },
        app,
    );
    // The app was made for another context: this one gets the real look, too.
    pulse::theme::apply(&h.ctx);
    settle(&mut h);
    h
}

fn settle(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Step until `f` holds (the monitor works in the background).
fn wait(h: &mut Harness<'static, App>, what: &str, secs: u64, f: impl Fn(&App) -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        h.step();
        if f(h.state()) {
            settle(h);
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("timed out waiting for {what}");
}

fn shot(h: &mut Harness<'static, App>, name: &str) {
    let Some(dir) = std::env::var_os("PULSE_SHOTS").map(PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    match h.render() {
        Ok(img) => {
            let _ = img.save(dir.join(format!("{name}.png")));
        }
        Err(e) => eprintln!("no picture of {name}: {e}"),
    }
}

fn light(app: &App) -> Status {
    app.overview().map(|o| o.light).unwrap_or(Status::Unknown)
}

fn device_status(app: &App, name: &str) -> Status {
    app.tiles()
        .into_iter()
        .find(|t| t.name == name)
        .map(|t| t.status)
        .unwrap_or(Status::Unknown)
}

#[test]
fn start_screen_offers_new_open_and_demo() {
    let mut h = harness();
    h.get_by_label("New profile");
    h.get_by_label("Open profile");
    h.get_by_label("Try the demo");
    shot(&mut h, "start");
}

#[test]
fn a_new_profile_is_saved_and_opens_the_inventory() {
    let mut h = harness();
    h.get_by_label("New profile").click();
    settle(&mut h);
    h.get_by_label("Venue or show").type_text("School hall");
    settle(&mut h);
    shot(&mut h, "new-profile");
    h.get_by_label("Create profile").click();
    settle(&mut h);
    let path = h.state().doc.as_ref().and_then(|d| d.path.clone()).unwrap();
    assert!(path.is_file());
    assert_eq!(path.file_name().unwrap(), "School hall.pulse");
    assert_eq!(h.state().page, Page::Inventory);

    // Add a device and give it an address: saved shortly after.
    h.get_by_label("Add device").click();
    settle(&mut h);
    h.get_by_label("Stagebox").click();
    settle(&mut h);
    let addr = h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Address");
    addr.click();
    addr.type_text("127.0.0.1");
    settle(&mut h);
    wait(&mut h, "saved", 5, |a| {
        a.doc.as_ref().is_some_and(|d| !d.dirty)
    });
    let saved = pulse_core::profile::load(&path).unwrap();
    assert_eq!(saved.devices.len(), 1);
    assert_eq!(saved.devices[0].address, "127.0.0.1");
    assert_eq!(saved.devices[0].area, "Stage");
    // And it is watched at once.
    wait(&mut h, "the stagebox answers", 5, |a| {
        device_status(a, "New stagebox") == Status::Ok
    });
    shot(&mut h, "inventory-one-device");
}

#[test]
fn demo_shows_the_light_with_reasons_tiles_and_details() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    assert_eq!(h.state().page, Page::Monitor);
    // The IEM rack (important) and the projector (optional) never answer: yellow.
    wait(&mut h, "the IEM rack down", 15, |a| {
        device_status(a, "IEM rack") == Status::Down
    });
    wait(&mut h, "the projector down", 5, |a| {
        device_status(a, "Projector") == Status::Down
    });
    wait(&mut h, "the rest green", 5, |a| {
        device_status(a, "FOH desk") == Status::Ok
    });
    assert_eq!(light(h.state()), Status::Warn);
    h.get_by_label_contains("Overall: Warning – IEM rack: not reachable since ");
    h.get_by_label("Device IEM rack: Down");
    h.get_by_label("Device FOH desk: OK");
    shot(&mut h, "monitor-demo");

    // Problems only.
    h.get_by_label("Problems only").click();
    settle(&mut h);
    assert!(h.query_by_label("Device FOH desk: OK").is_none());
    h.get_by_label("Device Projector: Down");
    h.get_by_label("Problems only").click();
    settle(&mut h);

    wait(&mut h, "the Video PC asleep", 20, |a| {
        device_status(a, "Video PC") == Status::Down
    });
    // Details and acknowledging: all known problems acknowledged -> green.
    h.get_by_label("Device IEM rack: Down").click();
    settle(&mut h);
    h.get_by_label("Check now");
    h.get_by_label_contains("Checks: Reachable");
    shot(&mut h, "detail");
    h.get_by_label("Acknowledge").click();
    wait(&mut h, "acknowledged", 3, |a| {
        a.overview().is_some_and(|o| o.acked.len() == 1)
    });
    h.get_by_label("Device IEM rack: Down (acknowledged)");
    h.get_by_label("Device Projector: Down").click();
    settle(&mut h);
    h.get_by_label("Acknowledge").click();
    settle(&mut h);
    h.get_by_label("Device Video PC: Down").click();
    settle(&mut h);
    h.get_by_label("Acknowledge").click();
    wait(&mut h, "all green", 3, |a| light(a) == Status::Ok);
    shot(&mut h, "monitor-acknowledged");

    // An area from the navigation.
    h.get_by_label("Video: OK").click();
    settle(&mut h);
    assert!(h.query_by_label("Device FOH desk: OK").is_none());
    h.get_by_label("Device Camera 1 (NDI): OK");
}

#[test]
fn inventory_bulk_changes_and_delete_with_confirmation() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    h.get_by_label_contains("Inventory").click();
    settle(&mut h);
    assert_eq!(h.state().page, Page::Inventory);
    h.get_by_label("Select all").click();
    settle(&mut h);
    h.get_by_label("16 devices selected");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Optional")
        .click();
    settle(&mut h);
    let p = h.state().profile().unwrap();
    assert!(p
        .devices
        .iter()
        .all(|d| d.criticality == pulse_core::Criticality::Optional));
    shot(&mut h, "inventory-bulk");
    h.get_by_label("Delete…").click();
    settle(&mut h);
    // Nothing gone before the confirmation.
    assert_eq!(h.state().profile().unwrap().devices.len(), 16);
    h.get_by_label("Cancel").click();
    settle(&mut h);
    assert_eq!(h.state().profile().unwrap().devices.len(), 16);
    h.get_by_label("Select none").click();
    settle(&mut h);
    h.get_by_label("FOH desk").click();
    settle(&mut h);
    shot(&mut h, "inventory-edit");
    h.get_by_label("Add check").click();
    settle(&mut h);
    h.get_by_label("TCP port").click();
    settle(&mut h);
    let d = h.state().profile().unwrap().devices[0].clone();
    assert_eq!(
        d.checks.len(),
        3,
        "ping, console query and the new TCP port"
    );
    h.get_by_label("Delete…").click();
    settle(&mut h);
    h.get_by_label("Delete").click();
    settle(&mut h);
    let p = h.state().profile().unwrap();
    assert_eq!(p.devices.len(), 15);
    assert!(p.devices.iter().all(|d| d.name != "FOH desk"));
}

#[test]
fn event_log_lists_changes_and_exports_csv() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    wait(&mut h, "the IEM rack down", 15, |a| {
        device_status(a, "IEM rack") == Status::Down
    });
    h.get_by_label_contains("Event log").click();
    settle(&mut h);
    assert_eq!(h.state().page, Page::Log);
    h.get_by_label("IEM rack");
    shot(&mut h, "log");
    let csv = h.state().log_csv();
    assert!(csv.starts_with("Time,Device,Area,Event,From,To,Cause\n"));
    assert!(
        csv.contains("IEM rack,Stage,Unknown -> Down,Unknown,Down,not reachable"),
        "{csv}"
    );
    let out = tempfile::tempdir().unwrap().keep().join("events.csv");
    assert!(h.state_mut().export_log(&out));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), csv);
}

#[test]
fn presets_bring_their_checks_and_new_check_kinds_can_be_edited() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    h.get_by_label_contains("Inventory").click();
    settle(&mut h);
    h.get_by_label("Add from preset").click();
    settle(&mut h);
    h.get_by_label("Behringer X32 / Midas M32").click();
    settle(&mut h);
    let p = h.state().profile().unwrap();
    let d = p.devices.last().unwrap();
    assert_eq!(d.kind, pulse_core::DeviceKind::Console);
    assert_eq!(
        d.checks[1].kind,
        pulse_core::CheckKind::Console {
            model: pulse_core::ConsoleModel::X32,
            port: None
        }
    );
    h.get_by_label("Console query");
    h.get_by_label("Add check").click();
    settle(&mut h);
    h.get_by_label("Art-Net universe").click();
    settle(&mut h);
    let d = h.state().profile().unwrap().devices.last().unwrap().clone();
    assert!(matches!(
        d.checks[2].kind,
        pulse_core::CheckKind::ArtNetUniverse { universe: 0, .. }
    ));
    h.get_by_label_contains("0 (0:0:0)");
    shot(&mut h, "inventory-preset");
}

#[test]
fn discovery_lists_new_known_and_missing_devices_and_adds_with_one_click() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    // An X32 nobody entered, and an Art-Net node at the demo's address.
    let now = pulse_net::monitor::now_ms();
    h.state().monitor.as_ref().unwrap().inject(|f| {
        let ip = std::net::Ipv4Addr::new(192, 0, 2, 99);
        f.consoles.insert(
            (ip, pulse_core::ConsoleModel::X32),
            pulse_net::found::ConsoleAnswer {
                model: pulse_core::ConsoleModel::X32,
                ip,
                name: "Monitor X32".into(),
                detail: "X32 · firmware 4.06".into(),
                at: now,
            },
        );
        f.artnet.nodes.insert(
            std::net::Ipv4Addr::LOCALHOST,
            (
                pulse_core::artnet::PollReply {
                    ip: std::net::Ipv4Addr::LOCALHOST,
                    short_name: "Node DS".into(),
                    ..Default::default()
                },
                now,
            ),
        );
    });
    settle(&mut h);
    h.get_by_label("Discovery  (1 new)").click();
    settle(&mut h);
    assert_eq!(h.state().page, Page::Discovery);
    h.get_by_label("Monitor X32");
    h.get_by_label("New (1)");
    h.get_by_label("In the inventory (1)");
    h.get_by_label("Scan…");
    shot(&mut h, "discovery");
    h.get_by_label("Add").click();
    settle(&mut h);
    let p = h.state().profile().unwrap();
    let d = p.devices.last().unwrap();
    assert_eq!(d.name, "Monitor X32");
    assert_eq!(d.address, "192.0.2.99");
    assert_eq!(d.checks.len(), 2);
    h.get_by_label("New (0)");
    h.get_by_role_and_label(egui::accesskit::Role::Tab, "Discovery");
    // The new desk is expected to answer its query: it is listed as not seen
    // once its answer is older than a minute.
    h.get_by_label_contains("Expected, not seen");
}

#[test]
fn pre_show_check_signs_off_and_writes_the_report() {
    let mut h = harness();
    let reports = tempfile::tempdir().unwrap().keep();
    h.state_mut().report_dir = Some(reports.clone());
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    wait(&mut h, "the dead devices down", 20, |a| {
        ["IEM rack", "Projector", "Video PC"]
            .iter()
            .all(|n| device_status(a, n) == Status::Down)
    });
    h.get_by_label("Pre-show check").click();
    settle(&mut h);
    assert_eq!(h.state().page, Page::PreShow);
    h.get_by_label("Start pre-show check").click();
    settle(&mut h);
    wait(&mut h, "every check ran", 30, |a| {
        a.preshow.finished.is_some()
    });
    h.get_by_label("Pre-show check  (done)");
    h.get_by_label("Your name").click();
    h.get_by_label("Your name").type_text("Test Person");
    settle(&mut h);
    // Three open problems: one acknowledged as known, the others released open.
    h.get_by_label("Known: IEM rack").click();
    wait(&mut h, "acknowledged", 3, |a| {
        a.overview().is_some_and(|o| o.acked.len() == 1)
    });
    h.get_by_label("Release with 2 open problems (listed in the report)")
        .click();
    settle(&mut h);
    shot(&mut h, "preshow");
    h.get_by_label("Technology released").click();
    settle(&mut h);
    let s = h.state().preshow.signed.clone().unwrap();
    assert_eq!(s.by, "Test Person");
    assert!(s.error.is_none(), "{:?}", s.error);
    let html = std::fs::read_to_string(s.html.unwrap()).unwrap();
    assert!(html.contains("Technology released by <b>Test Person</b>"));
    assert!(html.contains("Released with 3 known problems"), "{html}");
    assert!(html.contains("Acknowledged as known: known at the pre-show check"));
    let csv = std::fs::read_to_string(s.csv.unwrap()).unwrap();
    assert!(csv.lines().count() >= 14);
    assert!(s.at > 0);
    h.get_by_label_contains("Report: ");
    assert!(h.state().preshow.started.is_none());
    shot(&mut h, "preshow-signed");
}

#[test]
fn show_mode_is_calm_and_the_light_window_opens() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    wait(&mut h, "the IEM rack down", 15, |a| {
        device_status(a, "IEM rack") == Status::Down
    });
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Show")
        .click();
    settle(&mut h);
    assert_eq!(h.state().mode, pulse::Mode::Show);
    h.get_by_label("Show: Warning");
    h.get_by_label("Problem IEM rack: Down");
    // OK devices are not shown one by one, and there is no navigation.
    assert!(h.query_by_label("Device FOH desk: OK").is_none());
    assert!(h.query_by_label("Inventory  (16)").is_none());
    h.get_by_label("Sound on new problems");
    assert!(!h.state().settings.sound, "the sound is off by default");
    shot(&mut h, "show");
    h.get_by_label("Light window").click();
    settle(&mut h);
    h.get_by_label("Light window: Warning");
    shot(&mut h, "light-window");
    // In tests the window is embedded over the main one; closing it there:
    h.state_mut().show.light_window = false;
    settle(&mut h);
    assert!(h.query_by_label("Light window: Warning").is_none());
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Check")
        .click();
    settle(&mut h);
    h.get_by_label("Inventory  (16)");
}

#[test]
fn diagnose_shows_graphs_hints_and_tests_a_port() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    wait(&mut h, "the IEM rack down", 15, |a| {
        device_status(a, "IEM rack") == Status::Down
    });
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Diagnose")
        .click();
    settle(&mut h);
    // Problems first: the IEM rack (TEST-NET, outside this computer's networks).
    h.get_by_label_contains("No answer at all");
    h.get_by_label("FOH desk").click();
    settle(&mut h);
    wait(&mut h, "a few results", 10, |a| {
        a.monitor.as_ref().unwrap().with(|s| {
            let d = s
                .profile
                .devices
                .iter()
                .find(|d| d.name == "FOH desk")
                .unwrap();
            s.history
                .series(d.checks[0].id, pulse_core::Metric::LatencyMs)
                .is_some_and(|x| x.len() >= 3)
        })
    });
    h.get_by_label_contains("Graph Latency: ");
    h.get_by_label_contains("Graph Loss: ");
    assert!(h.query_by_label("Graph Latency: no data").is_none());
    shot(&mut h, "diagnose");
    h.get_by_label("Test port").scroll_to_me();
    settle(&mut h);
    shot(&mut h, "diagnose-port");
    h.get_by_label("Test port").click();
    wait(&mut h, "the port test", 5, |a| {
        a.diagnose
            .port_result
            .as_ref()
            .and_then(|(_, r)| r.lock().unwrap().clone())
            .is_some()
    });
    h.get_by_label_contains("Port 80");
}

/// A plain GET (the status page closes after each answer).
fn http_get(url: &str) -> String {
    use std::io::{Read, Write};
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut s = std::net::TcpStream::connect(host).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(
        s,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn the_status_page_shows_the_open_profile() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    wait(&mut h, "the IEM rack down", 15, |a| {
        device_status(a, "IEM rack") == Status::Down
    });
    h.get_by_label("Status page").click();
    settle(&mut h);
    let port = h.state().status_page.as_ref().unwrap().port;
    let url = format!("http://127.0.0.1:{port}/");
    h.get_by_label(&url);
    assert!(http_get(&url).contains("Pulse status page"));
    let api = http_get(&format!("{url}api/status"));
    assert!(
        api.contains("\"profile\":\"Demo: Riverside Hall\""),
        "{api}"
    );
    assert!(api.contains("\"name\":\"IEM rack\""), "{api}");
    // Read-only.
    {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            s,
            "POST /api/status HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n"
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("HTTP/1.1 405"), "{out}");
    }
    shot(&mut h, "status_page_on");
    h.get_by_label("Status page").click();
    settle(&mut h);
    assert!(h.state().status_page.is_none());
    assert!(!h.state().settings.status_page);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn devices_come_over_from_a_blueprint_exchange_file() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    h.state_mut().page = Page::Inventory;
    settle(&mut h);
    h.get_by_label("Import from Blueprint…");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Harbour.showtime.json");
    std::fs::write(
        &file,
        r#"{"format":"showtime-exchange","version":1,"production":{"name":"Harbour","venue":"x"},
           "devices":[
             {"name":"Si Impact","kind":"console","location":"FOH","model":"Soundcraft Si Impact","address":"127.0.0.1"},
             {"name":"MA3","kind":"console","location":"Light","model":"grandMA3 light","address":""},
             {"name":"FOH desk","kind":"console","location":"FOH","model":"X32","address":"10.0.0.1"}
           ]}"#,
    )
    .unwrap();
    h.state_mut().import_exchange(Some(file));
    settle(&mut h);
    h.get_by_label("Blueprint: 2 devices added, 1 without an address (switched off)");
    let p = h.state().profile().unwrap();
    assert_eq!(p.devices.len(), 18);
    let si = p.devices.iter().find(|d| d.name == "Si Impact").unwrap();
    assert!(si
        .checks
        .iter()
        .any(|c| c.kind == pulse_core::CheckKind::Tcp { port: 3804 }));
    // The demo's own FOH desk keeps its address.
    let foh = p.devices.iter().find(|d| d.name == "FOH desk").unwrap();
    assert_eq!(foh.address, "127.0.0.1");
    h.state_mut()
        .import_exchange(Some(dir.path().join("missing.json")));
    settle(&mut h);
    h.get_by_label_contains("Cannot import: ");
}

/// A fake NDI Screen on loopback: answers GET /status and takes POST /set.
/// Returns its port and the changes it got.
fn fake_player() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use pulse_core::player::{Display, Status as PStatus, Video};
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let state = Arc::new(Mutex::new(PStatus {
        player: "ndi-screen".into(),
        protocol: 1,
        version: "0.1.0".into(),
        host: "beamer-pc".into(),
        source: "CAM-PC (Cam 1)".into(),
        sources: vec!["CAM-PC (Cam 1)".into(), "CAM-PC (Cam 2)".into()],
        connected: true,
        video: Some(Video {
            width: 1920,
            height: 1080,
            fps: 50.0,
        }),
        received_fps: 50.0,
        shown_fps: 50.0,
        signal_age_ms: Some(10),
        displays: vec![
            Display {
                name: "Built-in".into(),
                width: 3024,
                height: 1964,
            },
            Display {
                name: "Beamer".into(),
                width: 1920,
                height: 1080,
            },
        ],
        on_display: Some("Beamer".into()),
        output: true,
        ..PStatus::default()
    }));
    let g = got.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let mut buf = vec![0u8; 8192];
            let mut n = 0;
            // Head and body arrive in one or two reads.
            for _ in 0..2 {
                let Ok(k) = c.read(&mut buf[n..]) else { break };
                n += k;
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if body.len() >= len {
                        break;
                    }
                }
            }
            let text = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = text.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
            if text.starts_with("POST /set") {
                g.lock().unwrap().push(body.to_string());
                let ch: pulse_core::player::Change = serde_json::from_str(body).unwrap();
                let mut s = state.lock().unwrap();
                if let Some(src) = ch.source {
                    s.source = src;
                }
                if let Some(t) = ch.test {
                    s.test = t;
                }
            }
            let out = serde_json::to_string(&*state.lock().unwrap()).unwrap();
            let _ = c.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                    out.len()
                )
                .as_bytes(),
            );
        }
    });
    (port, got)
}

#[test]
fn an_ndi_screen_shows_what_it_plays_and_takes_a_new_source() {
    let (port, got) = fake_player();
    let mut h = harness();
    let mut p = pulse_core::Profile::default();
    let id = p.add_preset(
        pulse_core::presets::Preset::NdiPlayer,
        "Beamer PC",
        "127.0.0.1",
    );
    for c in &mut p.device_mut(id).unwrap().checks {
        if let pulse_core::CheckKind::NdiPlayer { port: pp } = &mut c.kind {
            *pp = Some(port);
        }
    }
    h.state_mut().start_document(p, None);
    h.state_mut().selected = Some(id);
    settle(&mut h);
    wait(&mut h, "the player's answer", 15, |a| {
        a.monitor.as_ref().unwrap().with(|s| {
            s.engine
                .device(id)
                .is_some_and(|d| d.checks.len() == 2 && d.checks.values().all(|c| c.last.is_some()))
        })
    });
    assert_eq!(device_status(h.state(), "Beamer PC"), Status::Ok);
    h.get_by_label("NDI Screen");
    shot(&mut h, "ndi-screen");
    // In the NDI Screen card and in the check's card.
    assert_eq!(
        h.get_all_by_label_contains("Cam 1 1920x1080 at 50 fps on Beamer")
            .count(),
        2
    );
    // The first combo box of the card (in the panel on the right) is the source.
    h.get_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|n| n.rect().left() > 1000.0)
        .unwrap()
        .click();
    settle(&mut h);
    h.get_by_label("CAM-PC (Cam 2)").click();
    wait(&mut h, "the change at the player", 10, |_| {
        !got.lock().unwrap().is_empty()
    });
    assert_eq!(got.lock().unwrap()[0], r#"{"source":"CAM-PC (Cam 2)"}"#);
    wait(&mut h, "the new source in the panel", 10, |a| {
        a.player_shows("CAM-PC (Cam 2)")
    });
    h.get_by_label("Test pattern").click();
    wait(&mut h, "the test pattern change", 10, |_| {
        got.lock().unwrap().len() == 2
    });
    assert_eq!(got.lock().unwrap()[1], r#"{"test":true}"#);
}

fn actions(app: &App, name: &str) -> Vec<String> {
    app.monitor.as_ref().unwrap().with(|s| {
        s.log
            .iter()
            .filter(|e| e.kind == pulse_core::EventKind::Action && e.name == name)
            .map(|e| e.cause.clone())
            .collect()
    })
}

#[test]
fn a_sleeping_computer_is_woken_from_its_card_but_not_in_show_mode() {
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    wait(&mut h, "the Video PC asleep", 20, |a| {
        device_status(a, "Video PC") == Status::Down
    });
    h.get_by_label("Device Video PC: Down").click();
    settle(&mut h);
    // Show mode: everything to read, nothing to click.
    h.state_mut().mode = pulse::Mode::Show;
    settle(&mut h);
    h.get_by_label("Locked in Show mode. Switch to Check or Diagnose.");
    h.get_by_label("Wake").click();
    settle(&mut h);
    let id = h.state().selected.unwrap();
    h.state_mut().act(vec![id], pulse_core::control::Act::Wake);
    std::thread::sleep(Duration::from_millis(300));
    settle(&mut h);
    shot(&mut h, "wake-locked");
    assert!(actions(h.state(), "Video PC").is_empty());

    h.state_mut().mode = pulse::Mode::Check;
    settle(&mut h);
    shot(&mut h, "wake-before");
    h.get_by_label("Wake").click();
    wait(&mut h, "waking", 5, |a| {
        a.tiles()
            .iter()
            .any(|t| t.name == "Video PC" && t.cause.starts_with("waking…"))
    });
    h.get_by_label_contains("waking… (");
    shot(&mut h, "wake-waiting");
    wait(&mut h, "awake", 30, |a| {
        device_status(a, "Video PC") == Status::Ok && actions(a, "Video PC").len() == 2
    });
    shot(&mut h, "wake-done");
    assert!(actions(h.state(), "Video PC")[1].contains("answers after"));

    // All of them, and those of an area: nobody sleeps any more.
    h.get_by_label("Wake all").click();
    settle(&mut h);
    h.get_by_label_contains("Nothing to wake");
    h.get_by_label("Actions for Video").click();
    settle(&mut h);
    shot(&mut h, "area-actions");
    h.get_by_label("Wake computers").click();
    settle(&mut h);
    assert_eq!(actions(h.state(), "Video PC").len(), 2);
    h.state_mut().page = Page::Log;
    settle(&mut h);
    shot(&mut h, "wake-log");
}

#[test]
fn a_projector_is_switched_off_only_after_a_question() {
    const NAME: &str = "Stage projector";
    let mut h = harness();
    h.get_by_label("Try the demo").click();
    settle(&mut h);
    wait(&mut h, "the projector on", 20, |a| {
        device_status(a, NAME) == Status::Ok
    });
    let counted = |h: &Harness<'static, App>| actions(h.state(), NAME).len();
    h.get_by_label("Device Stage projector: OK").click();
    settle(&mut h);
    shot(&mut h, "projector-on");
    // Asked every time; "Cancel" and Show mode do nothing.
    h.get_by_label("Power off…").click();
    settle(&mut h);
    h.get_by_label("Switch off Stage projector?");
    shot(&mut h, "projector-confirm");
    h.get_by_label("Cancel").click();
    settle(&mut h);
    assert!(h.query_by_label("Switch off").is_none());
    h.get_by_label("Power off…").click();
    settle(&mut h);
    h.state_mut().mode = pulse::Mode::Show;
    settle(&mut h);
    assert!(h.query_by_label("Switch off").is_none());
    h.get_by_label("Power off…").click();
    h.get_by_label("Picture off").click();
    settle(&mut h);
    shot(&mut h, "projector-locked");
    h.state_mut().mode = pulse::Mode::Check;
    settle(&mut h);
    assert!(h.query_by_label("Switch off").is_none());
    assert_eq!(counted(&h), 0);

    h.get_by_label("Picture off").click();
    wait(&mut h, "no picture", 10, |a| actions(a, NAME).len() == 1);
    std::thread::sleep(Duration::from_millis(500));
    settle(&mut h);
    h.get_by_label("On, picture off");

    h.get_by_label("Power off…").click();
    settle(&mut h);
    h.get_by_label("Switch off").click();
    wait(&mut h, "switching off", 10, |a| {
        a.tiles()
            .iter()
            .any(|t| t.name == NAME && t.cause.starts_with("switching off…"))
    });
    std::thread::sleep(Duration::from_millis(500));
    settle(&mut h);
    h.get_by_label("Cooling down");
    shot(&mut h, "projector-cooling");
    wait(&mut h, "off", 30, |a| actions(a, NAME).len() == 3);
    settle(&mut h);
    h.get_by_label("Off");
    assert_eq!(device_status(h.state(), NAME), Status::Unknown);
    shot(&mut h, "projector-off");

    // On again with its area, then off for the area: the names are asked about.
    h.get_by_label("Actions for Video").click();
    settle(&mut h);
    shot(&mut h, "projector-area-menu");
    h.get_by_label("Projectors: power on").click();
    wait(&mut h, "on again", 30, |a| {
        device_status(a, NAME) == Status::Ok
    });
    h.get_by_label("Actions for Video").click();
    settle(&mut h);
    h.get_by_label("Projectors: power off…").click();
    settle(&mut h);
    shot(&mut h, "projector-area-confirm");
    h.get_by_label("Switch off Stage projector?");
    h.get_by_label("Cancel").click();
    settle(&mut h);

    // Ticked devices.
    h.state_mut().page = Page::Inventory;
    settle(&mut h);
    h.get_by_label("Select all").click();
    settle(&mut h);
    let before = counted(&h);
    h.get_by_label("Power off…").click();
    settle(&mut h);
    shot(&mut h, "projector-selected");
    h.get_by_label("Switch off").click();
    wait(&mut h, "the ticked ones switched off", 10, |a| {
        actions(a, NAME).len() > before
    });
    assert!(h.query_by_label("Switch off").is_none());
}

#[test]
fn the_mac_address_is_taken_over_from_the_network() {
    let mut h = harness();
    const MAC: pulse_core::wol::Mac = pulse_core::wol::Mac([0, 0x1b, 0x21, 0x0a, 0xbc, 5]);
    h.state_mut().neighbours = || vec![(std::net::Ipv4Addr::new(192, 0, 2, 7), MAC)];
    let mut p = pulse_core::Profile::default();
    for (n, mac) in [("Playback", ""), ("Spare", "00:1B:21:0A:BC:0")] {
        let id = p.add_device(pulse_core::DeviceKind::Computer, n, "192.0.2.7");
        let d = p.device_mut(id).unwrap();
        d.mac = mac.into();
        // What it is asked is this computer's business: it answers.
        d.checks[0].kind = pulse_core::CheckKind::Interface {
            name: pulse_net::interfaces::list()
                .into_iter()
                .find(|n| n.loopback)
                .unwrap()
                .name,
        };
    }
    h.state_mut().start_document(p, None);
    wait(&mut h, "an answer", 10, |a| {
        device_status(a, "Playback") == Status::Ok
    });
    h.get_by_label("Device Playback: OK").click();
    settle(&mut h);
    h.get_by_label("No MAC address yet");
    wait(&mut h, "the suggestion", 5, |_| true);
    std::thread::sleep(Duration::from_millis(200));
    settle(&mut h);
    shot(&mut h, "mac-suggestion");
    h.get_by_label("Use this MAC").click();
    settle(&mut h);
    let mac =
        |h: &Harness<'static, App>, i: usize| h.state().profile().unwrap().devices[i].mac.clone();
    assert_eq!(mac(&h, 0), "00:1B:21:0A:BC:05");
    assert!(h.query_by_label("Use this MAC").is_none());

    // The same in the inventory, where a typing error is pointed out.
    h.state_mut().page = Page::Inventory;
    settle(&mut h);
    h.get_by_label("Spare").click();
    settle(&mut h);
    std::thread::sleep(Duration::from_millis(200));
    settle(&mut h);
    // "0" counts as "00".
    h.get_by_label("The network shows 00:1B:21:0A:BC:05");
    let field = h.get_by_role_and_label(egui::accesskit::Role::TextInput, "MAC");
    field.click();
    field.type_text("x");
    settle(&mut h);
    h.get_by_label_contains("No MAC address, like");
    shot(&mut h, "inventory-mac");
    h.get_by_label("Use this MAC").click();
    settle(&mut h);
    assert_eq!(mac(&h, 1), "00:1B:21:0A:BC:05");
    h.get_by_label("Select all").click();
    settle(&mut h);
    h.get_by_label("Do now");
    h.get_by_label("Wake");
    shot(&mut h, "inventory-wake-selected");
}

/// What the screen reader sees: text, its rectangle in points, whether nothing may lie on it.
/// Lists scrolled on under the status bar are cut there and not drawn: they count no more.
fn drawn(h: &Harness<'static, App>, scale: f32) -> Vec<(String, egui::Rect, bool)> {
    use egui_kittest::kittest::NodeT;
    let mut out = Vec::new();
    for node in h.root().children_recursive() {
        let n = node.accesskit_node();
        let Some(b) = n.bounding_box() else { continue };
        // A long text inside a field is cut by the field, which counts itself.
        if n.parent()
            .is_some_and(|p| format!("{:?}", p.role()) == "TextInput")
        {
            continue;
        }
        let text = n
            .label()
            .or_else(|| n.value())
            .unwrap_or_default()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let rect = egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32 / scale, b.y0 as f32 / scale),
            egui::pos2(b.x1 as f32 / scale, b.y1 as f32 / scale),
        );
        let role = format!("{:?}", n.role());
        let solid = ["Label", "Button", "ComboBox", "TextInput"].contains(&role.as_str());
        out.push((text, rect, solid));
    }
    let bar = out.iter().find(|(t, ..)| t == "Status page").map(|b| b.1);
    if let Some(bar) = bar {
        const BAR: [&str; 5] = [" OK, ", " packets/s", " running", "Demo ", "aved"];
        for (text, rect, label) in &mut out {
            if rect.bottom() > bar.top() - 5.0 && !BAR.iter().any(|b| text.contains(b)) {
                *label = false;
            }
        }
    }
    out
}

/// Every page of the demo at the minimum size, 1280×720, 1920×1080 and 2560×1440, each at 100,
/// 150 and 200 % display scaling: nothing cut off at the sides, no texts on each other.
#[test]
fn every_size_and_scaling_fits() {
    config();
    let mut problems = Vec::new();
    for (w, h) in [
        (pulse::MIN_SIZE[0], pulse::MIN_SIZE[1]),
        (1280.0, 720.0),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
    ] {
        for scale in [1.0f32, 1.5, 2.0] {
            let size = [
                (w / scale).max(pulse::MIN_SIZE[0]),
                (h / scale).max(pulse::MIN_SIZE[1]),
            ];
            let mut app = App::new(&egui::Context::default(), None);
            app.dialogs = false;
            app.lan = false;
            app.demo_events = false;
            app.start.location = tempfile::tempdir().unwrap().keep();
            let mut b = Harness::builder()
                .with_size(egui::vec2(size[0], size[1]))
                .with_pixels_per_point(scale);
            if std::env::var_os("PULSE_SHOTS").is_some() {
                b = b.wgpu();
            }
            let mut harness = b.build_ui_state(
                |ui, app: &mut App| {
                    app.logic(ui.ctx());
                    app.ui_root(ui);
                },
                app,
            );
            pulse::theme::apply(&harness.ctx);
            settle(&mut harness);
            let window = harness.ctx.content_rect();
            let name = format!("size-{}x{}@{scale}", size[0] as u32, size[1] as u32);
            let mut check = |h: &mut Harness<'static, App>, page: &str| {
                let items = drawn(h, scale);
                assert!(items.len() > 5, "{page}: only {} texts seen", items.len());
                for p in pulse::ui_kit::layout_problems(window, &items) {
                    problems.push(format!("{name} {page}: {p}"));
                }
                shot(h, &format!("{name}-{page}"));
            };
            check(&mut harness, "start");
            harness.get_by_label("Try the demo").click();
            settle(&mut harness);
            wait(&mut harness, "the IEM rack down", 15, |a| {
                device_status(a, "IEM rack") == Status::Down
            });
            check(&mut harness, "monitor");
            for page in [Page::Inventory, Page::PreShow, Page::Discovery, Page::Log] {
                harness.state_mut().page = page;
                settle(&mut harness);
                check(&mut harness, &format!("{page:?}").to_lowercase());
            }
            for (mode, label) in [
                (pulse::Mode::Show, "show"),
                (pulse::Mode::Diagnose, "diagnose"),
            ] {
                harness.state_mut().mode = mode;
                settle(&mut harness);
                check(&mut harness, label);
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A made-up two-hour show, written as Pulse writes it.
fn write_show(dir: &std::path::Path, name: &str) {
    use pulse_core::model::{CheckKind, DeviceKind, Profile};
    use pulse_core::probe::{Depth, Metric, Outcome, ProbeResult};
    let mut p = Profile {
        name: "School hall".into(),
        ..Profile::default()
    };
    for (k, n) in [
        (DeviceKind::Console, "FOH desk"),
        (DeviceKind::Stagebox, "Stagebox left"),
        (DeviceKind::Stagebox, "Stagebox right"),
        (DeviceKind::Tablet, "iPad stage manager"),
        (DeviceKind::Switch, "Switch FOH"),
    ] {
        p.add_device(k, n, "10.0.0.1");
    }
    p.add_check(p.devices[0].id, CheckKind::Tcp { port: 80 });
    let t0 = pulse::app::now_ms() - 7_200_000;
    let mut e = pulse_core::Engine::new(&p, t0);
    let mut r = pulse_core::recording::Recorder::new(&p, "1.4.0", t0);
    let mut lines = Vec::new();
    for s in (0..7200u64).step_by(5) {
        let at = t0 + s * 1000;
        for (i, d) in p.devices.iter().enumerate() {
            for c in &d.checks {
                let down = i == 1 && (3000..3200).contains(&s) || i == 3 && s % 1500 < 40;
                let mut x = ProbeResult::new(
                    if down { Outcome::Fail } else { Outcome::Ok },
                    Depth::Reachable,
                    "no answer",
                );
                if i == 4 && s == 5000 {
                    x.notes
                        .push("timecode dropout of 300 ms before 01:02:03:04".into());
                }
                if !down {
                    let v = 2.0 + ((s / 5 * 7 + i as u64) % 13) as f64 * 0.3;
                    x.metrics.push((Metric::LatencyMs, v));
                }
                r.result(c.id, &x);
                for ev in e.apply(&p, d.id, c.id, &x, at) {
                    r.event(&ev);
                }
            }
        }
        r.status(&e, &e.overview(&p), at);
        lines.extend(r.take(at));
    }
    lines.extend(r.finish(t0 + 7_200_000));
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{name}.pulserec")), lines.join("\n")).unwrap();
}

#[test]
fn the_show_history_records_and_shows_a_timeline() {
    let mut h = harness();
    h.state_mut().record_after = 0;
    let dir = tempfile::tempdir().unwrap().keep();
    let path = dir.join("Hall.pulse");
    let mut p = pulse_core::Profile::default();
    p.add_device(pulse_core::DeviceKind::Computer, "Playback", "127.0.0.1");
    pulse_core::profile::save(&p, &path).unwrap();
    h.state_mut().open(Some(path));
    // The running show is recorded and can be looked at.
    let rec = dir.join("Recordings");
    wait(&mut h, "the recording", 10, |_| {
        pulse_net::recorder::list(&rec).len() == 1
    });
    h.get_by_label("Show history").click();
    wait(&mut h, "the running show", 15, |a| {
        a.history
            .shown
            .as_ref()
            .is_some_and(|(_, r)| !r.complete && r.devices.len() == 1)
    });
    h.get_by_label_contains("History Playback");

    // An older show: what was down, for how long, and the zoom.
    write_show(&rec, "Old show");
    h.state_mut().history.file = Some(rec.join("Old show.pulserec"));
    wait(&mut h, "the old show", 10, |a| {
        a.history.shown.as_ref().is_some_and(|(_, r)| r.complete)
    });
    shot(&mut h, "history");
    h.get_by_label("History Stagebox left: down 3 min 15 s")
        .click();
    settle(&mut h);
    h.get_by_label_contains("History graph Latency, Ping");
    h.get_by_label("Problems only").click();
    settle(&mut h);
    assert!(h.query_by_label_contains("History Switch FOH").is_none());
    h.get_by_label_contains("History iPad stage manager");
    let t = h.state().history.shown.as_ref().unwrap().1.start as f64;
    h.state_mut().history.view = Some((t + 2_700_000.0, t + 3_600_000.0));
    settle(&mut h);
    shot(&mut h, "history-device");
    h.get_by_label("Whole show").click();
    settle(&mut h);
    assert!(h.state().history.view.is_none());
    for (w, hh) in [(900.0, 600.0), (1920.0, 1080.0)] {
        h.set_size(egui::vec2(w, hh));
        settle(&mut h);
        shot(&mut h, &format!("history-{w}"));
    }
    // Closing the profile ends the recording properly.
    h.state_mut().close_profile();
    wait(&mut h, "the end", 5, |_| {
        pulse_net::recorder::list(&rec).iter().all(|f| {
            std::fs::read_to_string(f)
                .ok()
                .and_then(|t| pulse_core::recording::Recording::read(&t).ok())
                .is_some_and(|r| r.complete)
        })
    });
}

#[test]
fn devices_behind_a_switch_and_its_ports() {
    let mut h = harness();
    let mut p = pulse_core::Profile::default();
    use pulse_core::presets::Preset;
    let sw = p.add_preset(Preset::ManagedSwitch, "Switch FOH", "127.0.0.1");
    let desk = p.add_preset(Preset::X32, "Desk", "127.0.0.1");
    p.device_mut(desk).unwrap().behind = Some(sw);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Hall.pulse");
    pulse_core::profile::save(&p, &path).unwrap();
    h.state_mut().open(Some(path.clone()));
    settle(&mut h);
    h.state_mut().page = pulse::app::Page::Inventory;
    h.state_mut().inventory.selection = [desk].into_iter().collect();
    settle(&mut h);
    shot(&mut h, "inventory-behind");
    h.state_mut().inventory.selection = [sw].into_iter().collect();
    settle(&mut h);
    h.get_by_label("must have 1 Gbit/s");
    shot(&mut h, "inventory-switch");
    h.state_mut().inventory.selection = [sw, desk].into_iter().collect();
    settle(&mut h);
    shot(&mut h, "inventory-behind-bulk");
    // Saved and read back.
    assert_eq!(
        pulse_core::profile::load(&path)
            .unwrap()
            .device(desk)
            .unwrap()
            .behind,
        Some(sw)
    );
}

// ------------------------------------------------------------ profiles are never lost

/// A saved profile with one device, open; returns its file.
fn open_saved(h: &mut Harness<'static, App>) -> PathBuf {
    let path = tempfile::tempdir().unwrap().keep().join("Hall.pulse");
    let mut p = pulse_core::Profile {
        name: "Hall".into(),
        ..Default::default()
    };
    p.add_device(pulse_core::DeviceKind::Computer, "Playback", "127.0.0.1");
    pulse_core::profile::save(&p, &path).unwrap();
    h.state_mut().open(Some(path.clone()));
    settle(h);
    path
}

/// The profile's folder is gone (a stick was pulled out) and cannot be made again.
fn pull_out(path: &std::path::Path) {
    let dir = path.parent().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::write(dir, "not a folder").unwrap();
}

fn rename(h: &mut Harness<'static, App>, name: &str) {
    h.state_mut().edit(|p| p.devices[0].name = name.to_string());
}

#[test]
fn closing_a_profile_that_cannot_be_saved_keeps_it_open() {
    let mut h = harness();
    let path = open_saved(&mut h);
    rename(&mut h, "Playback B");
    pull_out(&path);
    h.state_mut().close_profile();
    settle(&mut h);
    let p = h.state().profile().expect("still open");
    assert_eq!(p.devices[0].name, "Playback B");
    assert!(h.state().monitor.is_some(), "and still watched");
    let notice = &h.state().notice.as_ref().unwrap().0;
    assert!(notice.contains("Could not save"), "{notice}");
}

#[test]
fn the_window_asks_twice_before_unsaved_changes_are_lost() {
    let mut h = harness();
    let path = open_saved(&mut h);
    rename(&mut h, "Playback B");
    pull_out(&path);
    let close = |h: &mut Harness<'static, App>| {
        let root = egui::ViewportId::ROOT;
        let info = h.input_mut().viewports.entry(root).or_default();
        info.events.push(egui::ViewportEvent::Close);
        h.step();
        let cancelled = h.output().viewport_output[&root]
            .commands
            .contains(&egui::ViewportCommand::CancelClose);
        let info = h.input_mut().viewports.entry(root).or_default();
        info.events.clear();
        h.step();
        cancelled
    };
    assert!(close(&mut h), "the first try stays open and says why");
    assert!(h.state().profile().is_some());
    assert!(!close(&mut h), "the second one closes");
}

#[test]
fn opening_another_profile_saves_the_edits_of_this_one() {
    let mut h = harness();
    let first = open_saved(&mut h);
    rename(&mut h, "Playback B");
    // Before the edit was written by itself.
    let second = open_saved(&mut h);
    assert_ne!(first, second);
    let saved = pulse_core::profile::load(&first).unwrap();
    assert_eq!(saved.devices[0].name, "Playback B");
    assert_eq!(
        h.state().doc.as_ref().unwrap().path.as_deref(),
        Some(second.as_path())
    );
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn a_damaged_file_dropped_on_the_window_leaves_the_open_profile_alone() {
    let mut h = harness();
    let path = open_saved(&mut h);
    let bad = path.with_file_name("Broken.pulse");
    std::fs::write(&bad, "{ not a profile").unwrap();
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(bad)));
    settle(&mut h);
    let doc = h.state().doc.as_ref().expect("still open");
    assert_eq!(doc.path.as_deref(), Some(path.as_path()));
    let notice = &h.state().notice.as_ref().unwrap().0;
    assert!(notice.contains("Could not open"), "{notice}");
}

#[test]
fn saving_by_itself_does_not_try_again_every_frame() {
    let mut h = harness();
    let path = open_saved(&mut h);
    rename(&mut h, "Playback B");
    pull_out(&path);
    wait(&mut h, "the failed save", 5, |a| {
        a.notice
            .as_ref()
            .is_some_and(|(t, _, _)| t.contains("Could not save"))
    });
    let first = h.state().notice.as_ref().unwrap().2;
    settle(&mut h);
    settle(&mut h);
    assert_eq!(h.state().notice.as_ref().unwrap().2, first);
    assert!(h.state().doc.as_ref().unwrap().dirty);
}

// ------------------------------------------------------------ pre-show check

#[test]
fn a_pre_show_check_finishes_while_another_page_is_open() {
    let mut h = harness();
    open_saved(&mut h);
    h.state_mut().page = Page::PreShow;
    settle(&mut h);
    h.get_by_label("Start pre-show check").click();
    h.step();
    h.state_mut().page = Page::Monitor;
    wait(&mut h, "the end of the check", 20, |a| {
        a.preshow.finished.is_some()
    });
    h.get_by_label("Pre-show check  (done)");
}

#[test]
fn a_clock_set_back_does_not_hold_up_the_pre_show_check() {
    let mut h = harness();
    open_saved(&mut h);
    h.state_mut().page = Page::PreShow;
    h.state_mut().start_preshow();
    // As if the check had started an hour from now.
    h.state_mut().preshow.started = Some(pulse::app::now_ms() + 3_600_000);
    h.state_mut().preshow.finished = None;
    wait(&mut h, "the end of the check", 20, |a| {
        a.preshow.finished.is_some()
    });
}

// ------------------------------------------------------------ show mode and diagnosis

/// `n` devices that never answer (TEST-NET), all with a problem at once.
fn many_down(h: &mut Harness<'static, App>, n: usize) {
    let mut p = pulse_core::Profile::default();
    for i in 0..n {
        let id = p.add_device(
            pulse_core::DeviceKind::Computer,
            &format!("Computer with a rather long name in rack number {i}"),
            &format!("192.0.2.{}", i + 1),
        );
        let d = p.device_mut(id).unwrap();
        d.area = format!("Area {}", i % 3);
        d.hysteresis.fail_after = 1;
    }
    h.state_mut().start_document(p, None);
    wait(h, "everything down", 30, |a| {
        a.tiles().iter().all(|t| t.status == Status::Down)
    });
}

#[test]
fn show_mode_scrolls_when_many_devices_have_a_problem() {
    let mut h = harness();
    many_down(&mut h, 30);
    h.set_size(egui::vec2(900.0, 600.0));
    h.state_mut().mode = pulse::Mode::Show;
    settle(&mut h);
    shot(&mut h, "show-many");
    let window = h.ctx.content_rect();
    let last = |h: &Harness<'static, App>| h.get_by_label("Area 2").rect();
    if !window.contains_rect(last(&h)) {
        h.hover_at(egui::pos2(300.0, 400.0));
        h.step();
        for _ in 0..80 {
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -200.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            h.step();
        }
    }
    assert!(
        window.contains_rect(last(&h)),
        "the areas cannot be reached: {:?}",
        last(&h)
    );
}

#[test]
fn acknowledged_problems_are_not_called_every_device_answers() {
    let mut h = harness();
    many_down(&mut h, 1);
    let id = h.state().tiles()[0].id;
    h.state()
        .monitor
        .as_ref()
        .unwrap()
        .ack(id, "off on purpose");
    wait(&mut h, "acknowledged", 3, |a| {
        a.overview().is_some_and(|o| o.acked.len() == 1)
    });
    h.state_mut().mode = pulse::Mode::Show;
    settle(&mut h);
    assert!(h
        .query_by_label_contains("Every device answers as expected.")
        .is_none());
    h.get_by_label_contains("apart from the acknowledged");
}

#[test]
fn a_note_is_not_carried_over_to_another_device() {
    let mut h = harness();
    many_down(&mut h, 2);
    h.state_mut().mode = pulse::Mode::Show;
    settle(&mut h);
    h.get_by_label_contains("rack number 0: Down").click();
    settle(&mut h);
    h.state_mut().ack_note = "power is off".into();
    h.get_by_label_contains("rack number 1: Down").click();
    settle(&mut h);
    assert_eq!(h.state().ack_note, "");
}

#[test]
fn diagnose_goes_on_with_another_device_when_the_chosen_one_is_gone() {
    let mut h = harness();
    open_saved(&mut h);
    h.state_mut().mode = pulse::Mode::Diagnose;
    h.state_mut().selected = Some(9_999);
    settle(&mut h);
    h.get_by_label("Check now");
}

#[test]
fn a_new_profile_from_the_menu_has_a_place_to_go() {
    let mut h = harness();
    open_saved(&mut h);
    h.state_mut().start.location = PathBuf::new();
    h.get_by_label("File").click();
    settle(&mut h);
    h.get_by_label_contains("New profile…").click();
    settle(&mut h);
    assert!(h.state().doc.is_none() && h.state().start.form);
    assert!(!h.state().start.location.as_os_str().is_empty());
}

/// Long names and causes, many devices, the narrowest window, the detail panel open: every page
/// and mode keeps its texts inside the window and apart.
#[test]
fn long_names_fit_the_smallest_window() {
    let mut h = harness();
    many_down(&mut h, 12);
    h.state_mut().edit(|p| {
        p.name = "The open air theatre at the old harbour, main stage and tent".into();
        p.devices[1].area = "Backstage corridor behind the orchestra pit".into();
    });
    h.set_size(egui::vec2(pulse::MIN_SIZE[0], pulse::MIN_SIZE[1]));
    settle(&mut h);
    let window = h.ctx.content_rect();
    let id = h.state().tiles()[0].id;
    let mut problems = Vec::new();
    let mut check = |h: &mut Harness<'static, App>, what: &str| {
        settle(h);
        for p in pulse::ui_kit::layout_problems(window, &drawn(h, 1.0)) {
            problems.push(format!("{what}: {p}"));
        }
        shot(h, &format!("long-{what}"));
    };
    check(&mut h, "monitor");
    h.state_mut().selected = Some(id);
    check(&mut h, "detail");
    h.state_mut().mode = pulse::Mode::Show;
    check(&mut h, "show-detail");
    h.state_mut().selected = None;
    check(&mut h, "show");
    h.state_mut().mode = pulse::Mode::Diagnose;
    check(&mut h, "diagnose");
    h.state_mut().mode = pulse::Mode::Check;
    for page in [Page::PreShow, Page::Log, Page::Discovery, Page::Inventory] {
        h.state_mut().page = page;
        if page == Page::PreShow {
            h.state_mut().start_preshow();
        }
        check(&mut h, &format!("{page:?}").to_lowercase());
    }
    h.state_mut().inventory.selection = [id].into_iter().collect();
    check(&mut h, "inventory-one");
    // The whole editor with every kind of check, at the smallest width.
    h.state_mut().edit(|p| {
        for k in pulse_core::CheckKind::templates() {
            p.add_check(id, k);
        }
    });
    h.set_size(egui::vec2(pulse::MIN_SIZE[0], 2600.0));
    settle(&mut h);
    let window = h.ctx.content_rect();
    settle(&mut h);
    for p in pulse::ui_kit::layout_problems(window, &drawn(&h, 1.0)) {
        problems.push(format!("editor: {p}"));
    }
    shot(&mut h, "long-editor");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn empty_pages_say_what_to_do() {
    let mut h = harness();
    h.state_mut()
        .start_document(pulse_core::Profile::default(), None);
    settle(&mut h);
    h.get_by_label("No devices yet");
    shot(&mut h, "empty-monitor");
    h.get_by_label("Add devices in the inventory").click();
    settle(&mut h);
    assert_eq!(h.state().page, Page::Inventory);
    shot(&mut h, "empty-inventory");
    for (page, name) in [
        (Page::Log, "log"),
        (Page::History, "history"),
        (Page::PreShow, "preshow"),
    ] {
        h.state_mut().page = page;
        settle(&mut h);
        shot(&mut h, &format!("empty-{name}"));
    }
}

/// The light window at several sizes: beside or below each other, for each light.
#[test]
fn the_light_window_draws_every_light_at_every_size() {
    use pulse_core::status::Overview;
    let mut h = harness();
    many_down(&mut h, 5);
    let mut o: Overview = h.state().overview().unwrap();
    for (light, w, hh) in [
        (Status::Warn, 900.0, 600.0),
        (Status::Down, 320.0, 220.0),
        (Status::Ok, 1920.0, 1080.0),
        (Status::Unknown, 400.0, 700.0),
    ] {
        o.light = light;
        if matches!(light, Status::Ok | Status::Unknown) {
            o.reasons.clear();
        }
        let shown = o.clone();
        let mut b = Harness::builder().with_size(egui::vec2(w, hh));
        if std::env::var_os("PULSE_SHOTS").is_some() {
            b = b.wgpu();
        }
        let mut x = b.build_ui(move |ui| {
            pulse::app_show::big_light(ui, Some(&shown), "Riverside Hall");
        });
        pulse::theme::apply(&x.ctx);
        x.step();
        x.step();
        x.get_by_label(&format!("Light window: {}", light.label()));
        if let Some(dir) = std::env::var_os("PULSE_SHOTS").map(PathBuf::from) {
            if let Ok(img) = x.render() {
                let _ = img.save(dir.join(format!("light-{}.png", light.label())));
            }
        }
    }
}
