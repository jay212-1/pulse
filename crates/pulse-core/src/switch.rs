//! All ports of a managed switch at once: load, speed, errors and power over
//! Ethernet, read over SNMP v2c with GETBULK (a question like GET, for
//! several rows at a time). This knows which tables to read, puts the rows
//! together and judges them; `pulse-net` asks.

use crate::probe::Outcome;
use crate::snmp::{Message, Oid, Value};
use std::collections::BTreeMap;

const IF: [u32; 9] = [1, 3, 6, 1, 2, 1, 2, 2, 1];
const IFX: [u32; 10] = [1, 3, 6, 1, 2, 1, 31, 1, 1, 1];
const POE_MAIN: [u32; 10] = [1, 3, 6, 1, 2, 1, 105, 1, 3, 1];
const POE_PORT: [u32; 10] = [1, 3, 6, 1, 2, 1, 105, 1, 1, 1];

fn col(table: &[u32], c: &[u32]) -> Oid {
    [table, c].concat()
}

/// The columns of the three tables, in the order [`Ports::from`] wants them.
pub fn port_columns() -> Vec<Oid> {
    vec![
        col(&IF, &[3]),   // type
        col(&IF, &[8]),   // oper status
        col(&IF, &[14]),  // in errors
        col(&IFX, &[1]),  // name
        col(&IFX, &[15]), // Mbit/s
        col(&IFX, &[6]),  // octets in
        col(&IFX, &[10]), // octets out
    ]
}
pub fn poe_main_columns() -> Vec<Oid> {
    // Watts it can give, watts it gives.
    vec![col(&POE_MAIN, &[1, 2]), col(&POE_MAIN, &[1, 4])]
}
pub fn poe_port_columns() -> Vec<Oid> {
    vec![col(&POE_PORT, &[6])]
}

/// Reads whole columns, a few rows per question.
pub struct Walk {
    columns: Vec<Oid>,
    /// Where each column goes on; `None`: read to its end.
    next: Vec<Option<Oid>>,
    asked: Vec<usize>,
    /// Row index (what follows the column) -> a value per column.
    pub rows: BTreeMap<Vec<u32>, Vec<Option<Value>>>,
}

impl Walk {
    /// More rows than any switch has ports: stop.
    const MOST: usize = 1024;

    pub fn new(columns: Vec<Oid>) -> Self {
        Walk {
            next: columns.iter().cloned().map(Some).collect(),
            columns,
            asked: Vec::new(),
            rows: BTreeMap::new(),
        }
    }

    /// The next question, or `None` at the end.
    pub fn ask(&mut self, community: &str, request_id: i32) -> Option<Message> {
        if self.rows.len() >= Self::MOST {
            return None;
        }
        self.asked = (0..self.next.len())
            .filter(|i| self.next[*i].is_some())
            .collect();
        if self.asked.is_empty() {
            return None;
        }
        let oids = self.asked.iter().filter_map(|i| self.next[*i].clone());
        // An answer should fit into one packet.
        let rows = (48 / self.asked.len()).clamp(1, 24) as i64;
        Some(Message::bulk(community, request_id, rows, oids.collect()))
    }

