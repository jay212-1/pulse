//! Asks Show Master how it is doing, and on a backup computer the main one
//! too, to compare them.

use crate::probe::{BoxFut, Ctx, Probe, Target};
use pulse_core::probe::{Depth, Metric, Outcome, ProbeResult};
use pulse_core::show_master::{compare, judge, Health, PATH};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Underruns count as a problem for so long.
const RECENT: Duration = Duration::from_secs(60);

pub struct ShowMasterProbe {
    target: Target,
    port: u16,
    main: Option<(Target, u16)>,
    /// Underruns seen before, and new ones.
    underruns: Option<u64>,
    recent: VecDeque<(Instant, u64)>,
}

/// "10.0.0.5" or "10.0.0.5:7401".
fn host_port(s: &str, default: u16) -> (String, u16) {
    match s.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => match p.parse() {
            Ok(p) => (h.to_string(), p),
            Err(_) => (s.to_string(), default),
        },
        _ => (s.to_string(), default),
    }
}

impl ShowMasterProbe {
    pub(crate) fn new(target: Target, port: u16, main: &str) -> Self {
        let main = main.trim();
        ShowMasterProbe {
            target,
            port,
            main: (!main.is_empty()).then(|| {
                let (h, p) = host_port(main, pulse_core::show_master::PORT);
                (Target::new(&h), p)
            }),
            underruns: None,
            recent: VecDeque::new(),
        }
    }

    /// New underruns since the last run; a restarted program starts at 0.
    fn count(&mut self, total: u64) -> u64 {
        let new = match self.underruns {
            Some(old) if total >= old => total - old,
            Some(_) => total,
            None => 0,
        };
        self.underruns = Some(total);
        if new > 0 {
            self.recent.push_back((Instant::now(), new));
        }
        while self
            .recent
            .front()
            .is_some_and(|(t, _)| t.elapsed() > RECENT)
        {
            self.recent.pop_front();
        }
        new
    }
}

/// The answer and its text, or how far it got and why not.
async fn ask(
    target: &mut Target,
    port: u16,
    ctx: &Ctx,
) -> Result<(Health, String), (Depth, String)> {
    let ip = target
        .ip(ctx.timeout)
        .await
        .map_err(|e| (Depth::Reachable, e))?;
    match crate::http::get(ip, port, PATH, ctx.source, ctx.timeout).await {
        Ok((code, body)) => match serde_json::from_str::<Health>(&body) {
            Ok(h) if code == 200 && h.app == "show-master" => Ok((h, body)),
            _ => Err((
                Depth::Data,
                format!("port {port} answers, but tells no state (needs Show Master 1.8.0)"),
            )),
        },
        Err(e) if e.contains("refused") => Err((
            Depth::Reachable,
            "Show Master is not running, or its remote is off (connection refused)".into(),
        )),
        Err(e) => Err((Depth::Port, format!("Show Master: {e}"))),
    }
}

impl Probe for ShowMasterProbe {
    fn cost(&self, _ctx: &Ctx) -> u32 {
        if self.main.is_some() {
            6
        } else {
            3
        }
    }

    fn run<'a>(&'a mut self, ctx: &'a Ctx) -> BoxFut<'a, ProbeResult> {
        Box::pin(async move {
            let start = Instant::now();
            let own = async {
                let r = ask(&mut self.target, self.port, ctx).await;
                (r, start.elapsed().as_secs_f64() * 1000.0)
            };
            let main = async {
                match &mut self.main {
                    Some((t, p)) => Some(ask(t, *p, ctx).await),
                    None => None,
                }
            };
            let ((own, ms), main) = tokio::join!(own, main);
            let mut r = match own {
                Err((depth, e)) => ProbeResult::new(
                    // An older version is no failure of the show.
                    if depth == Depth::Data {
                        Outcome::Degraded
                    } else {
                        Outcome::Fail
                    },
                    depth,
                    e,
                ),
                Ok((h, body)) => {
                    let new = self.count(h.audio.underruns);
                    let recent = self.recent.iter().map(|(_, n)| n).sum();
                    let (o, msg) = match main {
                        None => judge(&h, recent),
                        Some(Ok((m, _))) => compare(&m, &h, recent),
                        Some(Err((_, e))) => {
                            let (o, t) = judge(&h, recent);
                            let t = format!("cannot compare with the main computer: {e}; {t}");
                            (
                                if o == Outcome::Ok {
                                    Outcome::Degraded
                                } else {
                                    o
                                },
                                t,
                            )
                        }
                    };
                    let mut r = ProbeResult::new(o, Depth::Data, msg);
                    r.metrics.push((Metric::AnswerMs, ms));
                    r.raw = body;
                    if new > 0 {
                        r.notes.push(format!("{new} new audio underruns"));
                    }
                    r
                }
            };
            r.via = format!("Show Master (TCP {})", self.port);
            r
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{serve, Answer};

    async fn fake(hash: &'static str, role: &'static str, under: u64) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let n = std::sync::atomic::AtomicU64::new(0);
        tokio::spawn(serve(l, move |p| {
            assert_eq!(p, PATH, "Pulse only asks for the state");
            // The first answer has no underruns, later ones do.
            let u = if n.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 0 {
                under
            } else {
                0
            };
            Answer::json(format!(
                r#"{{"app":"show-master","version":"1.8.0","mode":"live","show_hash":"{hash}","cues":3,
                "audio":{{"underruns":{u}}},"link":{{"role":"{role}","connected":true}}}}"#
            ))
        }));
        port
    }

    #[tokio::test]
    async fn backup_is_compared_with_the_main() {
        let ctx = Ctx::simple(Duration::from_secs(2));
        let main = fake("aa", "main", 0).await;
        let good = fake("aa", "backup", 2).await;
        let bad = fake("bb", "backup", 0).await;
        let main = format!("127.0.0.1:{main}");
        let mut p = ShowMasterProbe::new(Target::new("127.0.0.1"), good, &main);
        let r = p.run(&ctx).await;
        assert_eq!(r.outcome, Outcome::Ok, "{}", r.message);
        let r = p.run(&ctx).await;
        assert_eq!(r.outcome, Outcome::Degraded);
        assert_eq!(r.notes, vec!["2 new audio underruns"]);
        let mut p = ShowMasterProbe::new(Target::new("127.0.0.1"), bad, &main);
        let r = p.run(&ctx).await;
        assert_eq!(r.outcome, Outcome::Fail);
        assert!(r.message.contains("differs"), "{}", r.message);
        // The main is gone: said, not hidden.
        let mut p = ShowMasterProbe::new(Target::new("127.0.0.1"), good, "127.0.0.1:1");
        let r = p.run(&ctx).await;
        assert_eq!(r.outcome, Outcome::Degraded);
        assert!(r.message.contains("cannot compare"), "{}", r.message);
    }
}
