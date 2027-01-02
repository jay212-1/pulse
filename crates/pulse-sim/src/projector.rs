//! A simulated projector: PJLink class 1, one connection at a time, as many
//! real ones have it.

use crate::Fault;
use pulse_core::pjlink::{login, Greeting};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const RANDOM: &str = "498e4a67";

#[derive(Clone, Copy, PartialEq)]
enum State {
    Standby,
    On,
    Cooling(Instant),
    Warming(Instant),
}

pub(crate) struct Projector {
    password: String,
    warm: Duration,
    cool: Duration,
    inputs: Vec<String>,
    input: String,
    muted: bool,
    state: State,
}

impl Projector {
    pub(crate) fn new(
        password: String,
        warm: Duration,
        cool: Duration,
        inputs: Vec<String>,
    ) -> Self {
        Projector {
            password,
            warm,
            cool,
            input: inputs.first().cloned().unwrap_or_default(),
            inputs,
            muted: false,
            state: State::On,
        }
    }

    fn now(&mut self) -> State {
        self.state = match self.state {
            State::Warming(t) if t.elapsed() >= self.warm => State::On,
            State::Cooling(t) if t.elapsed() >= self.cool => State::Standby,
            s => s,
        };
        self.state
    }

    /// The value after "=".
    fn answer(&mut self, what: &str, v: &str) -> String {
        let state = self.now();
        let on = state == State::On;
        let said = match (what, v) {
            ("POWR", "?") => match state {
                State::Standby => "0",
                State::On => "1",
                State::Cooling(_) => "2",
                State::Warming(_) => "3",
            },
            ("POWR", "0" | "1") if matches!(state, State::Cooling(_) | State::Warming(_)) => "ERR3",
            ("POWR", "1") => {
                if !on {
                    self.state = State::Warming(Instant::now());
                }
                "OK"
            }
            ("POWR", "0") => {
                if on {
                    self.state = State::Cooling(Instant::now());
                }
                "OK"
            }
            ("ERST", "?") => "000000",
            ("LAMP", "?") => return format!("1204 {}", u8::from(on)),
            ("NAME", "?") => "Simulated",
            ("INST", "?") => return self.inputs.join(" "),
            ("INPT" | "AVMT", _) if !on => "ERR3",
            ("INPT", "?") => &self.input,
            ("INPT", i) if self.inputs.iter().any(|x| x == i) => {
                self.input = i.into();
                "OK"
            }
            ("AVMT", "?") => {
                if self.muted {
                    "31"
                } else {
                    "30"
                }
            }
            ("AVMT", "30" | "31") => {
                self.muted = v == "31";
                "OK"
            }
            ("INPT" | "AVMT" | "POWR", _) => "ERR2",
            _ => "ERR1",
        };
        said.to_string()
    }

    async fn talk(&mut self, mut s: TcpStream, fault: &Fault) -> std::io::Result<()> {
        let g = if self.password.is_empty() {
            s.write_all(b"PJLINK 0\r").await?;
            Greeting::Open
        } else {
            s.write_all(format!("PJLINK 1 {RANDOM}\r").as_bytes())
                .await?;
            Greeting::Password(RANDOM.into())
        };
        let mut want = login(&g, &self.password);
        while let Some(l) = line(&mut s).await? {
            let Some(q) = l.strip_prefix(want.as_str()) else {
                return s.write_all(b"PJLINK ERRA\r").await;
            };
            want.clear();
            let Some((what, v)) = q.strip_prefix("%1").and_then(|q| q.split_once(' ')) else {
                return Ok(());
            };
            if v != "?" {
                fault.commands.fetch_add(1, Ordering::Relaxed);
            }
            let a = self.answer(what, v);
            s.write_all(format!("%1{what}={a}\r").as_bytes()).await?;
        }
        Ok(())
    }
}

async fn line(s: &mut TcpStream) -> std::io::Result<Option<String>> {
    let mut out = Vec::new();
    while out.len() < 200 {
        match s.read_u8().await {
            Ok(b'\r') => return Ok(Some(String::from_utf8_lossy(&out).into())),
            Ok(b) => out.push(b),
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// Down: it takes no connection (as if its standby left the network).
pub(crate) async fn serve(l: TcpListener, mut p: Projector, fault: Arc<Fault>) {
    loop {
        let Ok((s, _)) = l.accept().await else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        if fault.down.load(Ordering::Relaxed) {
            continue;
        }
        // Somebody who says nothing must not block it for ever.
        let _ = tokio::time::timeout(Duration::from_secs(5), p.talk(s, &fault)).await;
    }
}
