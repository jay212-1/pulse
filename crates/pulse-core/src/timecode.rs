//! Is the timecode healthy? Follows the frames a listener hears (MTC over
//! RTP-MIDI, LTC on an audio input), measures the frame rate and the speed,
//! and tells dropouts (silence, then going on where it should be) from jumps
//! (another position from one frame to the next) and from a plain stop.
//!
//! Pure logic: every frame comes with the time it began, in unix ms.

use crate::probe::Outcome;
use crate::status::Ms;
use serde::{Deserialize, Serialize};
use sm_timecode::{FrameRate, Timecode};
use std::collections::VecDeque;

/// Port of an RTP-MIDI session (the control port).
pub const RTP_PORT: u16 = 5004;

/// Where the timecode comes from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(tag = "in")]
pub enum Source {
    /// MIDI timecode from the RTP-MIDI session at the device's address.
    Mtc {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
    },
    /// LTC on an audio input of this computer (empty: the default input).
    Ltc {
        #[serde(default)]
        input: String,
        /// From 0.
        #[serde(default)]
        channel: u16,
    },
}

impl Source {
    pub fn label(&self) -> &'static str {
        match self {
            Source::Mtc { .. } => "MTC",
            Source::Ltc { .. } => "LTC",
        }
    }
}

/// One frame heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub tc: Timecode,
    /// MTC says its rate; LTC only whether it counts drop-frame.
    pub rate: Option<FrameRate>,
    pub drop_frame: bool,
    /// When the frame began, unix ms.
    pub at: f64,
    /// MTC Full Frame: the sender stopped or located there.
    pub full: bool,
}

/// Silence longer than this is a gap (MTC reports every second frame).
const GAP_MS: f64 = 250.0;
/// No frame for so long: not running.
const STOPPED_MS: f64 = 500.0;
/// How far off a frame may be before it counts as a jump (network jitter).
const TOLERANCE_FRAMES: f64 = 4.0;
/// Speed is measured over this span, and judged from this span on.
const SPEED_SPAN_MS: f64 = 10_000.0;
const SPEED_MIN_MS: f64 = 4_000.0;
/// Yellow when the speed is off by more (1 %).
const SPEED_LIMIT: f64 = 0.01;
/// A dropout keeps the check yellow for so long.
pub const RECENT_MS: Ms = 60_000;
const KEPT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dropout {
    pub at: Ms,
    pub ms: f64,
    /// Where it went on.
    pub tc: Timecode,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub at: Ms,
    pub from: Timecode,
    pub to: Timecode,
}

#[derive(Clone, Copy, Debug)]
struct Last {
    tc: Timecode,
    frame: u64,
    at: f64,
    running: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Watch {
    rate: Option<FrameRate>,
    last: Option<Last>,
    /// (time, frame) since the last gap or jump; before 0: before midnight.
    steady: VecDeque<(f64, i64)>,
    pub dropouts: VecDeque<Dropout>,
    pub jumps: VecDeque<Jump>,
}

fn per_second(rate: FrameRate) -> f64 {
    let (n, d) = rate.rational();
    n as f64 / d as f64
}

fn frames_of_a_day(rate: FrameRate) -> u64 {
    let last = Timecode {
        hours: 23,
        minutes: 59,
        seconds: 59,
        frames: (rate.nominal() - 1) as u8,
    };
    last.to_frame_number(rate) + 1
}

impl Watch {
    pub fn heard(&mut self, h: Heard) {
        match h.rate {
            Some(r) => self.set_rate(r),
            None => self.guess_rate(&h),
        }
        let rate = self.rate.unwrap_or_default();
        let frame = h.tc.to_frame_number(rate);
        if let (Some(l), Some(_), false) = (self.last, self.rate, h.full) {
            if l.running {
                self.compare(&l, &h, frame, rate);
            }
        }
        if h.full {
            self.steady.clear();
        } else {
            self.steady.push_back((h.at, frame as i64));
            while self
                .steady
                .front()
                .is_some_and(|(t, _)| h.at - t > SPEED_SPAN_MS)
            {
                self.steady.pop_front();
            }
        }
        self.last = Some(Last {
            tc: h.tc,
            frame,
            at: h.at,
            running: !h.full,
        });
    }

    fn set_rate(&mut self, r: FrameRate) {
        if self.rate != Some(r) {
            self.rate = Some(r);
            self.steady.clear();
            // The old frame number counts in another rate.
            self.last = None;
        }
    }

    /// LTC: the frame before a new second tells how many there are.
    fn guess_rate(&mut self, h: &Heard) {
        let Some(l) = self.last else { return };
        if h.full || h.tc.frames > 2 || h.at - l.at > 100.0 || h.tc.seconds == l.tc.seconds {
            return;
        }
        match l.tc.frames {
            23 => self.set_rate(FrameRate::F24),
            24 => self.set_rate(FrameRate::F25),
            29 if h.drop_frame => self.set_rate(FrameRate::F2997Df),
            29 => self.set_rate(FrameRate::F30),
            _ => {}
        }
    }

