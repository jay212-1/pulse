//! PJLink, the projectors' common network protocol (Epson, Panasonic, NEC,
//! Sony ...): TCP 4352, short text lines, an optional password answered as
//! an MD5 digest. The check only sends questions ("%1POWR ?"). A
//! [`Command`] (power, picture, input) goes out once, for a click of the
//! user, and is not repeated when the projector refuses it.

use crate::probe::Outcome;

pub const PORT: u16 = 4352;

/// What is asked, in this order. Projectors in standby refuse some.
pub const QUESTIONS: [&str; 6] = ["POWR", "ERST", "LAMP", "INPT", "AVMT", "NAME"];

/// The inputs it has. They do not change: asked until it told them once.
pub const INPUTS: &str = "INST";

/// The greeting: no password, or the random number to mix it with.
#[derive(Clone, Debug, PartialEq)]
pub enum Greeting {
    Open,
    Password(String),
}

pub fn greeting(line: &str) -> Option<Greeting> {
    let mut w = line.trim().split(' ');
    if !w.next()?.eq_ignore_ascii_case("PJLINK") {
        return None;
    }
    match w.next()? {
        "0" => Some(Greeting::Open),
        "1" => Some(Greeting::Password(w.next()?.to_string())),
        _ => None,
    }
}

/// What goes before the first question.
pub fn login(g: &Greeting, password: &str) -> String {
    match g {
        Greeting::Open => String::new(),
        Greeting::Password(random) => md5_hex(format!("{random}{password}").as_bytes()),
    }
}

