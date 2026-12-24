//! The SNMP probe: one v2c GET (read-only) to a switch per run, for its
//! name and uptime and, if a port is set, that port's state and errors.
//! And all ports of a switch with a few GETBULKs, every ten seconds.

use crate::probe::{ipv4, unknown, BoxFut, Ctx, Probe, Target};
use pulse_core::probe::{Depth, Metric, Outcome, ProbeResult};
use pulse_core::snmp::{judge, restarted, Message, Reading, RESPONSE};
use pulse_core::switch::{self, Ports, Walk};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

pub struct SnmpProbe {
    target: Target,
    community: String,
    if_index: u32,
    port: u16,
    request: i32,
    last: Option<Reading>,
    /// When a restart was seen: yellow for a while, or nobody would notice.
    restart: Option<Instant>,
}

/// A restart keeps the check yellow for so long.
const RESTART_SHOWN: Duration = Duration::from_secs(60);

impl SnmpProbe {
    pub(crate) fn new(target: Target, community: &str, if_index: u32, port: u16) -> Self {
        SnmpProbe {
            target,
            community: community.trim().to_string(),
            if_index,
            port,
            request: 1,
            last: None,
            restart: None,
        }
    }
}

impl Probe for SnmpProbe {
    fn cost(&self, _ctx: &Ctx) -> u32 {
        1
    }

    fn run<'a>(&'a mut self, ctx: &'a Ctx) -> BoxFut<'a, ProbeResult> {
        Box::pin(async move {
            let via = format!("SNMP (UDP {})", self.port);
            if self.community.is_empty() {
                return unknown(Depth::Answers, "no SNMP community set", &via);
            }
            let ip = match ipv4(&mut self.target, ctx, Depth::Answers, &via).await {
                Ok(ip) => ip,
                Err(r) => return r,
            };
            self.request = self.request.wrapping_add(1).max(1);
            let id = self.request;
            let req = Message::get(&self.community, id, Reading::oids(self.if_index)).encode();
            let to = SocketAddr::new(IpAddr::V4(ip), self.port);
            let asked = crate::udp::ask(ctx.source, to, &req, ctx.timeout, |b, from| {
                if from.ip() != IpAddr::V4(ip) {
                    return None;
                }
                Message::decode(b).filter(|m| m.pdu == RESPONSE && m.request_id == id)
            })
            .await;
            let mut r = match asked {
                Ok(Some((m, ms))) if m.error_status != 0 => {
                    let mut r = ProbeResult::new(
                        Outcome::Fail,
                        Depth::Answers,
                        format!("the switch answers with SNMP error {}", m.error_status),
                    );
                    r.metrics.push((Metric::AnswerMs, ms));
                    r
                }
                Ok(Some((m, ms))) => {
                    let reading = Reading::from(&m, self.if_index);
                    let new = self.last.as_ref().is_some_and(|l| restarted(l, &reading));
                    let (mut o, mut msg) = judge(self.last.as_ref(), &reading);
                    if new {
                        self.restart = Some(Instant::now());
                    } else if self.restart.is_some_and(|t| t.elapsed() > RESTART_SHOWN) {
                        self.restart = None;
                    } else if self.restart.is_some() && o == Outcome::Ok {
                        (o, msg) = (Outcome::Degraded, format!("{msg} (restarted a moment ago)"));
                    }
                    let mut r = ProbeResult::new(o, Depth::Answers, msg);
                    if new {
                        r.notes.push("the switch restarted".into());
                    }
                    r.metrics.push((Metric::AnswerMs, ms));
                    r.raw = format!("{ip}:{} {:?}", self.port, reading);
                    self.last = Some(reading);
                    r
                }
                Ok(None) => ProbeResult::new(Outcome::Fail, Depth::Answers, NO_ANSWER),
                Err(e) => {
                    ProbeResult::new(Outcome::Fail, Depth::Answers, format!("cannot ask: {e}"))
                }
            };
            r.via = via;
            r
        })
    }
}

