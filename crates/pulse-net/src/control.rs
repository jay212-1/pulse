//! What the user told Pulse to do to devices ([`pulse_core::control`]):
//! starts it, follows it until the device shows it, and says both in the
//! event log. Only [`crate::Monitor::act`] gets here, and only a click
//! calls that: no check, timer or remote page does.

use crate::interfaces::Nic;
use crate::monitor::Shared;
use crate::pjlink::{self, Projector, Told};
use crate::wake;
use pulse_core::control::{Act, Action, Stage};
use pulse_core::events::{Event, EventKind};
use pulse_core::model::{CheckKind, Device, Id};
use pulse_core::pjlink::Command;
use pulse_core::status::Ms;
use pulse_core::wol::Mac;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// What came of sending it.
pub(crate) struct Sent {
    device: Id,
    /// Which action: the time it began.
    at: Ms,
    result: Result<Told, String>,
}

impl Sent {
    pub(crate) fn device(&self) -> Id {
        self.device
    }
}

/// A command that waits for the projector's check to finish: many
/// projectors take one connection at a time.
struct Queued {
    device: Id,
    at: Ms,
    command: Command,
}

pub(crate) struct Controls {
    tx: mpsc::UnboundedSender<Sent>,
    /// Packets sent (added to the load).
    sent: Arc<AtomicU64>,
    queue: Vec<Queued>,
}

fn event(d: &Device, a: &Action, now: Ms) -> Event {
    Event::new(now, d, EventKind::Action, &a.event())
}

impl Controls {
    pub(crate) fn new(sent: Arc<AtomicU64>) -> (Self, mpsc::UnboundedReceiver<Sent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Controls {
                tx,
                sent,
                queue: Vec::new(),
            },
            rx,
        )
    }

    /// Do `act` to each of `devices` (not to one that is still being told).
    pub(crate) fn start(
        &mut self,
        s: &mut Shared,
        devices: &[Id],
        act: &Act,
        nics: &[Nic],
        now: Ms,
    ) -> Vec<Event> {
        let mut out = Vec::new();
        for (i, id) in devices.iter().enumerate() {
            let Some(d) = s.profile.device(*id) else {
                continue;
            };
            if s.actions.get(id).is_some_and(|a| a.stage == Stage::Sending) {
                continue;
            }
            let mut a = Action::new(act.clone(), now);
            let begun = match act {
                Act::Wake => self.wake(d, nics, now, i as u64),
                Act::Projector(_) if d.projector().is_none() => {
                    Err("the device has no PJLink check, or it is switched off".into())
                }
                Act::Projector(c) => {
                    self.queue.push(Queued {
                        device: *id,
                        at: now,
                        command: c.clone(),
                    });
                    Ok(())
                }
            };
            if let Err(e) = begun {
                (a.stage, a.text) = (Stage::Failed, e);
                out.push(event(d, &a, now));
            }
            s.actions.insert(*id, a);
        }
        out
    }

    fn wake(&self, d: &Device, nics: &[Nic], at: Ms, place: u64) -> Result<(), String> {
        let mac = Mac::parse(&d.mac).ok_or("the device has no valid MAC address")?;
        let ways = wake::ways(d, nics)?;
        let (tx, sent, device) = (self.tx.clone(), self.sent.clone(), d.id);
        tokio::spawn(async move {
            // Many at once: not in one burst.
            tokio::time::sleep(Duration::from_millis(40 * place)).await;
            let result = wake::send(mac, &ways).await.map(|(names, n)| {
                sent.fetch_add(n, Ordering::Relaxed);
                Told {
                    text: format!("magic packet for {mac} sent ({})", names.join(", ")),
                    reached: false,
                }
            });
            let _ = tx.send(Sent { device, at, result });
        });
        Ok(())
    }

    /// Sends the commands whose projector is free: `ready` says by which of
    /// this computer's addresses, or `None` while its check still runs.
    /// Returns the devices being told now.
    pub(crate) fn send(
        &mut self,
        s: &mut Shared,
        ready: impl Fn(Id) -> Option<Result<Option<Ipv4Addr>, String>>,
    ) -> Vec<Id> {
        let mut told = Vec::new();
        for q in std::mem::take(&mut self.queue) {
            let to = s.profile.device(q.device).and_then(|d| {
                let c = d.projector()?;
                let CheckKind::PjLink { password, port, .. } = &c.kind else {
                    return None;
                };
                let port = port.unwrap_or(pulse_core::pjlink::PORT);
                Some((c.id, d.address.clone(), port, password.clone()))
            });
            let source = match &to {
                Some((check, ..)) => ready(*check),
                None => Some(Err("the device has no PJLink check any more".into())),
            };
            let Some(source) = source else {
                self.queue.push(q);
                continue;
            };
            let to = source.and_then(|source| {
                let (_, address, port, password) = to.ok_or("no PJLink check")?;
                Ok(Projector {
                    address,
                    port,
                    password,
                    source,
                })
            });
            told.push(q.device);
            self.sent.fetch_add(6, Ordering::Relaxed);
            let tx = self.tx.clone();
            tokio::spawn(async move {
                let task = tokio::spawn(async move { pjlink::tell(&to?, &q.command).await });
                let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
                let _ = tx.send(Sent {
                    device: q.device,
                    at: q.at,
                    result,
                });
            });
        }
        told
    }

    /// It was sent, or not: now the device has to show it.
    pub(crate) fn sent(&mut self, s: &mut Shared, got: Sent, now: Ms) -> Vec<Event> {
        let Shared {
            profile,
            engine,
            actions,
            ..
        } = s;
        let (Some(a), Some(d)) = (actions.get_mut(&got.device), profile.device(got.device)) else {
            return Vec::new();
        };
        if a.at != got.at || a.stage != Stage::Sending {
            return Vec::new();
        }
        let mut switched = None;
        match got.result {
            Ok(told) => {
                a.stage = match a.act.takes() {
                    Some(ms) if !told.reached => Stage::Waiting { until: now + ms },
                    _ => Stage::Done,
                };
                a.text = told.text;
                if let Act::Projector(Command::Power(on)) = &a.act {
                    switched = Some(*on);
                }
            }
            Err(e) => (a.stage, a.text) = (Stage::Failed, e),
        }
        let mut out = vec![event(d, a, now)];
        if let Some(on) = switched {
            out.extend(engine.switched(profile, d.id, on, now));
        }
        out
    }

    /// Time passes: what has shown by now, or will not.
    pub(crate) fn follow(&mut self, s: &mut Shared, now: Ms) -> Vec<Event> {
        let Shared {
            profile,
            engine,
            actions,
            ..
        } = s;
        actions.retain(|id, _| profile.device(*id).is_some());
        let mut out = Vec::new();
        for (id, a) in actions.iter_mut() {
            if let (Some(d), Some(st)) = (profile.device(*id), engine.device(*id)) {
                if a.follow(d, st, now) {
                    out.push(event(d, a, now));
                }
            }
        }
        out
    }
}