    fn compare(&mut self, l: &Last, h: &Heard, frame: u64, rate: FrameRate) {
        let gap = h.at - l.at;
        let expected = l.frame as f64 + gap / 1000.0 * per_second(rate);
        let day = frames_of_a_day(rate) as f64;
        // 23:59:59 goes on with 00:00:00.
        let off = (frame as f64 - expected).rem_euclid(day);
        let off = off.min(day - off);
        let right = off <= TOLERANCE_FRAMES + gap / 1000.0 * per_second(rate) * 0.02;
        if right && gap <= GAP_MS {
            if frame < l.frame && (l.frame - frame) as f64 > day / 2.0 {
                self.steady.iter_mut().for_each(|(_, f)| *f -= day as i64);
            }
            return;
        }
        self.steady.clear();
        if right {
            self.dropouts.push_back(Dropout {
                at: h.at as Ms,
                ms: gap,
                tc: h.tc,
            });
        } else if gap <= GAP_MS {
            self.jumps.push_back(Jump {
                at: h.at as Ms,
                from: l.tc,
                to: h.tc,
            });
        }
        // Silence and then another position: it was stopped and started.
        while self.dropouts.len() > KEPT {
            self.dropouts.pop_front();
        }
        while self.jumps.len() > KEPT {
            self.jumps.pop_front();
        }
    }

    pub fn running(&self, now: Ms) -> bool {
        self.last
            .is_some_and(|l| l.running && now as f64 - l.at <= STOPPED_MS)
    }

    /// Frames per second as measured, once there is enough to measure.
    pub fn measured_fps(&self) -> Option<f64> {
        let ((t0, f0), (t1, f1)) = (self.steady.front()?, self.steady.back()?);
        let span = t1 - t0;
        (span >= SPEED_MIN_MS && f1 > f0).then(|| (f1 - f0) as f64 * 1000.0 / span)
    }

    /// The position last heard.
    pub fn position(&self) -> Option<String> {
        self.last
            .map(|l| l.tc.format(self.rate.unwrap_or_default()))
    }

    /// Dropouts and jumps after `since`, said plainly (for the event log).
    pub fn news(&self, since: Ms) -> (Vec<String>, Ms) {
        let rate = self.rate.unwrap_or_default();
        let mut out: Vec<(Ms, String)> = Vec::new();
        for d in self.dropouts.iter().filter(|d| d.at > since) {
            out.push((
                d.at,
                format!(
                    "timecode dropout of {:.0} ms before {}",
                    d.ms,
                    d.tc.format(rate)
                ),
            ));
        }
        for j in self.jumps.iter().filter(|j| j.at > since) {
            out.push((
                j.at,
                format!(
                    "timecode jumped from {} to {}",
                    j.from.format(rate),
                    j.to.format(rate)
                ),
            ));
        }
        out.sort_by_key(|(t, _)| *t);
        let newest = out.last().map(|(t, _)| *t).unwrap_or(since);
        (out.into_iter().map(|(_, s)| s).collect(), newest)
    }