const NO_ANSWER: &str = "no SNMP answer (SNMP off, wrong community, or not allowed from here?)";

pub struct PortsProbe {
    target: Target,
    community: String,
    gigabit: Vec<u32>,
    max_load: f64,
    port: u16,
    request: i32,
    /// Questions the last run took.
    asked: u32,
    last: Option<(Instant, Ports)>,
    /// The switch knows nothing about PoE: not asked again.
    no_poe: bool,
}

impl PortsProbe {
    pub(crate) fn new(
        target: Target,
        community: &str,
        gigabit: Vec<u32>,
        max_load: f64,
        port: u16,
    ) -> Self {
        PortsProbe {
            target,
            community: community.trim().to_string(),
            gigabit,
            max_load,
            port,
            request: 1,
            asked: 10,
            last: None,
            no_poe: false,
        }
    }

    async fn walk(
        &mut self,
        ip: Ipv4Addr,
        ctx: &Ctx,
        until: Instant,
        columns: Vec<pulse_core::snmp::Oid>,
    ) -> Result<Walk, String> {
        let to = SocketAddr::new(IpAddr::V4(ip), self.port);
        let mut w = Walk::new(columns);
        let mut lost = 0;
        loop {
            self.request = self.request.wrapping_add(1).max(1);
            let id = self.request;
            let Some(q) = w.ask(&self.community, id) else {
                return Ok(w);
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the switch answers too slowly".into());
            }
            self.asked += 1;
            let wait = left.min(Duration::from_millis(1500));
            let asked = crate::udp::ask(ctx.source, to, &q.encode(), wait, |b, from| {
                if from.ip() != IpAddr::V4(ip) {
                    return None;
                }
                Message::decode(b).filter(|m| m.pdu == RESPONSE && m.request_id == id)
            })
            .await;
            match asked {
                Ok(Some((m, _))) if m.error_status != 0 => {
                    return Err(format!(
                        "the switch answers with SNMP error {}",
                        m.error_status
                    ))
                }
                Ok(Some((m, _))) => {
                    lost = 0;
                    if !w.take(&m) {
                        return Ok(w);
                    }
                }
                // One lost packet is no reason to start again.
                Ok(None) if lost == 0 => lost += 1,
                Ok(None) => return Err(NO_ANSWER.into()),
                Err(e) => return Err(format!("cannot ask: {e}")),
            }
        }
    }

    async fn read(&mut self, ip: Ipv4Addr, ctx: &Ctx) -> Result<Ports, String> {
        let until = Instant::now() + ctx.timeout;
        let ports = self.walk(ip, ctx, until, switch::port_columns()).await?;
        let mut main = Walk::new(Vec::new());
        let mut each = Walk::new(Vec::new());
        if !self.no_poe {
            // The ports are known: trouble with the PoE table costs only that.
            match self.walk(ip, ctx, until, switch::poe_main_columns()).await {
                Ok(w) if w.rows.is_empty() => self.no_poe = true,
                Ok(w) => {
                    main = w;
                    let w = self.walk(ip, ctx, until, switch::poe_port_columns());
                    each = w.await.unwrap_or(each);
                }
                Err(_) => {}
            }
        }
        Ok(Ports::from(&ports, &main, &each))
    }
}

impl Probe for PortsProbe {
    fn cost(&self, _ctx: &Ctx) -> u32 {
        self.asked.max(1)
    }

