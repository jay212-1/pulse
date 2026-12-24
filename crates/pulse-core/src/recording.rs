//! The recording of a show: every status change, every event and all
//! measurements (as 10 s summaries), written line by line while Pulse runs,
//! so a crash loses nothing but the last seconds. One JSON object per line;
//! lines a version does not know are skipped. This is the format, what
//! collects it, and what reads it back for the timeline.

use crate::events::Event;
use crate::model::{Id, Profile};
use crate::probe::{Metric, ProbeResult};
use crate::status::{Engine, Ms, Overview, Status};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const EXTENSION: &str = "pulserec";
/// Measurements are summed up over this span.
pub const BUCKET_MS: Ms = 10_000;
/// The overall light is recorded under this id (devices start at 1).
pub const OVERALL: Id = 0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RecDevice {
    pub id: Id,
    pub name: String,
    pub area: String,
    /// Check id and label ("Ping", "TCP 7400").
    pub checks: Vec<(Id, String)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Line {
    Start {
        at: Ms,
        pulse: String,
        profile: String,
        #[serde(default)]
        venue: String,
    },
    /// The inventory, at the start and after every change.
    Devices(Vec<RecDevice>),
    Status {
        at: Ms,
        id: Id,
        status: Status,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        cause: String,
    },
    Event(Event),
    /// Check, metric, smallest, average, largest since the last one.
    Values {
        at: Ms,
        v: Vec<(Id, Metric, f64, f64, f64)>,
    },
    End {
        at: Ms,
    },
}

fn text(l: &Line) -> Option<String> {
    serde_json::to_string(l).ok()
}

#[derive(Default)]
struct Sum {
    min: f64,
    max: f64,
    sum: f64,
    n: u32,
}

/// Collects what happens and turns it into lines.
pub struct Recorder {
    lines: Vec<String>,
    devices: Vec<RecDevice>,
    status: BTreeMap<Id, (Status, String)>,
    sums: BTreeMap<(Id, Metric), Sum>,
    flushed: Ms,
}

impl Recorder {
    pub fn new(p: &Profile, pulse: &str, at: Ms) -> Self {
        let mut r = Recorder {
            lines: Vec::new(),
            devices: Vec::new(),
            status: BTreeMap::new(),
            sums: BTreeMap::new(),
            flushed: at,
        };
        r.line(&Line::Start {
            at,
            pulse: pulse.into(),
            profile: p.name.clone(),
            venue: p.venue.clone(),
        });
        r.inventory(p);
        r
    }

    fn line(&mut self, l: &Line) {
        self.lines.extend(text(l));
    }

    /// The inventory changed (or may have).
    pub fn inventory(&mut self, p: &Profile) {
        let devices: Vec<RecDevice> = p
            .devices
            .iter()
            .map(|d| RecDevice {
                id: d.id,
                name: d.name.clone(),
                area: d.area.clone(),
                checks: d.checks.iter().map(|c| (c.id, c.kind.label())).collect(),
            })
            .collect();
        if devices != self.devices {
            self.status
                .retain(|id, _| *id == OVERALL || devices.iter().any(|d| d.id == *id));
            self.devices = devices.clone();
            self.line(&Line::Devices(devices));
        }
    }

    pub fn result(&mut self, check: Id, r: &ProbeResult) {
        for (m, v) in r.metrics.iter().filter(|(_, v)| v.is_finite()) {
            let s = self.sums.entry((check, *m)).or_insert(Sum {
                min: *v,
                max: *v,
                ..Sum::default()
            });
            s.min = s.min.min(*v);
            s.max = s.max.max(*v);
            s.sum += v;
            s.n += 1;
        }
    }

    pub fn event(&mut self, e: &Event) {
        self.line(&Line::Event(e.clone()));
    }

    /// Note what changed its status since the last call.
    pub fn status(&mut self, engine: &Engine, o: &Overview, at: Ms) {
        let mut now: Vec<(Id, Status, String)> = engine
            .devices()
            .map(|(id, d)| (*id, d.status, d.cause.clone()))
            .collect();
        now.push((OVERALL, o.light, String::new()));
        for (id, status, cause) in now {
            let old = self.status.get(&id);
            // The cause alone changes all the time ("12 ms", "14 ms").
            if old.is_some_and(|(s, _)| *s == status) {
                continue;
            }
            self.status.insert(id, (status, cause.clone()));
            self.line(&Line::Status {
                at,
                id,
                status,
                cause,
            });
        }
    }

    /// The lines to write now; measurements go in every [`BUCKET_MS`].
    pub fn take(&mut self, now: Ms) -> Vec<String> {
        // The clock may have been set back.
        self.flushed = self.flushed.min(now);
        if now >= self.flushed + BUCKET_MS {
            self.values(now);
        }
        std::mem::take(&mut self.lines)
    }

    fn values(&mut self, now: Ms) {
        self.flushed = now;
        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        let v: Vec<_> = std::mem::take(&mut self.sums)
            .into_iter()
            .map(|((c, m), s)| {
                (
                    c,
                    m,
                    r2(s.min),
                    r2(s.sum / f64::from(s.n.max(1))),
                    r2(s.max),
                )
            })
            .collect();
        if !v.is_empty() {
            self.line(&Line::Values { at: now, v });
        }
    }

    /// The last lines.
    pub fn finish(&mut self, now: Ms) -> Vec<String> {
        self.values(now);
        self.line(&Line::End { at: now });
        std::mem::take(&mut self.lines)
    }
}

/// A summary of one measurement over [`BUCKET_MS`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: Ms,
    pub min: f64,
    pub avg: f64,
    pub max: f64,
}

