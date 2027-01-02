//! Asks a projector over PJLink: one connection, a few questions, closed.
//! The probe only asks; [`tell`] sends one command, for a click of the user.

use crate::probe::{BoxFut, Ctx, Probe, Target};
use pulse_core::pjlink::{
    answer, before, greeting, judge, login, question, Before, Command, Greeting, Power, Reading,
    INPUTS, QUESTIONS,
};
use pulse_core::probe::{Depth, Metric, Outcome, ProbeResult};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};

/// Projectors may take their time over a command.
const COMMAND_WAIT: Duration = Duration::from_secs(5);

pub struct PjLinkProbe {
    target: Target,
    password: String,
    port: u16,
    must_be_on: bool,
    /// Its answer about its inputs, once it gave one.
    inputs: Option<String>,
}

/// One line, without its end; longer ones are no PJLink.
async fn line(s: &mut TcpStream, wait: Duration) -> Result<String, String> {
    let read = async {
        let mut out = Vec::new();
        while out.len() < 256 {
            match s.read_u8().await {
                Ok(b'\r') => return Ok(String::from_utf8_lossy(&out).to_string()),
                Ok(b) => out.push(b),
                Err(e) => return Err(format!("connection closed ({e})")),
            }
        }
        Err("answers, but not PJLink".to_string())
    };
    tokio::time::timeout(wait, read)
        .await
        .unwrap_or_else(|_| Err("no PJLink answer in time".into()))
}

impl PjLinkProbe {
    pub(crate) fn new(target: Target, password: &str, port: u16, must_be_on: bool) -> Self {
        PjLinkProbe {
            target,
            password: password.to_string(),
            port,
            must_be_on,
            inputs: None,
        }
    }

    /// The reading, what was answered, and how long the greeting took.
    async fn ask(&mut self, ctx: &Ctx) -> Result<(Reading, String, f64), (Depth, String)> {
        // Every answer may take its time, all together must end before the
        // monitor gives up on the check.
        let wait = Patience {
            each: ctx.timeout,
            until: Instant::now() + ctx.timeout + Duration::from_millis(1500),
        };
        let ip = self
            .target
            .ip(ctx.timeout)
            .await
            .map_err(|e| (Depth::Reachable, e))?;
        let to = SocketAddr::new(ip, self.port);
        let (mut s, mut before, ms) = open(to, ctx.source, &self.password, &wait).await?;
        let mut r = Reading::default();
        let mut raw = String::new();
        let inputs = self.inputs.is_none().then_some(INPUTS);
        for q in QUESTIONS.into_iter().chain(inputs) {
            let text = std::mem::take(&mut before) + &question(q);
            s.write_all(text.as_bytes())
                .await
                .map_err(|e| (Depth::Answers, e.to_string()))?;
            match line(&mut s, wait.left()).await {
                Ok(l) => {
                    r.take(&l).map_err(|e| (Depth::Answers, e))?;
                    if q != INPUTS {
                        raw.push_str(&l);
                        raw.push('\n');
                    } else if !r.inputs.is_empty() || l.contains("ERR1") {
                        // It has told them, or never will.
                        self.inputs = Some(l);
                    }
                }
                // Some leave out an answer they do not know.
                Err(_) if r.power.is_some() => break,
                Err(e) => return Err((Depth::Answers, e)),
            }
        }
        raw.push_str(self.inputs.as_deref().unwrap_or(""));
        Ok((r, raw.trim_end().to_string(), ms))
    }
}

/// How long to wait for an answer.
struct Patience {
    each: Duration,
    until: Instant,
}

impl Patience {
    fn left(&self) -> Duration {
        self.until
            .saturating_duration_since(Instant::now())
            .min(self.each)
    }
}