    /// Take an answer; false if it brought nothing new (stop then).
    pub fn take(&mut self, m: &Message) -> bool {
        let n = self.asked.len();
        let mut progress = false;
        // Columns past their end in this answer.
        let mut done = vec![false; n];
        for (k, (oid, v)) in m.vars.iter().enumerate() {
            let slot = k % n;
            if done[slot] {
                continue;
            }
            let i = self.asked[slot];
            let column = &self.columns[i];
            let on = matches!(&self.next[i], Some(at) if oid > at);
            if !on || !oid.starts_with(column) || *v == Value::EndOfMib {
                done[slot] = true;
                self.next[i] = None;
                progress = true;
                continue;
            }
            let row = self
                .rows
                .entry(oid[column.len()..].to_vec())
                .or_insert_with(|| vec![None; self.columns.len()]);
            row[i] = Some(v.clone());
            self.next[i] = Some(oid.clone());
            progress = true;
        }
        progress
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    pub index: u32,
    pub name: String,
    pub up: bool,
    /// Mbit/s; 0: not told.
    pub mbit: u64,
    pub octets_in: Option<u64>,
    pub octets_out: Option<u64>,
    pub errors: u64,
}

impl Port {
    fn label(&self) -> String {
        if self.name.is_empty() || self.name == self.index.to_string() {
            format!("port {}", self.index)
        } else {
            format!("port {} ({})", self.index, self.name)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Ports {
    pub ports: Vec<Port>,
    /// Watts given and possible, all power supplies together.
    pub poe: Option<(u64, u64)>,
    /// Ports where the power supply reports a fault.
    pub poe_faults: Vec<u32>,
}

impl Ports {
    pub fn from(ports: &Walk, poe_main: &Walk, poe_port: &Walk) -> Ports {
        let num = |v: &Option<Value>| v.as_ref().and_then(Value::number);
        let list = ports
            .rows
            .iter()
            // Sockets only (ethernetCsmacd), not VLANs, trunks, loopback.
            .filter(|(i, r)| i.len() == 1 && num(&r[0]) == Some(6))
            .map(|(i, r)| Port {
                index: i[0],
                name: r[3].as_ref().and_then(Value::text).unwrap_or_default(),
                up: num(&r[1]) == Some(1),
                mbit: num(&r[4]).unwrap_or(0),
                octets_in: num(&r[5]),
                octets_out: num(&r[6]),
                errors: num(&r[2]).unwrap_or(0),
            })
            .collect();
        let sum = |c: usize| {
            let v = poe_main.rows.values().filter_map(|r| num(&r[c]));
            v.fold(0u64, u64::saturating_add)
        };
        let (most, now) = (sum(0), sum(1));
        Ports {
            ports: list,
            poe: (most > 0).then_some((now, most)),
            poe_faults: poe_port
                .rows
                .iter()
                .filter(|(_, r)| num(&r[0]) == Some(4))
                .filter_map(|(i, _)| i.last().copied())
                .collect(),
        }
    }

    /// Load of each port since `prev`, percent of its speed (the busier
    /// direction), `secs` apart.
    pub fn loads(&self, prev: &Ports, secs: f64) -> BTreeMap<u32, f64> {
        let mut out = BTreeMap::new();
        for p in self.ports.iter().filter(|p| p.up && p.mbit > 0) {
            let Some(q) = prev.ports.iter().find(|q| q.index == p.index) else {
                continue;
            };
            let delta = |a: Option<u64>, b: Option<u64>| a?.checked_sub(b?);
            let Some(octets) = delta(p.octets_in, q.octets_in)
                .into_iter()
                .chain(delta(p.octets_out, q.octets_out))
                .max()
            else {
                continue;
            };
            if secs > 0.5 {
                let mbit = octets as f64 * 8.0 / 1e6 / secs;
                out.insert(p.index, (mbit * 100.0 / p.mbit as f64).min(100.0));
            }
        }
        out
    }

    /// A line per port, for the raw data.
    pub fn table(&self, loads: &BTreeMap<u32, f64>) -> String {
        let mut t = String::new();
        for p in &self.ports {
            let state = match (p.up, p.mbit) {
                (false, _) => "down".to_string(),
                (true, 0) => "up".to_string(),
                (true, m) => format!("{m} Mbit/s"),
            };
            let load = loads
                .get(&p.index)
                .map(|l| format!(", load {l:.1} %"))
                .unwrap_or_default();
            t.push_str(&format!(
                "{} {}: {state}{load}, {} errors\n",
                p.index, p.name, p.errors
            ));
        }
        if let Some((now, most)) = self.poe {
            t.push_str(&format!("PoE: {now} of {most} W\n"));
        }
        t.trim_end().to_string()
    }
}

/// "1-4, 8" -> 1, 2, 3, 4, 8 (also "1 - 4" and with a long dash). What is
/// no number is left out.
pub fn port_list(s: &str) -> Vec<u32> {
    let mut v: Vec<u32> = Vec::new();
    let mut s = s.replace(['\u{2013}', '\u{2014}'], "-");
    while s.contains(" -") || s.contains("- ") {
        s = s.replace(" -", "-").replace("- ", "-");
    }
    for part in s.split([',', ';', ' ']).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                    v.extend((a.min(b)..=a.max(b)).take(1024));
                }
            }
            None => v.extend(part.parse::<u32>().ok()),
        }
    }
    v.sort_unstable();
    v.dedup();
    v
}

fn some_ports(v: &[String]) -> String {
    match v.len() {
        0..=3 => v.join(", "),
        n => format!("{} and {} more", v[..3].join(", "), n - 3),
    }
}