/// A stretch of time with one status.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub from: Ms,
    pub to: Ms,
    pub status: Status,
    pub cause: String,
}

/// A recording read back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    pub profile: String,
    pub venue: String,
    pub pulse: String,
    pub start: Ms,
    pub end: Ms,
    /// It ended properly (not cut off, not still running).
    pub complete: bool,
    /// Every device that was in the inventory at some time.
    pub devices: Vec<RecDevice>,
    /// By device ([`OVERALL`]: the light), without gaps.
    pub spans: BTreeMap<Id, Vec<Span>>,
    pub events: Vec<Event>,
    pub values: BTreeMap<(Id, Metric), Vec<Point>>,
}

impl Recording {
    pub fn read(text: &str) -> Result<Recording, String> {
        let mut r = Recording::default();
        let mut started = false;
        for l in text.lines() {
            // A cut-off last line, or something newer: skipped.
            let Ok(l) = serde_json::from_str::<Line>(l) else {
                continue;
            };
            let at = match l {
                Line::Start {
                    at,
                    pulse,
                    profile,
                    venue,
                } => {
                    if !started {
                        (r.start, r.pulse, r.profile, r.venue) = (at, pulse, profile, venue);
                    }
                    started = true;
                    at
                }
                Line::Devices(ds) => {
                    for (id, spans) in &mut r.spans {
                        // Gone from the inventory: its last status ends here.
                        if *id != OVERALL && !ds.iter().any(|d| d.id == *id) {
                            close(spans, r.end);
                        }
                    }
                    for d in ds {
                        match r.devices.iter_mut().find(|x| x.id == d.id) {
                            Some(x) => *x = d,
                            None => r.devices.push(d),
                        }
                    }
                    r.end
                }
                Line::Status {
                    at,
                    id,
                    status,
                    cause,
                } => {
                    let spans = r.spans.entry(id).or_default();
                    close(spans, at);
                    spans.push(Span {
                        from: at,
                        to: Ms::MAX,
                        status,
                        cause,
                    });
                    at
                }
                Line::Event(e) => {
                    let at = e.at;
                    r.events.push(e);
                    at
                }
                Line::Values { at, v } => {
                    for (c, m, min, avg, max) in v {
                        r.values
                            .entry((c, m))
                            .or_default()
                            .push(Point { at, min, avg, max });
                    }
                    at
                }
                Line::End { at } => {
                    r.complete = true;
                    at
                }
            };
            r.end = r.end.max(at);
        }
        if !started {
            return Err("this is no Pulse recording".into());
        }
        for spans in r.spans.values_mut() {
            close(spans, r.end);
        }
        Ok(r)
    }

    /// How long a device was in `status` between `from` and `to`.
    pub fn time_in(&self, id: Id, status: Status, from: Ms, to: Ms) -> Ms {
        self.spans
            .get(&id)
            .into_iter()
            .flatten()
            .filter(|s| s.status == status)
            .map(|s| s.to.min(to).saturating_sub(s.from.max(from)))
            .sum()
    }

    /// A device's status at `at`.
    pub fn at(&self, id: Id, at: Ms) -> Option<&Span> {
        self.spans
            .get(&id)?
            .iter()
            .find(|s| s.from <= at && at < s.to)
    }
}