    fn run<'a>(&'a mut self, ctx: &'a Ctx) -> BoxFut<'a, ProbeResult> {
        Box::pin(async move {
            let via = format!("SNMP (UDP {})", self.port);
            if self.community.is_empty() {
                return unknown(Depth::Answers, "no SNMP community set", &via);
            }
            let ip = match ipv4(&mut self.target, ctx, Depth::Answers, &via).await {
                Ok(ip) => ip,
                Err(r) => return r,
            };
            self.asked = 0;
            let mut r = match self.read(ip, ctx).await {
                Ok(now) => {
                    let at = Instant::now();
                    let prev = self
                        .last
                        .as_ref()
                        .map(|(t, p)| (p, at.duration_since(*t).as_secs_f64()));
                    let (o, msg) = switch::judge(&now, prev, &self.gigabit, self.max_load);
                    let loads = prev.map(|(p, s)| now.loads(p, s)).unwrap_or_default();
                    let mut r = ProbeResult::new(o, Depth::Data, msg);
                    if let Some(l) = loads.values().copied().reduce(f64::max) {
                        r.metrics.push((Metric::LoadPct, l));
                    }
                    if let Some((w, _)) = now.poe {
                        r.metrics.push((Metric::PoeWatts, w as f64));
                    }
                    r.raw = now.table(&loads);
                    self.last = Some((at, now));
                    r
                }
                Err(e) => ProbeResult::new(Outcome::Fail, Depth::Answers, e),
            };
            r.via = via;
            r
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulse_core::snmp::{sys_name, sys_uptime, Value, GET_BULK};
    use pulse_core::switch::{answer_bulk, mib, poe_main_columns, Port};

    /// A switch on loopback; `answer`: its answer, or none.
    async fn switch(answer: impl Fn(&Message) -> Option<Message> + Send + 'static) -> u16 {
        let s = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = s.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            while let Ok((n, from)) = s.recv_from(&mut buf).await {
                let a = Message::decode(&buf[..n]).and_then(|m| answer(&m));
                if let Some(a) = a {
                    let _ = s.send_to(&a.encode(), from).await;
                }
            }
        });
        port
    }

    #[tokio::test]
    async fn a_restart_stays_yellow_long_enough_to_be_seen() {
        let up = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(900_000));
        let u = up.clone();
        let port = switch(move |m| {
            Some(Message {
                pdu: RESPONSE,
                vars: vec![
                    (sys_name(), Value::Bytes(b"FOH".to_vec())),
                    (
                        sys_uptime(),
                        Value::Ticks(u.fetch_add(500, std::sync::atomic::Ordering::Relaxed)),
                    ),
                ],
                ..m.clone()
            })
        })
        .await;
        let ctx = Ctx::simple(Duration::from_secs(1));
        let mut p = SnmpProbe::new(Target::new("127.0.0.1"), "public", 0, port);
        assert_eq!(p.run(&ctx).await.outcome, Outcome::Ok);
        up.store(1000, std::sync::atomic::Ordering::Relaxed);
        let r = p.run(&ctx).await;
        assert_eq!(r.outcome, Outcome::Degraded);
        assert_eq!(r.notes, vec!["the switch restarted"]);
        // Yellow takes three results in a row.
        for _ in 0..3 {
            let r = p.run(&ctx).await;
            assert_eq!(r.outcome, Outcome::Degraded, "{}", r.message);
            assert!(r.notes.is_empty());
        }
    }

    #[tokio::test]
    async fn a_switch_silent_about_its_power_still_tells_its_ports() {
        let ports = Ports {
            ports: vec![Port {
                index: 1,
                name: "ge1".into(),
                up: true,
                mbit: 1000,
                octets_in: Some(1),
                octets_out: Some(1),
                errors: 0,
            }],
            ..Ports::default()
        };
        let m = mib(&ports);
        let port = switch(move |q| {
            let poe = &poe_main_columns()[0][..7];
            if q.pdu != GET_BULK || q.vars.iter().any(|(o, _)| o.starts_with(poe)) {
                return None;
            }
            Some(Message {
                pdu: RESPONSE,
                error_status: 0,
                error_index: 0,
                vars: answer_bulk(q, &m),
                ..q.clone()
            })
        })
        .await;
        let ctx = Ctx::simple(Duration::from_secs(1));
        let t = Target::new("127.0.0.1");
        let r = PortsProbe::new(t, "public", Vec::new(), 80.0, port)
            .run(&ctx)
            .await;
        assert_eq!(r.outcome, Outcome::Ok, "{}", r.message);
        assert!(r.message.starts_with("1 of 1 ports up"), "{}", r.message);
    }
}
