//! NDI Screen: a small player without a UI on a show computer that shows one
//! NDI source full screen on a display (its own repository). Pulse watches
//! it (`GET /status` on TCP 7472) and, when the user says so in the detail
//! panel, changes what it shows (`POST /set`). This is the shared format and
//! how an answer is judged. The only place where Pulse changes a device.

use crate::probe::Outcome;
use serde::{Deserialize, Serialize};

pub const PORT: u16 = 7472;
pub const STATUS_PATH: &str = "/status";
pub const SET_PATH: &str = "/set";
/// The control protocol Pulse speaks.
pub const PROTOCOL: u32 = 1;
/// No picture for this long while a source is chosen: no signal.
pub const SIGNAL_LOST_MS: u64 = 2000;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    #[default]
    Fit,
    Fill,
    Stretch,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Fit, Fit::Fill, Fit::Stretch];
    pub fn label(self) -> &'static str {
        match self {
            Fit::Fit => "Fit (black bars)",
            Fit::Fill => "Fill (crop)",
            Fit::Stretch => "Stretch",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Display {
    pub name: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Video {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

/// The player's answer to `GET /status`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Status {
    /// "ndi-screen"
    pub player: String,
    pub protocol: u32,
    pub version: String,
    pub host: String,
    /// The chosen NDI source; empty: none.
    pub source: String,
    /// The NDI sources the player sees.
    pub sources: Vec<String>,
    pub connected: bool,
    pub video: Option<Video>,
    pub received_fps: f64,
    pub shown_fps: f64,
    pub signal_age_ms: Option<u64>,
    /// The chosen display; empty: automatic (the last one that is not the main display).
    pub display: String,
    pub displays: Vec<Display>,
    /// Where the picture is now.
    pub on_display: Option<String>,
    pub fit: Fit,
    pub output: bool,
    pub test: bool,
    pub error: String,
}

/// A change for `POST /set`: only the fields given change.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Change {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<Fit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<bool>,
}

impl Change {
    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// The part of an NDI name after the machine: "PC (Cam 1)" -> "Cam 1".
pub fn short_source(s: &str) -> &str {
    match (s.find(" ("), s.ends_with(')')) {
        (Some(i), true) => &s[i + 2..s.len() - 1],
        _ => s,
    }
}

/// "DELL U2720Q (3840x2160)"
pub fn display_label(d: &Display) -> String {
    format!("{} ({}x{})", d.name, d.width, d.height)
}

/// How an answer is judged. Black on the display (no source, no signal, no
/// display) is a failure; test pattern and output switched off are warnings
/// (on purpose, but not the show).
pub fn judge(s: &Status) -> (Outcome, String) {
    if !s.error.is_empty() && s.on_display.is_none() && s.output {
        return (Outcome::Fail, format!("{}: {}", s.host, s.error));
    }
    if !s.output {
        return (
            Outcome::Degraded,
            format!("{}: output switched off", s.host),
        );
    }
    let Some(on) = &s.on_display else {
        let what = if s.display.is_empty() {
            "no display".to_string()
        } else {
            format!("display {} is not connected", s.display)
        };
        return (Outcome::Fail, format!("{}: {what}", s.host));
    };
    if s.test {
        return (
            Outcome::Degraded,
            format!("{}: test pattern on {on}", s.host),
        );
    }
    if s.source.is_empty() {
        return (
            Outcome::Fail,
            format!("{}: no source chosen (black)", s.host),
        );
    }
    let src = short_source(&s.source);
    if !s.error.is_empty() {
        return (Outcome::Fail, format!("{}: {}", s.host, s.error));
    }
    let lost = s.signal_age_ms.is_none_or(|a| a > SIGNAL_LOST_MS);
    if lost {
        let why = if s.connected {
            "connected, but no picture"
        } else if s.sources.iter().any(|x| x == &s.source) {
            "not connected"
        } else {
            "source not found on the network"
        };
        return (Outcome::Fail, format!("No signal from {src}: {why}"));
    }
    let size = s
        .video
        .as_ref()
        .map(|v| format!(" {}x{}", v.width, v.height))
        .unwrap_or_default();
    let fps = s.received_fps;
    let msg = format!("{src}{size} at {fps:.0} fps on {on}");
    // Fewer pictures than the source says it sends: the network or the computer is too slow.
    let want = s.video.as_ref().map_or(0.0, |v| v.fps);
    if want > 0.0 && fps < want * 0.8 {
        return (
            Outcome::Degraded,
            format!("{msg}, but the source sends {want:.0} fps"),
        );
    }
    (Outcome::Ok, msg)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn playing() -> Status {
        Status {
            player: "ndi-screen".into(),
            protocol: 1,
            host: "beamer-pc".into(),
            source: "CAM-PC (Cam 1)".into(),
            sources: vec!["CAM-PC (Cam 1)".into()],
            connected: true,
            video: Some(Video {
                width: 1920,
                height: 1080,
                fps: 50.0,
            }),
            received_fps: 50.0,
            shown_fps: 50.0,
            signal_age_ms: Some(15),
            on_display: Some("Beamer".into()),
            output: true,
            ..Status::default()
        }
    }

    #[test]
    fn judging() {
        assert_eq!(
            judge(&playing()),
            (Outcome::Ok, "Cam 1 1920x1080 at 50 fps on Beamer".into())
        );
        let lost = Status {
            signal_age_ms: Some(5000),
            connected: false,
            ..playing()
        };
        assert_eq!(
            judge(&lost),
            (Outcome::Fail, "No signal from Cam 1: not connected".into())
        );
        let gone = Status {
            sources: vec![],
            ..lost.clone()
        };
        assert!(judge(&gone).1.contains("not found"));
        let slow = Status {
            received_fps: 20.0,
            ..playing()
        };
        assert_eq!(judge(&slow).0, Outcome::Degraded);
        let test = Status {
            test: true,
            ..playing()
        };
        assert_eq!(judge(&test).0, Outcome::Degraded);
        let off = Status {
            output: false,
            on_display: None,
            ..playing()
        };
        assert_eq!(judge(&off).0, Outcome::Degraded);
        let none = Status {
            source: String::new(),
            ..playing()
        };
        assert_eq!(judge(&none).0, Outcome::Fail);
        let unplugged = Status {
            on_display: None,
            display: "Beamer".into(),
            ..playing()
        };
        assert_eq!(
            judge(&unplugged).1,
            "beamer-pc: display Beamer is not connected"
        );
        let no_ndi = Status {
            error: "NDI runtime not found".into(),
            ..playing()
        };
        assert_eq!(judge(&no_ndi).0, Outcome::Fail);
    }

    #[test]
    fn reads_the_players_answer() {
        // As NDI Screen 0.1.0 sends it.
        let j = r#"{"player":"ndi-screen","protocol":1,"version":"0.1.0","host":"pc","source":"","sources":["A (B)"],"connected":false,"video":null,"received_fps":0.0,"shown_fps":1.8,"signal_age_ms":null,"display":"","displays":[{"name":"Monitor #1","width":1920,"height":1080}],"on_display":"Monitor #1","fit":"fit","output":true,"test":false,"error":""}"#;
        let s: Status = serde_json::from_str(j).unwrap();
        assert_eq!(s.displays.len(), 1);
        assert_eq!(s.fit, Fit::Fit);
        let c = Change {
            source: Some("A (B)".into()),
            fit: Some(Fit::Fill),
            ..Change::default()
        };
        assert_eq!(c.json(), r#"{"source":"A (B)","fit":"fill"}"#);
        assert_eq!(short_source("A (B)"), "B");
        assert_eq!(short_source("plain"), "plain");
    }
}