fn close(spans: &mut [Span], at: Ms) {
    if let Some(s) = spans.last_mut().filter(|s| s.to == Ms::MAX) {
        s.to = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DeviceKind;
    use crate::probe::{Depth, Outcome};

    fn result(ok: bool, ms: f64) -> ProbeResult {
        let mut r = ProbeResult::new(
            if ok { Outcome::Ok } else { Outcome::Fail },
            Depth::Reachable,
            "x",
        );
        r.metrics.push((Metric::LatencyMs, ms));
        r
    }

    #[test]
    fn a_show_is_written_and_read_back() {
        let mut p = Profile {
            name: "Hall".into(),
            ..Profile::default()
        };
        let d = p.add_device(DeviceKind::Stagebox, "Stagebox", "10.0.0.1");
        let check = p.devices[0].checks[0].id;
        let t0 = 1_000_000;
        let mut e = Engine::new(&p, t0);
        let mut r = Recorder::new(&p, "1.4.0", t0);
        let mut file = Vec::new();
        // 30 s well, 20 s down, well again.
        for s in 0..80u64 {
            let at = t0 + s * 1000;
            let res = result(!(30..50).contains(&s), s as f64);
            r.result(check, &res);
            for ev in e.apply(&p, d, check, &res, at) {
                r.event(&ev);
            }
            r.status(&e, &e.overview(&p), at);
            file.extend(r.take(at));
        }
        file.extend(r.finish(t0 + 80_000));
        let text = file.join("\n");
        let rec = Recording::read(&text).unwrap();
        assert_eq!((rec.profile.as_str(), rec.start), ("Hall", t0));
        assert_eq!(rec.end, t0 + 80_000);
        assert!(rec.complete);
        let spans: Vec<Status> = rec.spans[&d].iter().map(|s| s.status).collect();
        assert_eq!(spans, vec![Status::Ok, Status::Down, Status::Ok]);
        // Red after the third failure, green after the second answer.
        assert_eq!(rec.time_in(d, Status::Down, t0, rec.end), 19_000);
        assert_eq!(rec.at(d, t0 + 40_000).unwrap().cause, "not reachable");
        assert_eq!(rec.spans[&OVERALL][1].status, Status::Warn);
        assert_eq!(rec.events.len(), 2);
        let v = &rec.values[&(check, Metric::LatencyMs)];
        assert_eq!(v.len(), 8);
        assert_eq!((v[1].min, v[1].max), (11.0, 20.0));

        // Cut off in the middle of a line: everything before it is there.
        let rec = Recording::read(&text[..text.len() - 30]).unwrap();
        assert!(!rec.complete);
        assert_eq!(rec.spans[&d].len(), 3);
        assert!(Recording::read("{}\nhello").is_err());
    }

    #[test]
    fn a_removed_device_ends() {
        let mut p = Profile::default();
        let d = p.add_device(DeviceKind::Other, "A", "10.0.0.1");
        let check = p.devices[0].checks[0].id;
        let mut e = Engine::new(&p, 0);
        let mut r = Recorder::new(&p, "1", 0);
        e.apply(&p, d, check, &result(true, 1.0), 1000);
        r.status(&e, &e.overview(&p), 1000);
        let mut file = r.take(5000);
        p.devices.clear();
        e.sync(&p, 6000);
        r.inventory(&p);
        r.status(&e, &e.overview(&p), 6000);
        file.extend(r.finish(60_000));
        let rec = Recording::read(&file.join("\n")).unwrap();
        assert_eq!(rec.devices.len(), 1);
        assert!(rec.spans[&d].last().unwrap().to < 60_000);
    }

    #[test]
    fn a_clock_set_back_does_not_stop_the_measurements() {
        let mut p = Profile::default();
        p.add_device(DeviceKind::Other, "A", "10.0.0.1");
        let check = p.devices[0].checks[0].id;
        let mut r = Recorder::new(&p, "1", 3_600_000);
        // Set back by half an hour: measurements still go in every 10 s.
        let mut lines = 0;
        for s in 0..60u64 {
            r.result(check, &result(true, 1.0));
            lines += r
                .take(1_800_000 + s * 1000)
                .iter()
                .filter(|l| l.contains("values"))
                .count();
        }
        assert!(lines >= 5, "{lines}");
    }
}