/// Connects and reads the greeting: the connection, what goes before the
/// first line, and how long it took (ms).
async fn open(
    to: SocketAddr,
    source: Option<Ipv4Addr>,
    password: &str,
    wait: &Patience,
) -> Result<(TcpStream, String, f64), (Depth, String)> {
    let start = Instant::now();
    let connect = async {
        match (to.ip(), source) {
            (IpAddr::V4(_), Some(src)) => {
                let s = TcpSocket::new_v4()?;
                s.bind(SocketAddr::new(IpAddr::V4(src), 0))?;
                s.connect(to).await
            }
            _ => TcpStream::connect(to).await,
        }
    };
    let mut s = match tokio::time::timeout(wait.left(), connect).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            return Err((Depth::Reachable, "PJLink: connection refused".into()))
        }
        Ok(Err(e)) => return Err((Depth::Reachable, format!("PJLink: {e}"))),
        Err(_) => return Err((Depth::Reachable, "PJLink: no answer in time".into())),
    };
    let first = line(&mut s, wait.left())
        .await
        .map_err(|e| (Depth::Port, e))?;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let g = greeting(&first).ok_or((Depth::Port, "answers, but not PJLink".to_string()))?;
    if matches!(g, Greeting::Password(_)) && password.is_empty() {
        return Err((
            Depth::Answers,
            "the projector wants its PJLink password".into(),
        ));
    }
    let before = login(&g, password);
    Ok((s, before, ms))
}

/// Where a command goes.
pub(crate) struct Projector {
    pub address: String,
    pub port: u16,
    pub password: String,
    pub source: Option<Ipv4Addr>,
}

/// What came of a command the projector did not refuse.
pub(crate) struct Told {
    pub text: String,
    /// It was so already: nothing to wait for.
    pub reached: bool,
}

