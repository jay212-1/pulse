//! The NDI Screen probe (one HTTP GET to the player), and sending it a
//! change when the user chooses one in the detail panel.

use crate::probe::{BoxFut, Ctx, Probe, Target};
use pulse_core::player::{judge, Change, Status, PROTOCOL, SET_PATH, STATUS_PATH};
use pulse_core::probe::{Depth, Metric, Outcome, ProbeResult};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct PlayerProbe {
    target: Target,
    port: u16,
}

impl PlayerProbe {
    pub(crate) fn new(target: Target, port: u16) -> Self {
        PlayerProbe { target, port }
    }
}

impl Probe for PlayerProbe {
    fn cost(&self, _ctx: &Ctx) -> u32 {
        3
    }

    fn run<'a>(&'a mut self, ctx: &'a Ctx) -> BoxFut<'a, ProbeResult> {
        Box::pin(async move {
            let via = format!("NDI Screen (TCP {})", self.port);
            let ip = match self.target.ip(ctx.timeout).await {
                Ok(ip) => ip,
                Err(e) => {
                    let mut r = ProbeResult::new(Outcome::Fail, Depth::Data, e);
                    r.via = via;
                    return r;
                }
            };
            let start = std::time::Instant::now();
            let got = crate::http::get(ip, self.port, STATUS_PATH, ctx.source, ctx.timeout).await;
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let mut r = match got {
                Ok((200, body)) => match serde_json::from_str::<Status>(&body) {
                    Ok(s) if s.player == "ndi-screen" => {
                        let (o, msg) = judge(&s);
                        let mut r = ProbeResult::new(o, Depth::Data, msg);
                        r.metrics.push((Metric::AnswerMs, ms));
                        if s.received_fps > 0.0 {
                            r.metrics.push((Metric::Fps, s.received_fps));
                        }
                        if s.protocol > PROTOCOL {
                            r.message.push_str(" (newer player: update Pulse)");
                        }
                        r.raw = body;
                        r
                    }
                    _ => ProbeResult::new(
                        Outcome::Fail,
                        Depth::Port,
                        format!("port {} answers, but not as NDI Screen", self.port),
                    ),
                },
                Ok((code, _)) => ProbeResult::new(
                    Outcome::Fail,
                    Depth::Port,
                    format!("port {} answers HTTP {code}, not NDI Screen", self.port),
                ),
                Err(e) if e.contains("refused") => ProbeResult::new(
                    Outcome::Fail,
                    Depth::Reachable,
                    "NDI Screen is not running (connection refused)",
                ),
                Err(e) => ProbeResult::new(Outcome::Fail, Depth::Port, format!("NDI Screen: {e}")),
            };
            r.via = via;
            r
        })
    }
}

/// Sends a change to the player at `address` (blocking: call it from a
/// thread of its own). Returns the player's new status.
pub fn send(
    address: &str,
    port: u16,
    change: &Change,
    timeout: Duration,
) -> Result<Status, String> {
    let host = address.trim();
    if host.is_empty() {
        return Err("the device has no address".into());
    }
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("{host}: {e}"))?
        .next()
        .ok_or_else(|| format!("{host}: no address"))?;
    let mut s = TcpStream::connect_timeout(&addr, timeout).map_err(|e| match e.kind() {
        std::io::ErrorKind::ConnectionRefused => "NDI Screen is not running there".to_string(),
        _ => format!("{addr}: {e}"),
    })?;
    let _ = s.set_read_timeout(Some(timeout));
    let _ = s.set_write_timeout(Some(timeout));
    let body = change.json();
    let req = format!(
        "POST {SET_PATH} HTTP/1.1\r\nHost: {addr}\r\nUser-Agent: Pulse\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    s.take(256 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    let (code, body) = crate::http::parse_response(&buf).ok_or("not an HTTP answer")?;
    if code != 200 {
        let why = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v["error"].as_str().map(String::from))
            .unwrap_or_else(|| format!("HTTP {code}"));
        return Err(why);
    }
    serde_json::from_str(&body).map_err(|e| format!("odd answer: {e}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::net::TcpListener;

    /// A fake player on loopback that answers one POST with its status.
    #[test]
    fn sends_a_change_and_reads_the_answer() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = c.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = r#"{"player":"ndi-screen","protocol":1,"source":"A (B)","output":true}"#;
            let ans = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            c.write_all(ans.as_bytes()).unwrap();
            req
        });
        let change = Change {
            source: Some("A (B)".into()),
            ..Change::default()
        };
        let st = send("127.0.0.1", port, &change, Duration::from_secs(2)).unwrap();
        assert_eq!(st.source, "A (B)");
        let req = t.join().unwrap();
        assert!(req.starts_with("POST /set HTTP/1.1"));
        assert!(req.ends_with(r#"{"source":"A (B)"}"#));
        assert!(send("", 1, &change, Duration::from_secs(1)).is_err());
    }
}