/// `gigabit`: ports that must be up with 1 Gbit/s or more. `prev`: the
/// reading before and the seconds since.
pub fn judge(
    now: &Ports,
    prev: Option<(&Ports, f64)>,
    gigabit: &[u32],
    max_load: f64,
) -> (Outcome, String) {
    if now.ports.is_empty() {
        return (
            Outcome::Fail,
            "the switch answers, but lists no ports".into(),
        );
    }
    let loads = prev.map(|(p, s)| now.loads(p, s)).unwrap_or_default();
    let (mut fail, mut warn) = (Vec::new(), Vec::new());
    let must = |i: &u32| gigabit.contains(i);
    let by = |f: &dyn Fn(&Port) -> bool| -> Vec<String> {
        now.ports.iter().filter(|p| f(p)).map(Port::label).collect()
    };
    let gone: Vec<String> = gigabit
        .iter()
        .filter(|i| !now.ports.iter().any(|p| p.index == **i))
        .map(|i| format!("port {i}"))
        .collect();
    if !gone.is_empty() {
        warn.push(format!("no such port: {}", some_ports(&gone)));
    }
    let down = by(&|p| must(&p.index) && !p.up);
    if !down.is_empty() {
        fail.push(format!("{} down", some_ports(&down)));
    }
    let slow = by(&|p| must(&p.index) && p.up && p.mbit > 0 && p.mbit < 1000);
    if !slow.is_empty() {
        warn.push(format!("{} slower than 1 Gbit/s", some_ports(&slow)));
    }
    for p in &now.ports {
        if let Some(l) = loads.get(&p.index).filter(|l| **l > max_load) {
            warn.push(format!("{} at {l:.0} % load", p.label()));
        }
    }
    if let Some((before, _)) = prev {
        let broken = by(&|p| {
            before
                .ports
                .iter()
                .any(|q| q.index == p.index && p.errors > q.errors)
        });
        if !broken.is_empty() {
            warn.push(format!("new errors on {}", some_ports(&broken)));
        }
    }
    if !now.poe_faults.is_empty() {
        let v: Vec<String> = now.poe_faults.iter().map(|i| format!("port {i}")).collect();
        warn.push(format!("PoE fault on {}", some_ports(&v)));
    }
    let mut poe = String::new();
    if let Some((w, most)) = now.poe {
        poe = format!(", PoE {w} of {most} W");
        if w as f64 > most as f64 * 0.9 {
            warn.push(format!("PoE almost used up: {w} of {most} W"));
        }
    }
    if !fail.is_empty() || !warn.is_empty() {
        let o = if fail.is_empty() {
            Outcome::Degraded
        } else {
            Outcome::Fail
        };
        return (o, [fail, warn].concat().join(", "));
    }
    let up = now.ports.iter().filter(|p| p.up).count();
    let slow: Vec<String> = now
        .ports
        .iter()
        .filter(|p| p.up && p.mbit > 0 && p.mbit < 1000)
        .map(|p| p.index.to_string())
        .collect();
    let slow = if slow.is_empty() {
        String::new()
    } else {
        format!(" (100 Mbit/s or less: {})", some_ports(&slow))
    };
    let busy = loads
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, l)| format!(", busiest port {i} at {l:.0} %"))
        .unwrap_or_default();
    (
        Outcome::Ok,
        format!("{up} of {} ports up{slow}{busy}{poe}", now.ports.len()),
    )
}

/// Answers a GETNEXT/GETBULK from a sorted list, as a switch does (for the
/// simulator and tests).
pub fn answer_bulk(m: &Message, mib: &BTreeMap<Oid, Value>) -> Vec<(Oid, Value)> {
    let mut at: Vec<Oid> = m.vars.iter().map(|(o, _)| o.clone()).collect();
    let mut out = Vec::new();
    for _ in 0..m.error_index.clamp(1, 50) {
        for o in &mut at {
            let after = (
                std::ops::Bound::Excluded(o.clone()),
                std::ops::Bound::Unbounded,
            );
            match mib.range(after).next() {
                Some((k, v)) => {
                    out.push((k.clone(), v.clone()));
                    *o = k.clone();
                }
                None => out.push((o.clone(), Value::EndOfMib)),
            }
        }
    }
    out
}