pub fn question(what: &str) -> String {
    format!("%1{what} ?\r")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Standby,
    On,
    Cooling,
    WarmingUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Warning,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub power: Option<Power>,
    /// What is not well: "lamp", "filter" ...
    pub faults: Vec<(&'static str, Level)>,
    /// Hours of each lamp (or of the laser).
    pub lamps: Vec<u32>,
    pub input: String,
    /// The inputs it can switch to, as PJLink numbers them ("31").
    pub inputs: Vec<String>,
    pub picture_muted: bool,
    pub name: String,
}

/// Why a projector answers nothing useful.
pub const WRONG_PASSWORD: &str = "the projector refuses the PJLink password";

impl Reading {
    /// From the raw data of a check: its answer lines.
    pub fn from_raw(raw: &str) -> Reading {
        let mut r = Reading::default();
        for l in raw.lines() {
            let _ = r.take(l);
        }
        r
    }

    /// One answer line ("%1POWR=1"); `Err` only for a refused password.
    pub fn take(&mut self, line: &str) -> Result<(), String> {
        let line = line.trim();
        if line.eq_ignore_ascii_case("PJLINK ERRA") {
            return Err(WRONG_PASSWORD.into());
        }
        let Some((head, v)) = line.split_once('=') else {
            return Ok(());
        };
        // ERR1 (unknown question), ERR3 (not now), ERR4 (projector failure).
        if v.starts_with("ERR") {
            if v == "ERR4" && !self.faults.iter().any(|(w, _)| *w == "projector") {
                self.faults.push(("projector", Level::Error));
            }
            return Ok(());
        }
        match head.get(2..).unwrap_or("").to_ascii_uppercase().as_str() {
            "POWR" => {
                self.power = match v {
                    "0" => Some(Power::Standby),
                    "1" => Some(Power::On),
                    "2" => Some(Power::Cooling),
                    "3" => Some(Power::WarmingUp),
                    _ => None,
                }
            }
            "ERST" => {
                let what = ["fan", "lamp", "temperature", "cover", "filter", "other"];
                for (w, c) in what.iter().zip(v.chars()) {
                    match c {
                        '1' => self.faults.push((w, Level::Warning)),
                        '2' => self.faults.push((w, Level::Error)),
                        _ => {}
                    }
                }
            }
            "LAMP" => {
                let n: Vec<u32> = v.split(' ').filter_map(|x| x.parse().ok()).collect();
                self.lamps = n.chunks(2).map(|c| c[0]).collect();
            }
            "INPT" => self.input = input(v),
            "INST" => {
                self.inputs = v
                    .split_whitespace()
                    .filter(|i| is_input(i))
                    .map(String::from)
                    .collect();
            }
            "AVMT" => self.picture_muted = matches!(v, "11" | "31"),
            "NAME" => self.name = v.to_string(),
            _ => {}
        }
        Ok(())
    }
}

/// Two letters or digits: nothing else goes into a command.
fn is_input(v: &str) -> bool {
    v.len() == 2 && v.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// "31" -> "Digital 1".
pub fn input(v: &str) -> String {
    let (kind, n) = v.split_at(v.char_indices().nth(1).map_or(v.len(), |(i, _)| i));
    let kind = match kind {
        "1" => "RGB",
        "2" => "Video",
        "3" => "Digital",
        "4" => "Storage",
        "5" => "Network",
        _ => return v.to_string(),
    };
    format!("{kind} {n}")
}

/// What the user can have a projector do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Power(bool),
    /// No picture and no sound (the shutter, where there is one).
    Mute(bool),
    /// One of [`Reading::inputs`].
    Input(String),
}

impl Command {
    /// The line to send; `None` for an input that is none.
    pub fn line(&self) -> Option<String> {
        Some(match self {
            Command::Power(on) => format!("%1POWR {}\r", u8::from(*on)),
            Command::Mute(on) => format!("%1AVMT {}\r", if *on { "31" } else { "30" }),
            Command::Input(i) if is_input(i) => format!("%1INPT {i}\r"),
            Command::Input(_) => return None,
        })
    }
}

/// What to do about a command, knowing what the projector does right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    Send,
    /// Nothing to send: it is so, or on its way there.
    Fine(&'static str),
    /// It would refuse.
    No(&'static str),
}

/// Projectors refuse nearly everything while they warm up or cool down:
/// said plainly instead of trying.
pub fn before(c: &Command, power: Option<Power>) -> Before {
    use Before::{Fine, No, Send};
    match (c, power) {
        (_, None) => Send,
        (Command::Power(true), Some(Power::On)) => Fine("it is on already"),
        (Command::Power(true), Some(Power::WarmingUp)) => Fine("it is warming up already"),
        (Command::Power(false), Some(Power::Standby)) => Fine("it is off already"),
        (Command::Power(false), Some(Power::Cooling)) => Fine("it is cooling down already"),
        (_, Some(Power::WarmingUp)) => {
            No("it is warming up and takes no commands now. Try again when it is on")
        }
        (_, Some(Power::Cooling)) => {
            No("it is cooling down and takes no commands now. Try again when it is off")
        }
        (Command::Power(true), Some(Power::Standby)) => Send,
        (_, Some(Power::Standby)) => No("it is off: switch it on first"),
        (_, Some(Power::On)) => Send,
    }
}

/// The answer to a command: done, or why not.
pub fn answer(line: &str) -> Result<(), String> {
    let line = line.trim();
    if line.eq_ignore_ascii_case("PJLINK ERRA") {
        return Err(WRONG_PASSWORD.into());
    }
    match line.split_once('=').map(|(_, v)| v.to_ascii_uppercase()) {
        Some(v) if v == "OK" => Ok(()),
        Some(v) => Err(match v.as_str() {
            "ERR1" => "the projector does not know this command".into(),
            "ERR2" => "the projector cannot do this (no such input or function)".into(),
            "ERR3" => "the projector refuses it right now (busy, warming up or cooling down). Pulse does not try again by itself".into(),
            "ERR4" => "the projector reports a failure".into(),
            _ => format!("the projector answers {v}"),
        }),
        None => Err("no PJLink answer".into()),
    }
}

pub fn judge(r: &Reading, must_be_on: bool) -> (Outcome, String) {
    let (mut fail, mut warn) = (Vec::new(), Vec::new());
    let state = match r.power {
        Some(Power::On) => "on",
        Some(Power::Standby) => "in standby",
        Some(Power::Cooling) => "cooling down",
        Some(Power::WarmingUp) => "warming up",
        None => "answers PJLink, but not whether it is on",
    };
    match r.power {
        None => warn.push(state.to_string()),
        Some(Power::WarmingUp) if must_be_on => warn.push(state.to_string()),
        Some(Power::Standby | Power::Cooling) if must_be_on => fail.push(state.to_string()),
        _ => {}
    }
    for (w, l) in &r.faults {
        match l {
            Level::Error => fail.push(format!("{w} error")),
            Level::Warning => warn.push(format!("{w} warning")),
        }
    }
    let mut text = [fail.clone(), warn.clone()].concat();
    let outcome = if !fail.is_empty() {
        Outcome::Fail
    } else if !warn.is_empty() {
        Outcome::Degraded
    } else {
        Outcome::Ok
    };
    if !text.iter().any(|t| t == state) {
        text.push(state.to_string());
    }
    if r.power == Some(Power::On) {
        if !r.input.is_empty() {
            text.push(format!("input {}", r.input));
        }
        if r.picture_muted {
            text.push("picture muted".into());
        }
    }
    if let Some(h) = r.lamps.iter().max() {
        text.push(format!("lamp {h} h"));
    }
    (outcome, text.join(", "))
}

/// MD5 (RFC 1321), for PJLink's login only: no safe way to store or send
/// anything, but what the protocol asks for.
pub fn md5_hex(data: &[u8]) -> String {
    const S: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let mut h: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend((data.len() as u64 * 8).to_le_bytes());
    for block in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (w, b) in m.iter_mut().zip(block.chunks_exact(4)) {
            *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let k = (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32;
            let x = a.wrapping_add(f).wrapping_add(k).wrapping_add(m[g]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(x.rotate_left(S[i / 16][i % 4]));
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter()
        .flat_map(|x| x.to_le_bytes())
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_of_the_rfc() {
        for (t, d) in [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("abc", "900150983cd24fb0d6963f7d28e17f72"),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ] {
            assert_eq!(md5_hex(t.as_bytes()), d);
        }
        // The example of the PJLink specification.
        let g = greeting("PJLINK 1 498e4a67\r").unwrap();
        assert_eq!(
            login(&g, "JBMIAProjectorLink"),
            "5d8409bc1c3fa39749434aa3a5c38682"
        );
    }

    fn read(lines: &[&str]) -> Reading {
        let mut r = Reading::default();
        lines.iter().for_each(|l| r.take(l).unwrap());
        r
    }

    #[test]
    fn answers_are_judged() {
        let on = read(&[
            "%1POWR=1\r",
            "%1ERST=000000",
            "%1LAMP=1234 1",
            "%1INPT=32",
            "%1AVMT=30",
            "%1NAME=EPSON left",
        ]);
        assert_eq!(on.name, "EPSON left");
        assert_eq!(
            judge(&on, true),
            (Outcome::Ok, "on, input Digital 2, lamp 1234 h".into())
        );
        // In standby most questions are refused.
        let off = read(&["%1POWR=0", "%1ERST=ERR3", "%1LAMP=ERR3", "%1INPT=ERR3"]);
        assert_eq!(judge(&off, false), (Outcome::Ok, "in standby".into()));
        assert_eq!(judge(&off, true), (Outcome::Fail, "in standby".into()));
        assert_eq!(judge(&read(&["%1POWR=3"]), true).0, Outcome::Degraded);
        let hot = read(&["%1POWR=1", "%1ERST=002010", "%1AVMT=31"]);
        assert_eq!(
            judge(&hot, false),
            (
                Outcome::Fail,
                "temperature error, filter warning, on, picture muted".into()
            )
        );
        assert!(Reading::default().take("PJLINK ERRA\r").is_err());
        // Nonsense does no harm.
        let odd = read(&[
            "",
            "=",
            "%1=x",
            "%1INPT=ü",
            "%1ERST=",
            "%1LAMP=",
            "%1POWR=9",
        ]);
        assert_eq!(judge(&odd, true).0, Outcome::Degraded);
        assert_eq!(greeting("SSH-2.0"), None);
        assert_eq!(greeting("PJLINK 1"), None);
    }

    #[test]
    fn commands_and_their_answers() {
        let line = |c: Command| c.line();
        assert_eq!(line(Command::Power(true)).unwrap(), "%1POWR 1\r");
        assert_eq!(line(Command::Power(false)).unwrap(), "%1POWR 0\r");
        assert_eq!(line(Command::Mute(true)).unwrap(), "%1AVMT 31\r");
        assert_eq!(line(Command::Mute(false)).unwrap(), "%1AVMT 30\r");
        assert_eq!(line(Command::Input("32".into())).unwrap(), "%1INPT 32\r");
        // Nothing can be smuggled in.
        for odd in ["", "3", "321", "3\r", "ü"] {
            assert_eq!(line(Command::Input(odd.into())), None, "{odd:?}");
        }
        assert_eq!(answer("%1POWR=OK\r"), Ok(()));
        for (l, why) in [
            ("%1INPT=ERR2", "no such input"),
            ("%1POWR=ERR3", "does not try again"),
            ("%1POWR=ERR4", "failure"),
            ("%1AVMT=ERR1", "does not know"),
            ("PJLINK ERRA", "password"),
            ("%1POWR=?", "answers ?"),
            ("", "no PJLink"),
        ] {
            let e = answer(l).unwrap_err();
            assert!(e.contains(why), "{l}: {e}");
        }
    }

    #[test]
    fn a_projector_warming_up_or_cooling_down_is_left_alone() {
        use Command::{Input, Mute, Power as P};
        let on = Some(Power::On);
        let (warm, cool, off) = (
            Some(Power::WarmingUp),
            Some(Power::Cooling),
            Some(Power::Standby),
        );
        let no = |c: &Command, p| matches!(before(c, p), Before::No(_));
        let fine = |c: &Command, p| matches!(before(c, p), Before::Fine(_));
        for c in [P(false), Mute(true), Input("31".into())] {
            assert!(no(&c, warm), "{c:?}");
            assert_eq!(before(&c, on), Before::Send);
            assert_eq!(before(&c, None), Before::Send);
        }
        assert!(no(&P(true), cool) && no(&Mute(false), cool) && no(&Mute(true), off));
        assert!(fine(&P(true), on) && fine(&P(true), warm));
        assert!(fine(&P(false), off) && fine(&P(false), cool));
        assert_eq!(before(&P(true), off), Before::Send);
    }

    #[test]
    fn the_inputs_are_listed() {
        let r = Reading::from_raw("%1POWR=1\n%1INPT=31\n%1INST=11 31 32 5A x 999");
        assert_eq!(r.inputs, ["11", "31", "32", "5A"]);
        assert_eq!(r.power, Some(Power::On));
        assert_eq!(input("32"), "Digital 2");
        assert!(Reading::from_raw("%1INST=ERR3").inputs.is_empty());
    }

    #[test]
    fn a_projector_that_reports_a_failure_is_red_even_without_its_power_state() {
        let r = read(&["%1POWR=ERR4", "%1ERST=020000"]);
        let (o, m) = judge(&r, false);
        assert_eq!(o, Outcome::Fail);
        assert!(m.contains("projector error"), "{m}");
        assert!(m.contains("lamp error"), "{m}");
        assert!(m.contains("not whether it is on"), "{m}");
    }
}
