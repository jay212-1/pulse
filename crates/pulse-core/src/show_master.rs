//! Show Master's state (`GET /api/v1/health`, from 1.8.0 on): is this
//! computer ready for the show, and is the backup computer really a copy of
//! the main one? Pulse only reads.

use crate::probe::Outcome;
use serde::Deserialize;

pub const PORT: u16 = 7400;
pub const PATH: &str = "/api/v1/health";

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Health {
    /// "show-master"
    pub app: String,
    pub version: String,
    /// edit, rehearsal, live
    pub mode: String,
    pub show_hash: String,
    /// Only while the view page needs no PIN.
    pub show: Option<String>,
    pub problems: Vec<String>,
    pub cues: u64,
    pub missing_files: u64,
    /// Pre-flight errors, missing files included.
    pub errors: u64,
    pub cue_errors: u64,
    pub audio: Audio,
    pub link: Link,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Audio {
    /// No real device is open.
    pub silent: bool,
    pub device: Option<String>,
    pub error: bool,
    /// Since the program started.
    pub underruns: u64,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Link {
    /// off, main, backup
    pub role: String,
    pub connected: bool,
    pub taken_over: bool,
    pub backup_took_over: bool,
}

fn count(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn finish(fail: Vec<String>, warn: Vec<String>, ok: String) -> (Outcome, String) {
    let outcome = if !fail.is_empty() {
        Outcome::Fail
    } else if !warn.is_empty() {
        Outcome::Degraded
    } else {
        return (Outcome::Ok, ok);
    };
    (outcome, [fail, warn].concat().join(", "))
}

/// What is wrong: (does not work, worth a look).
fn faults(h: &Health, new_underruns: u64) -> (Vec<String>, Vec<String>) {
    let (mut fail, mut warn) = (Vec::new(), Vec::new());
    if h.missing_files > 0 {
        fail.push(count(
            h.missing_files,
            "audio file missing",
            "audio files missing",
        ));
    }
    if h.audio.silent {
        fail.push("no audio device is open (silent output)".into());
    } else if h.audio.error {
        warn.push("the audio device reports an error".into());
    }
    // The silent output is one of the errors, too.
    let other = h
        .errors
        .saturating_sub(h.missing_files)
        .saturating_sub(u64::from(h.audio.silent));
    if other > 0 {
        let first = h
            .problems
            .iter()
            .find(|p| !p.contains("file not found") && !p.contains("No audio device"));
        warn.push(match first {
            Some(p) if other == 1 => p.clone(),
            Some(p) => format!("{p} and {} more", other - 1),
            None => count(other, "pre-flight error", "pre-flight errors"),
        });
    }
    if h.cue_errors > 0 {
        warn.push(count(
            h.cue_errors,
            "cue with an error",
            "cues with an error",
        ));
    }
    if new_underruns > 0 {
        warn.push(count(
            new_underruns,
            "audio dropout (underrun) in the last minute",
            "audio dropouts (underruns) in the last minute",
        ));
    }
    if h.link.backup_took_over {
        warn.push("the backup computer has taken over".into());
    } else if h.link.role == "main" && !h.link.connected {
        warn.push("the backup computer is not connected".into());
    } else if h.link.role == "backup" && h.link.taken_over {
        warn.push("has taken over from the main computer".into());
    } else if h.link.role == "backup" && !h.link.connected {
        warn.push("hears nothing from the main computer".into());
    }
    (fail, warn)
}

fn name(h: &Health) -> String {
    match &h.show {
        Some(n) if !n.is_empty() => format!("\"{n}\""),
        _ => format!("show {}", h.show_hash),
    }
}

pub fn judge(h: &Health, new_underruns: u64) -> (Outcome, String) {
    let (fail, warn) = faults(h, new_underruns);
    let ok = format!(
        "{}, {} mode, {}",
        name(h),
        h.mode,
        count(h.cues, "cue", "cues")
    );
    finish(fail, warn, ok)
}

/// The backup computer `b` next to the main computer `main`.
pub fn compare(main: &Health, b: &Health, new_underruns: u64) -> (Outcome, String) {
    let (mut fail, mut warn) = faults(b, new_underruns);
    if b.show_hash.is_empty() || main.show_hash.is_empty() {
        warn.push("cannot compare the shows: Show Master tells no fingerprint".into());
    } else if b.show_hash != main.show_hash {
        let t = if main.show.is_some() && b.show.is_some() && main.show != b.show {
            format!("has {} loaded, the main has {}", name(b), name(main))
        } else {
            "its show differs from the main's".into()
        };
        // While somebody edits, the copy is a moment behind.
        if main.mode == "edit" && b.link.role == "backup" && b.link.connected {
            warn.push(t);
        } else {
            fail.push(t);
        }
    }
    if b.version != main.version {
        warn.push(format!(
            "Show Master {} here, {} on the main",
            b.version, main.version
        ));
    }
    if b.link.role != "backup" {
        warn.push("is not set up as backup (Show Master: Setup > Remote)".into());
    } else if main.link.role != "main" {
        warn.push("the main computer is not set up as main".into());
    } else if !b.link.taken_over && b.mode != main.mode {
        warn.push(format!(
            "in {} mode, the main in {} mode",
            b.mode, main.mode
        ));
    }
    let ok = format!("ready: same show as the main ({}), {}", name(b), b.version);
    finish(fail, warn, ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(role: &str) -> Health {
        serde_json::from_value(serde_json::json!({
            "app": "show-master", "version": "1.8.0", "mode": "live", "saved": true,
            "show_hash": "abc", "show": "Hall", "cues": 12, "missing_files": 0, "errors": 0,
            "audio": { "silent": false, "device": "X", "underruns": 0, "cpu": 0.1 },
            "link": { "role": role, "connected": true, "taken_over": false, "backup_took_over": false },
        }))
        .unwrap()
    }

    #[test]
    fn alone() {
        let mut a = h("main");
        assert_eq!(
            judge(&a, 0),
            (Outcome::Ok, "\"Hall\", live mode, 12 cues".into())
        );
        a.missing_files = 2;
        a.errors = 2;
        assert_eq!(
            judge(&a, 0),
            (Outcome::Fail, "2 audio files missing".into())
        );
        let mut s = h("off");
        s.audio.silent = true;
        s.errors = 1;
        assert_eq!(
            judge(&s, 0),
            (
                Outcome::Fail,
                "no audio device is open (silent output)".into()
            )
        );
        let (o, m) = judge(&h("off"), 3);
        assert_eq!(o, Outcome::Degraded);
        assert!(m.starts_with("3 audio dropouts"), "{m}");
    }

    #[test]
    fn next_to_the_main() {
        let main = h("main");
        assert_eq!(compare(&main, &h("backup"), 0).0, Outcome::Ok);
        let mut b = h("backup");
        b.show_hash = "other".into();
        assert_eq!(
            compare(&main, &b, 0),
            (Outcome::Fail, "its show differs from the main's".into())
        );
        b.show = Some("Old".into());
        assert_eq!(
            compare(&main, &b, 0).1,
            "has \"Old\" loaded, the main has \"Hall\""
        );
        let mut v = h("backup");
        v.version = "1.7.0".into();
        assert_eq!(
            compare(&main, &v, 0),
            (
                Outcome::Degraded,
                "Show Master 1.7.0 here, 1.8.0 on the main".into()
            )
        );
        assert!(compare(&main, &h("off"), 0).1.contains("not set up"));
    }

    #[test]
    fn without_a_fingerprint_nothing_is_the_same_show() {
        let (mut main, mut b) = (h("main"), h("backup"));
        main.show_hash.clear();
        b.show_hash.clear();
        let (o, m) = compare(&main, &b, 0);
        assert_eq!(o, Outcome::Degraded);
        assert!(m.contains("cannot compare"), "{m}");
    }
}