/// Sends `command` once: asks first what the projector does right now, and
/// does not try again when it refuses.
pub(crate) async fn tell(to: &Projector, command: &Command) -> Result<Told, String> {
    let text = command.line().ok_or("this is no input of a projector")?;
    let wait = Patience {
        each: COMMAND_WAIT,
        until: Instant::now() + 2 * COMMAND_WAIT,
    };
    let ip = Target::new(&to.address).ip(COMMAND_WAIT).await?;
    let at = SocketAddr::new(ip, to.port);
    let (mut s, login, _) = open(at, to.source, &to.password, &wait)
        .await
        .map_err(|(_, e)| e)?;
    let first = login + &question("POWR");
    s.write_all(first.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut r = Reading::default();
    r.take(&line(&mut s, wait.left()).await?)?;
    match before(command, r.power) {
        Before::Send => {}
        Before::Fine(why) => {
            return Ok(Told {
                text: why.into(),
                reached: matches!(r.power, Some(Power::On | Power::Standby)),
            })
        }
        Before::No(why) => return Err(why.into()),
    }
    s.write_all(text.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let text = match (line(&mut s, COMMAND_WAIT).await, command) {
        (Ok(l), _) => {
            answer(&l)?;
            "the projector took the command".into()
        }
        // It may do it all the same: its state will show.
        (Err(_), Command::Power(_)) => "sent, but the projector did not confirm it".into(),
        (Err(e), _) => return Err(format!("sent, but not confirmed: {e}")),
    };
    Ok(Told {
        text,
        reached: false,
    })
}

impl Probe for PjLinkProbe {
    fn cost(&self, _ctx: &Ctx) -> u32 {
        3 + QUESTIONS.len() as u32 + u32::from(self.inputs.is_none())
    }

    fn run<'a>(&'a mut self, ctx: &'a Ctx) -> BoxFut<'a, ProbeResult> {
        Box::pin(async move {
            let mut r = match self.ask(ctx).await {
                Ok((reading, raw, ms)) => {
                    let (o, msg) = judge(&reading, self.must_be_on);
                    let mut r = ProbeResult::new(o, Depth::Data, msg);
                    r.metrics.push((Metric::AnswerMs, ms));
                    if let Some(h) = reading.lamps.iter().max() {
                        r.metrics.push((Metric::LampHours, f64::from(*h)));
                    }
                    r.raw = raw;
                    r
                }
                Err((depth, e)) => ProbeResult::new(Outcome::Fail, depth, e),
            };
            r.via = format!("PJLink (TCP {})", self.port);
            r
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A projector with a password that counts anything but questions.
    async fn projector(password: &'static str, power: char) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let g = if password.is_empty() {
                    Greeting::Open
                } else {
                    Greeting::Password("498e4a67".into())
                };
                let hello: &[u8] = match g {
                    Greeting::Open => b"PJLINK 0\r",
                    _ => b"PJLINK 1 498e4a67\r",
                };
                s.write_all(hello).await.unwrap();
                let mut want = login(&g, password);
                while let Ok(l) = line(&mut s, Duration::from_secs(2)).await {
                    let Some(q) = l.strip_prefix(want.as_str()) else {
                        s.write_all(b"PJLINK ERRA\r").await.unwrap();
                        break;
                    };
                    assert!(q.ends_with(" ?"), "only questions, not {q}");
                    let a = match &q[2..6] {
                        "POWR" => format!("%1POWR={power}\r"),
                        "ERST" => "%1ERST=000000\r".into(),
                        "LAMP" => "%1LAMP=321 1\r".into(),
                        "INPT" => "%1INPT=31\r".into(),
                        w => format!("%1{w}=ERR1\r"),
                    };
                    s.write_all(a.as_bytes()).await.unwrap();
                    want = String::new();
                }
            }
        });
        port
    }

    #[tokio::test]
    async fn asks_with_and_without_a_password() {
        let ctx = Ctx::simple(Duration::from_secs(1));
        let t = || Target::new("127.0.0.1");
        let open = projector("", '1').await;
        let r = PjLinkProbe::new(t(), "", open, true).run(&ctx).await;
        assert_eq!(r.outcome, Outcome::Ok, "{}", r.message);
        assert_eq!(r.message, "on, input Digital 1, lamp 321 h");
        assert_eq!(r.metric(Metric::LampHours), Some(321.0));
        let off = projector("secret", '0').await;
        let r = PjLinkProbe::new(t(), "secret", off, true).run(&ctx).await;
        assert_eq!(
            (r.outcome, r.message.as_str()),
            (Outcome::Fail, "in standby, lamp 321 h")
        );
        assert!(!r.raw.contains("secret"));
        let r = PjLinkProbe::new(t(), "wrong", off, true).run(&ctx).await;
        assert!(r.message.contains("refuses"), "{}", r.message);
        let r = PjLinkProbe::new(t(), "", off, true).run(&ctx).await;
        assert!(r.message.contains("wants its"), "{}", r.message);
        let r = PjLinkProbe::new(t(), "", 1, true).run(&ctx).await;
        assert!(r.message.contains("refused"), "{}", r.message);
    }

    /// Answers every question after `wait`.
    async fn slow(wait: Duration) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let _ = s.write_all(b"PJLINK 0\r").await;
                while let Ok(q) = line(&mut s, Duration::from_secs(9)).await {
                    tokio::time::sleep(wait).await;
                    let a = match &q[2..6] {
                        "POWR" => "%1POWR=1\r".to_string(),
                        w => format!("%1{w}=ERR3\r"),
                    };
                    if s.write_all(a.as_bytes()).await.is_err() {
                        break;
                    }
                }
            }
        });
        port
    }

    #[tokio::test]
    async fn a_slow_projector_is_judged_by_what_it_said_in_time() {
        let port = slow(Duration::from_millis(400)).await;
        let ctx = Ctx::simple(Duration::from_millis(500));
        let start = Instant::now();
        let r = PjLinkProbe::new(Target::new("127.0.0.1"), "", port, true)
            .run(&ctx)
            .await;
        assert_eq!((r.outcome, r.message.as_str()), (Outcome::Ok, "on"));
        // Well before the monitor gives up on the check (timeout + 2.2 s).
        assert!(
            start.elapsed() < Duration::from_millis(2200),
            "{:?}",
            start.elapsed()
        );
    }
}