/// The tables of a made-up switch.
pub fn mib(p: &Ports) -> BTreeMap<Oid, Value> {
    let mut m = BTreeMap::new();
    let cols = port_columns();
    for q in &p.ports {
        let values = [
            Value::Int(6),
            Value::Int(if q.up { 1 } else { 2 }),
            Value::Counter(q.errors),
            Value::Bytes(q.name.clone().into_bytes()),
            Value::Gauge(q.mbit),
            Value::Counter(q.octets_in.unwrap_or(0)),
            Value::Counter(q.octets_out.unwrap_or(0)),
        ];
        for (c, v) in cols.iter().zip(values) {
            m.insert([c.as_slice(), &[q.index]].concat(), v);
        }
    }
    // A VLAN is no port.
    m.insert([cols[0].as_slice(), &[1001]].concat(), Value::Int(53));
    if let Some((now, most)) = p.poe {
        let c = poe_main_columns();
        m.insert([c[0].as_slice(), &[1]].concat(), Value::Gauge(most));
        m.insert([c[1].as_slice(), &[1]].concat(), Value::Gauge(now));
        for q in &p.ports {
            let state = if p.poe_faults.contains(&q.index) {
                4
            } else {
                3
            };
            m.insert(
                [poe_port_columns()[0].as_slice(), &[1, q.index]].concat(),
                Value::Int(state),
            );
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snmp::RESPONSE;

    fn sw(n: u32) -> Ports {
        Ports {
            ports: (1..=n)
                .map(|i| Port {
                    index: i,
                    name: format!("ge{i}"),
                    up: i != 3,
                    mbit: if i == 4 { 100 } else { 1000 },
                    octets_in: Some(1_000_000 * u64::from(i)),
                    octets_out: Some(5),
                    errors: 0,
                })
                .collect(),
            poe: Some((84, 370)),
            poe_faults: Vec::new(),
        }
    }

    /// Ask a made-up switch; `cut`: it leaves out the end of long answers.
    fn read(p: &Ports, cut: usize) -> (Ports, usize) {
        let m = mib(p);
        let mut asked = 0;
        let mut walk = |cols| {
            let mut w = Walk::new(cols);
            while let Some(q) = w.ask("public", 1) {
                asked += 1;
                assert!(asked < 200, "does not end");
                // Over the wire and back.
                let q = Message::decode(&q.encode()).unwrap();
                let mut vars = answer_bulk(&q, &m);
                vars.truncate(cut);
                let a = Message {
                    pdu: RESPONSE,
                    error_status: 0,
                    error_index: 0,
                    vars,
                    ..q
                };
                let bytes = a.encode();
                assert!(bytes.len() < 1500, "{} bytes", bytes.len());
                if !w.take(&Message::decode(&bytes).unwrap()) {
                    break;
                }
            }
            w
        };
        let (a, b, c) = (
            walk(port_columns()),
            walk(poe_main_columns()),
            walk(poe_port_columns()),
        );
        (Ports::from(&a, &b, &c), asked)
    }

    #[test]
    fn reads_all_ports_in_a_few_questions() {
        let p = sw(48);
        let (got, asked) = read(&p, usize::MAX);
        assert_eq!(got, p);
        assert!(asked <= 14, "{asked} questions");
        // Short answers take more questions, but nothing is lost.
        assert_eq!(read(&p, 10).0, p);
        // No PoE, and a switch that knows none of it.
        let plain = Ports { poe: None, ..sw(8) };
        assert_eq!(read(&plain, usize::MAX).0, plain);
        assert_eq!(read(&Ports::default(), usize::MAX).0, Ports::default());
    }

    #[test]
    fn judging() {
        let a = sw(8);
        let mut b = sw(8);
        b.ports[0].octets_in = Some(1_000_000 + 12_500_000 * 10);
        let (o, m) = judge(&b, Some((&a, 10.0)), &[], 80.0);
        assert_eq!(o, Outcome::Ok);
        assert_eq!(
            m,
            "7 of 8 ports up (100 Mbit/s or less: 4), busiest port 1 at 10 %, PoE 84 of 370 W"
        );
        assert_eq!(
            judge(&b, Some((&a, 1.0)), &[], 80.0).1,
            "port 1 (ge1) at 100 % load"
        );
        let (o, m) = judge(&b, None, &[1, 3, 4], 80.0);
        assert_eq!(o, Outcome::Fail);
        assert_eq!(m, "port 3 (ge3) down, port 4 (ge4) slower than 1 Gbit/s");
        b.poe = Some((360, 370));
        b.poe_faults = vec![7];
        b.ports[1].errors = 9;
        let (o, m) = judge(&b, Some((&a, 10.0)), &[], 80.0);
        assert_eq!(o, Outcome::Degraded);
        assert_eq!(
            m,
            "new errors on port 2 (ge2), PoE fault on port 7, PoE almost used up: 360 of 370 W"
        );
        // Counters that start again are no load.
        assert_eq!(a.loads(&b, 10.0).get(&1), Some(&0.0));
        assert_eq!(judge(&Ports::default(), None, &[], 80.0).0, Outcome::Fail);
    }

    #[test]
    fn port_lists() {
        assert_eq!(port_list("1-3, 8;10 x 3"), vec![1, 2, 3, 8, 10]);
        assert!(port_list("").is_empty());
        assert_eq!(port_list("1-4000000000").len(), 1024);
    }

    #[test]
    fn port_lists_as_people_write_them() {
        assert_eq!(port_list("1 - 4, 8"), vec![1, 2, 3, 4, 8]);
        assert_eq!(port_list("1\u{2013}3 5"), vec![1, 2, 3, 5]);
        assert_eq!(port_list("4-1"), vec![1, 2, 3, 4]);
    }

    #[test]
    fn absurd_numbers_do_no_harm() {
        let mut main = Walk::new(poe_main_columns());
        for i in 0..3 {
            main.rows.insert(
                vec![i],
                vec![
                    Some(Value::Counter(u64::MAX)),
                    Some(Value::Counter(u64::MAX)),
                ],
            );
        }
        let none = || Walk::new(Vec::new());
        let p = Ports::from(&none(), &main, &none());
        assert_eq!(p.poe, Some((u64::MAX, u64::MAX)));
    }
}
