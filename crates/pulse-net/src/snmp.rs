//! The SNMP probe: one v2c GET (read-only) to a switch per run, for its
//! name and uptime and, if a port is set, that port's state and errors.
//! And all ports of a switch with a few GETBULKs, every ten seconds.

use crate::probe::{ipv4, unknown, BoxFut, Ctx, Probe, Target};
use pulse_core::probe::{Depth, Metric, Outcome, ProbeResult};
use pulse_core::snmp::{judge, Message, Reading, RESPONSE};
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
}

impl SnmpProbe {
    pub(crate) fn new(target: Target, community: &str, if_index: u32, port: u16) -> Self {
        SnmpProbe {
            target,
            community: community.trim().to_string(),
            if_index,
            port,
            request: 1,
            last: None,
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
                    let (o, msg) = judge(self.last.as_ref(), &reading);
                    let mut r = ProbeResult::new(o, Depth::Answers, msg);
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
            main = self
                .walk(ip, ctx, until, switch::poe_main_columns())
                .await?;
            if main.rows.is_empty() {
                self.no_poe = true;
            } else {
                each = self
                    .walk(ip, ctx, until, switch::poe_port_columns())
                    .await?;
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