    /// How it is doing. `want`: the rate it should have; `must_run`: a stop
    /// is a failure.
    pub fn judge(&self, want: Option<FrameRate>, must_run: bool, now: Ms) -> (Outcome, String) {
        let Some(at) = self.position() else {
            return match must_run {
                true => (Outcome::Fail, "no timecode".into()),
                false => (Outcome::Ok, "connected, no timecode yet".into()),
            };
        };
        if !self.running(now) {
            return match must_run {
                true => (Outcome::Fail, format!("timecode stopped at {at}")),
                false => (Outcome::Ok, format!("stopped at {at}")),
            };
        }
        let rate = self.rate.map(|r| r.label()).unwrap_or("?");
        let mut bad = Vec::new();
        if let (Some(w), Some(r)) = (want, self.rate) {
            if !same_rate(w, r) {
                bad.push(format!("runs at {rate} fps instead of {}", w.label()));
            }
        }
        if let (Some(fps), Some(r)) = (self.measured_fps(), self.rate) {
            let speed = fps / per_second(r);
            if (speed - 1.0).abs() > SPEED_LIMIT {
                bad.push(format!("runs at {:.1} % speed", speed * 100.0));
            }
        }
        let recent: Vec<&Dropout> = self
            .dropouts
            .iter()
            .filter(|d| d.at + RECENT_MS >= now)
            .collect();
        if !recent.is_empty() {
            let longest = recent.iter().map(|d| d.ms).fold(0.0, f64::max);
            bad.push(format!(
                "{} dropout{} in the last minute (longest {longest:.0} ms)",
                recent.len(),
                if recent.len() == 1 { "" } else { "s" },
            ));
        }
        if !bad.is_empty() {
            return (Outcome::Degraded, bad.join(", "));
        }
        let jumps = self
            .jumps
            .iter()
            .filter(|j| j.at + RECENT_MS >= now)
            .count();
        let jumped = match jumps {
            0 => String::new(),
            1 => ", jumped once in the last minute".into(),
            n => format!(", jumped {n} times in the last minute"),
        };
        (Outcome::Ok, format!("runs, {rate} fps{jumped}"))
    }
}

/// MTC and LTC cannot tell 30 from 29.97 non-drop, or 24 from 23.976.
fn same_rate(a: FrameRate, b: FrameRate) -> bool {
    a.nominal() == b.nominal() && a.drop_frame() == b.drop_frame()
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: FrameRate = FrameRate::F25;

    fn ltc(w: &mut Watch, frame: u64, at: f64) {
        w.heard(Heard {
            tc: Timecode::from_frame_number(frame, R),
            rate: None,
            drop_frame: false,
            at,
            full: false,
        });
    }

    /// `n` frames from `frame`, starting at `at`; where and when it goes on.
    fn run(w: &mut Watch, frame: u64, at: f64, n: u64) -> (u64, f64) {
        for i in 0..n {
            ltc(w, frame + i, at + i as f64 * 40.0);
        }
        (frame + n, at + n as f64 * 40.0)
    }

    #[test]
    fn finds_the_rate_and_is_content() {
        let mut w = Watch::default();
        let (_, at) = run(&mut w, 1000, 5000.0, 200);
        assert_eq!(w.rate, Some(R));
        assert!(w.measured_fps().is_some_and(|f| (f - 25.0).abs() < 0.01));
        assert_eq!(
            w.judge(Some(R), true, at as Ms),
            (Outcome::Ok, "runs, 25 fps".into())
        );
        let (o, m) = w.judge(Some(FrameRate::F30), false, at as Ms);
        assert_eq!(o, Outcome::Degraded);
        assert!(m.contains("25 fps instead of 30"), "{m}");
    }

    #[test]
    fn dropout_jump_and_stop_are_told_apart() {
        let mut w = Watch::default();
        let (f, at) = run(&mut w, 1000, 0.0, 100);
        // 400 ms of silence, going on where it should be: a dropout.
        let (f, at) = run(&mut w, f + 10, at + 400.0, 50);
        assert_eq!((w.dropouts.len(), w.jumps.len()), (1, 0));
        assert_eq!(w.judge(None, false, at as Ms).0, Outcome::Degraded);
        // Back by ten seconds without a pause: a jump (a loop in the show).
        let (f, at) = run(&mut w, f - 250, at, 50);
        assert_eq!((w.dropouts.len(), w.jumps.len()), (1, 1));
        let (news, newest) = w.news(0);
        assert_eq!(news.len(), 2);
        assert!(news[0].contains("dropout of 440 ms"), "{news:?}");
        assert!(news[1].contains("jumped from"), "{news:?}");
        assert!(w.news(newest).0.is_empty());
        // Stopped for two minutes, then on from the same place: neither.
        let later = at + 120_000.0;
        assert_eq!(w.judge(None, false, later as Ms).0, Outcome::Ok);
        assert_eq!(w.judge(None, true, later as Ms).0, Outcome::Fail);
        let (_, at) = run(&mut w, f, later, 50);
        assert_eq!((w.dropouts.len(), w.jumps.len()), (1, 1));
        assert_eq!(w.judge(None, true, at as Ms).0, Outcome::Ok);
    }

    #[test]
    fn network_jitter_is_no_trouble_but_a_wrong_speed_is() {
        let mut w = Watch::default();
        for i in 0..300u64 {
            ltc(&mut w, i, i as f64 * 40.0 + (i * 7 % 11) as f64 * 8.0);
        }
        assert!(w.dropouts.is_empty() && w.jumps.is_empty());
        assert_eq!(w.judge(None, true, 12_000).0, Outcome::Ok);
        let mut w = Watch::default();
        for i in 0..300u64 {
            ltc(&mut w, i, i as f64 * 41.0);
        }
        let (o, m) = w.judge(None, true, 12_280);
        assert_eq!(o, Outcome::Degraded);
        assert!(m.contains("97.6 % speed"), "{m}");
    }

    #[test]
    fn a_full_frame_is_a_stop() {
        let mut w = Watch::default();
        let mtc = |f: u64, at: f64, full: bool| Heard {
            tc: Timecode::from_frame_number(f, R),
            rate: Some(R),
            drop_frame: false,
            at,
            full,
        };
        for i in 0..20 {
            w.heard(mtc(i * 2, i as f64 * 80.0, false));
        }
        w.heard(mtc(5000, 1600.0, true));
        assert!(!w.running(1600));
        w.heard(mtc(5000, 1700.0, false));
        assert!(w.running(1700));
        assert!(w.jumps.is_empty());
    }

    #[test]
    fn midnight_is_no_jump() {
        let mut w = Watch::default();
        let day = 24 * 3600 * 25;
        for i in 0..400u64 {
            ltc(&mut w, (day - 200 + i) % day, i as f64 * 40.0);
        }
        assert_eq!((w.dropouts.len(), w.jumps.len()), (0, 0));
        assert_eq!(w.judge(Some(R), true, 15_960).0, Outcome::Ok);
        assert!(w.measured_fps().is_some_and(|f| (f - 25.0).abs() < 0.01));
    }
}
