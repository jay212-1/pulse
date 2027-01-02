//! What Pulse does to a device, always on somebody's click and never by
//! itself: waking a computer, switching a projector. One action per device at a time, followed
//! until the device answers or the time is up.

use crate::model::{CheckKind, Device};
use crate::pjlink::{self, Command, Power, Reading};
use crate::probe::Metric;
use crate::status::{DeviceState, Ms, GONE_MS, OFF_MS, ON_MS};
use crate::wol::Mac;

/// How long a woken computer may take until it answers.
pub const WAKE_MS: Ms = 180_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Wake-on-LAN.
    Wake,
    /// To a projector over PJLink.
    Projector(Command),
}

impl Act {
    pub fn label(&self) -> String {
        match self {
            Act::Wake => "Wake".into(),
            Act::Projector(Command::Power(true)) => "Power on".into(),
            Act::Projector(Command::Power(false)) => "Power off".into(),
            Act::Projector(Command::Mute(true)) => "Picture off".into(),
            Act::Projector(Command::Mute(false)) => "Picture on".into(),
            Act::Projector(Command::Input(i)) => format!("Input {}", pjlink::input(i)),
        }
    }
    /// While Pulse waits for it to show.
    fn busy(&self) -> &'static str {
        match self {
            Act::Wake => "waking…",
            Act::Projector(Command::Power(true)) => "switching on…",
            Act::Projector(Command::Power(false)) => "switching off…",
            Act::Projector(_) => "sent…",
        }
    }
    /// How long it may take to show; `None`: done once it is sent.
    pub fn takes(&self) -> Option<Ms> {
        match self {
            Act::Wake => Some(WAKE_MS),
            Act::Projector(Command::Power(true)) => Some(ON_MS),
            Act::Projector(Command::Power(false)) => Some(OFF_MS),
            Act::Projector(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// On its way to the device.
    Sending,
    /// Sent; the device has until then to show it.
    Waiting {
        until: Ms,
    },
    Done,
    Failed,
}

/// The last action on a device.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub act: Act,
    pub at: Ms,
    pub stage: Stage,
    /// How it ended, or what was sent.
    pub text: String,
}

impl Action {
    pub fn new(act: Act, at: Ms) -> Self {
        Action {
            act,
            at,
            stage: Stage::Sending,
            text: String::new(),
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.stage, Stage::Sending | Stage::Waiting { .. })
    }

    /// "waking… (12 s)", or how it ended.
    pub fn line(&self, now: Ms) -> String {
        match self.stage {
            Stage::Sending => format!("{}: sending…", self.act.label()),
            Stage::Waiting { .. } => format!(
                "{} ({} s)",
                self.act.busy(),
                now.saturating_sub(self.at) / 1000
            ),
            Stage::Done | Stage::Failed => self.event(),
        }
    }

    /// For the event log: "Wake: answers after 34 s".
    pub fn event(&self) -> String {
        format!("{}: {}", self.act.label(), self.text)
    }

    /// See [`crate::Engine::clock_set_back`].
    pub fn clock_set_back(&mut self, by: Ms) {
        self.at = self.at.saturating_sub(by);
        if let Stage::Waiting { until } = &mut self.stage {
            *until = until.saturating_sub(by);
        }
    }

    /// Look whether the device shows it, or the time is up. True: it ended.
    pub fn follow(&mut self, d: &Device, st: &DeviceState, now: Ms) -> bool {
        let Stage::Waiting { until } = self.stage else {
            return false;
        };
        let secs = now.saturating_sub(self.at) / 1000;
        let end = match &self.act {
            Act::Projector(Command::Power(on)) => self.power(*on, d, st, now, until),
            Act::Projector(_) => Some((Stage::Done, self.text.clone())),
            Act::Wake if !d.enabled || !d.checks.iter().any(|c| c.enabled) => Some((
                Stage::Done,
                "sent, but Pulse does not check this device and cannot tell whether it is on"
                    .to_string(),
            )),
            Act::Wake if answers(d, st, self.at) => {
                Some((Stage::Done, format!("the device answers after {secs} s")))
            }
            Act::Wake if now >= until => Some((
                Stage::Failed,
                format!(
                    "no answer after {} min. Wake-on-LAN must be on in the computer's BIOS and system, the MAC address must be right, and the computer needs power and a network cable",
                    secs.div_ceil(60)
                ),
            )),
            Act::Wake => None,
        };
        let Some((stage, text)) = end else {
            return false;
        };
        (self.stage, self.text) = (stage, text);
        true
    }

    /// Is the projector on (or off) by now?
    fn power(
        &self,
        on: bool,
        d: &Device,
        st: &DeviceState,
        now: Ms,
        until: Ms,
    ) -> Option<(Stage, String)> {
        let Some(check) = d.projector() else {
            return Some((
                Stage::Done,
                "sent, but its PJLink check is gone: Pulse cannot tell what it does".into(),
            ));
        };
        let secs = now.saturating_sub(self.at) / 1000;
        let last = st
            .checks
            .get(&check.id)
            .filter(|s| s.last_at.is_some_and(|t| t > self.at))
            .and_then(|s| s.last.as_ref());
        let power = last.and_then(|r| Reading::from_raw(&r.raw).power);
        let silent = last.is_some() && power.is_none();
        match (on, power) {
            (true, Some(Power::On)) => {
                return Some((Stage::Done, format!("the projector is on after {secs} s")))
            }
            (false, Some(Power::Standby)) => {
                return Some((Stage::Done, format!("the projector is off after {secs} s")))
            }
            (false, None) if silent && now >= self.at + GONE_MS => {
                return Some((
                    Stage::Done,
                    "the projector no longer answers: its standby seems to switch the network off"
                        .into(),
                ))
            }
            _ => {}
        }
        (now >= until).then(|| {
            let what = match power {
                Some(Power::On) => "is still on",
                Some(Power::Standby) => "is still off",
                Some(Power::WarmingUp) => "is still warming up",
                Some(Power::Cooling) => "is still cooling down",
                None => "does not say what it does",
            };
            (
                Stage::Failed,
                format!("the projector {what} after {} min", secs.div_ceil(60)),
            )
        })
    }
}

/// The device answered its last check, and after `since`: the ping if it has
/// one, else any (a program that does not run is no sleeping computer).
pub fn answers(d: &Device, st: &DeviceState, since: Ms) -> bool {
    let on = || d.checks.iter().filter(|c| d.enabled && c.enabled);
    let ping = on().any(|c| c.kind == CheckKind::Ping);
    on().filter(|c| !ping || c.kind == CheckKind::Ping)
        .filter_map(|c| st.checks.get(&c.id))
        .filter(|s| s.last_at.is_some_and(|t| t > since))
        .filter_map(|s| s.last.as_ref())
        .any(|r| r.answered() || r.metric(Metric::AnswerMs).is_some())
}

/// It has a MAC address to wake it by.
pub fn can_wake(d: &Device) -> bool {
    Mac::parse(&d.mac).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DeviceKind, Id, Profile};
    use crate::probe::{Depth, Outcome, ProbeResult};
    use crate::status::Engine;

    struct T {
        p: Profile,
        e: Engine,
        id: Id,
    }

    fn computer() -> T {
        let mut p = Profile::default();
        let id = p.add_device(DeviceKind::Computer, "Playback", "10.0.0.7");
        p.add_check(id, CheckKind::Tcp { port: 80 });
        let e = Engine::new(&p, 0);
        T { p, e, id }
    }

    impl T {
        fn feed(&mut self, check: usize, o: Outcome, at: Ms) {
            let c = self.p.devices[0].checks[check].id;
            let r = ProbeResult::new(o, Depth::Reachable, "x");
            self.e.apply(&self.p, self.id, c, &r, at);
        }
        fn follow(&self, a: &mut Action, now: Ms) -> bool {
            a.follow(&self.p.devices[0], self.e.device(self.id).unwrap(), now)
        }
    }

    fn sent(at: Ms) -> Action {
        Action {
            stage: Stage::Waiting {
                until: at + WAKE_MS,
            },
            ..Action::new(Act::Wake, at)
        }
    }

    #[test]
    fn waking_ends_with_the_first_answer_after_the_packet() {
        let mut t = computer();
        // An answer from before says nothing.
        t.feed(0, Outcome::Ok, 500);
        let mut a = sent(1000);
        assert!(!t.follow(&mut a, 13_000));
        assert_eq!(a.line(13_000), "waking… (12 s)");
        t.feed(0, Outcome::Fail, 14_000);
        assert!(!t.follow(&mut a, 15_000));
        t.feed(0, Outcome::Ok, 35_000);
        assert!(t.follow(&mut a, 35_000));
        assert_eq!(a.stage, Stage::Done);
        assert_eq!(a.line(99_000), "Wake: the device answers after 34 s");
        // It ends once.
        assert!(!t.follow(&mut a, 36_000));
    }

    #[test]
    fn no_answer_in_time_says_what_to_look_at() {
        let t = computer();
        let mut a = sent(1000);
        assert!(!t.follow(&mut a, WAKE_MS));
        assert!(t.follow(&mut a, 1000 + WAKE_MS));
        assert_eq!(a.stage, Stage::Failed);
        assert!(a.text.starts_with("no answer after 3 min"), "{}", a.text);
        assert!(a.text.contains("BIOS"));
    }

    #[test]
    fn switching_a_projector_is_followed_until_it_is_there() {
        let mut p = Profile::default();
        let id = p.add_preset(crate::Preset::Projector, "Projector", "10.0.0.30");
        let mut e = Engine::new(&p, 0);
        let check = p.devices[0].projector().unwrap().id;
        let mut says = |raw: &str, at: Ms| {
            let mut r = ProbeResult::new(Outcome::Ok, Depth::Data, "x");
            r.raw = raw.into();
            e.apply(&p, id, check, &r, at);
            e.device(id).unwrap().clone()
        };
        let d = p.devices[0].clone();
        let power = |on, at| Action {
            stage: Stage::Waiting { until: at + OFF_MS },
            ..Action::new(Act::Projector(Command::Power(on)), at)
        };
        let old = says("%1POWR=1", 500);
        let mut a = power(true, 1000);
        assert!(!a.follow(&d, &old, 2000), "an answer from before");
        let st = says("%1POWR=3", 5000);
        assert!(!a.follow(&d, &st, 5000));
        assert_eq!(a.line(5000), "switching on… (4 s)");
        let st = says("%1POWR=1", 21_000);
        assert!(a.follow(&d, &st, 21_000));
        assert_eq!(a.event(), "Power on: the projector is on after 20 s");

        let mut a = power(false, 30_000);
        let st = says("%1POWR=2", 40_000);
        assert!(!a.follow(&d, &st, 40_000));
        assert!(a.clone().follow(&d, &st, 30_000 + OFF_MS));
        let st = says("", 50_000);
        assert!(!a.follow(&d, &st, 50_000));
        assert!(a.follow(&d, &st, 61_000));
        assert!(a.text.contains("no longer answers"), "{}", a.text);

        let mut a = power(false, 70_000);
        let st = says("%1POWR=1", 90_000);
        assert!(a.follow(&d, &st, 70_000 + OFF_MS));
        assert_eq!(
            (a.stage, a.text.as_str()),
            (Stage::Failed, "the projector is still on after 5 min")
        );
    }

    #[test]
    fn a_device_nobody_checks_is_not_waited_for() {
        let mut t = computer();
        t.p.devices[0].enabled = false;
        let mut a = sent(0);
        assert!(t.follow(&mut a, 10));
        assert!(a.text.contains("cannot tell"));
    }

    #[test]
    fn the_ping_decides_whether_a_computer_is_awake() {
        let mut t = computer();
        t.feed(1, Outcome::Ok, 10);
        t.feed(0, Outcome::Fail, 10);
        let st = |t: &T| t.e.device(t.id).unwrap().clone();
        assert!(!answers(&t.p.devices[0], &st(&t), 0));
        t.p.devices[0].checks[0].enabled = false;
        assert!(answers(&t.p.devices[0], &st(&t), 0));
    }
}
