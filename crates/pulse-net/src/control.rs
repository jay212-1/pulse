//! What the user told Pulse to do to devices ([`pulse_core::control`]):
//! starts it, follows it until the device shows it, and says both in the
//! event log. Only [`crate::Monitor::act`] gets here, and only a click
//! calls that: no check, timer or remote page does.

use crate::interfaces::Nic;
use crate::monitor::Shared;
use crate::wake;
use pulse_core::control::{Act, Action, Stage, WAKE_MS};
use pulse_core::events::{Event, EventKind};
use pulse_core::model::{Device, Id};
use pulse_core::status::Ms;
use pulse_core::wol::Mac;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// What came of sending it.
pub(crate) struct Sent {
    device: Id,
    /// Which action: the time it began.
    at: Ms,
    result: Result<String, String>,
}

pub(crate) struct Controls {
    tx: mpsc::UnboundedSender<Sent>,
    /// Packets sent (added to the load).
    sent: Arc<AtomicU64>,
}

fn event(d: &Device, a: &Action, now: Ms) -> Event {
    Event::new(now, d, EventKind::Action, &a.event())
}

impl Controls {
    pub(crate) fn new(sent: Arc<AtomicU64>) -> (Self, mpsc::UnboundedReceiver<Sent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Controls { tx, sent }, rx)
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
                format!("magic packet for {mac} sent ({})", names.join(", "))
            });
            let _ = tx.send(Sent { device, at, result });
        });
        Ok(())
    }

    /// It was sent, or not: now the device has to show it.
    pub(crate) fn sent(&mut self, s: &mut Shared, got: Sent, now: Ms) -> Option<Event> {
        let a = s.actions.get_mut(&got.device)?;
        if a.at != got.at || a.stage != Stage::Sending {
            return None;
        }
        match got.result {
            Ok(text) => {
                a.stage = Stage::Waiting {
                    until: now + WAKE_MS,
                };
                a.text = text;
            }
            Err(e) => (a.stage, a.text) = (Stage::Failed, e),
        }
        Some(event(s.profile.device(got.device)?, a, now))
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
