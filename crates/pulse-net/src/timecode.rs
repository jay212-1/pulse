//! Timecode in: MIDI timecode from an RTP-MIDI session (Pulse joins the
//! session at the device's address and only listens), or LTC on an audio
//! input of this computer. One thread per input a check wants; each frame
//! goes to the input's [`Watch`] in the shared findings.

use crate::found::{lock, Found};
use crate::probe::{unknown, BoxFut, Ctx, Probe};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use pulse_core::model::{CheckKind, Profile};
use pulse_core::probe::{Depth, Metric, Outcome, ProbeResult};
use pulse_core::status::Ms;
use pulse_core::timecode::{Heard, Source, Watch, RTP_PORT};
use sm_timecode::mtc_in::mtc_rate_of;
use sm_timecode::{FrameRate, LtcDecoder, MtcEvent, MtcReceiver};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One input; checks with the same one share it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Mtc(String, u16),
    Ltc(String, u16),
}

impl Key {
    pub fn new(address: &str, source: &Source) -> Key {
        match source {
            Source::Mtc { port } => Key::Mtc(address.trim().to_string(), port.unwrap_or(RTP_PORT)),
            Source::Ltc { input, channel } => Key::Ltc(input.clone(), *channel),
        }
    }
}

/// What an input is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Starting,
    /// Connected to this session, or listening on this audio input.
    Open(String),
    /// The device refused, does not answer, or the connection is gone.
    Lost(String),
    /// This computer cannot listen (no audio input, no permission).
    Blocked(String),
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub state: State,
    pub watch: Watch,
    /// The clock of `watch`.
    pub clock: Clock,
}

pub type Inputs = BTreeMap<Key, Input>;

/// The inputs the enabled checks of `p` want.
pub(crate) fn wanted(p: &Profile) -> BTreeSet<Key> {
    p.devices
        .iter()
        .filter(|d| d.enabled)
        .flat_map(|d| d.checks.iter().filter(|c| c.enabled).map(move |c| (d, c)))
        .filter_map(|(d, c)| match &c.kind {
            CheckKind::Timecode { source, .. } => Some(Key::new(&d.address, source)),
            _ => None,
        })
        .collect()
}

/// The running input threads.
#[derive(Default)]
pub(crate) struct Threads(BTreeMap<Key, Arc<AtomicBool>>);

impl Threads {
    pub(crate) fn apply(&mut self, want: &BTreeSet<Key>, found: &Arc<Mutex<Found>>) {
        self.0.retain(|k, stop| {
            let keep = want.contains(k);
            if !keep {
                stop.store(true, Ordering::Relaxed);
                lock(found).timecode.remove(k);
            }
            keep
        });
        for k in want {
            if self.0.contains_key(k) {
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            lock(found).timecode.insert(k.clone(), Input::default());
            let (key, f, st) = (k.clone(), found.clone(), stop.clone());
            let started = std::thread::Builder::new()
                .name("pulse-timecode".into())
                .spawn(move || listen(&key, &f, &st));
            if let Err(e) = started {
                set(found, k, State::Blocked(e.to_string()));
            }
            self.0.insert(k.clone(), stop);
        }
    }
}

impl Drop for Threads {
    fn drop(&mut self) {
        for stop in self.0.values() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

fn set(found: &Mutex<Found>, key: &Key, state: State) {
    if let Some(i) = lock(found).timecode.get_mut(key) {
        i.state = state;
    }
}

/// Sleep, but wake up soon when told to stop. False: stop.
fn pause(stop: &AtomicBool, time: Duration) -> bool {
    let end = Instant::now() + time;
    while Instant::now() < end {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !stop.load(Ordering::Relaxed)
}

fn listen(key: &Key, found: &Arc<Mutex<Found>>, stop: &AtomicBool) {
    loop {
        let end = match key {
            Key::Mtc(address, port) => mtc(key, address, *port, found, stop),
            Key::Ltc(input, channel) => {
                ltc(key, input, usize::from(*channel), found, stop).map_err(State::Blocked)
            }
        };
        if let Err(state) = end {
            set(found, key, state);
        }
        // Not there (yet): try again now and then.
        if !pause(stop, Duration::from_secs(5)) {
            return;
        }
    }
}

/// Instants as unix ms, without the jumps of a clock being set.
#[derive(Clone, Copy, Debug)]
pub struct Clock(Instant, f64);

impl Default for Clock {
    fn default() -> Self {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        Clock(Instant::now(), unix)
    }
}

impl Clock {
    /// The clock of an input (each has one, its probe uses it, too).
    fn of(found: &Mutex<Found>, key: &Key) -> Clock {
        let f = lock(found);
        f.timecode.get(key).map(|i| i.clock).unwrap_or_default()
    }
    pub fn now(&self) -> f64 {
        self.1 + self.0.elapsed().as_secs_f64() * 1000.0
    }
}

fn mtc(
    key: &Key,
    address: &str,
    port: u16,
    found: &Arc<Mutex<Found>>,
    stop: &AtomicBool,
) -> Result<(), State> {
    if address.is_empty() {
        return Err(State::Blocked("no address set".into()));
    }
    let to: SocketAddr = (address, port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.find(SocketAddr::is_ipv4))
        .ok_or_else(|| State::Lost(format!("cannot resolve {address}")))?;
    let mut c = sm_rtpmidi::SessionConfig::new("Pulse");
    c.port = 0;
    let session = sm_rtpmidi::Session::start(c)
        .map_err(|e| State::Blocked(format!("cannot open an RTP-MIDI session: {e}")))?;
    let clock = Clock::of(found, key);
    let mut rx = MtcReceiver::new();
    let (f, k) = (found.clone(), key.clone());
    session.set_receiver(Box::new(move |bytes| {
        // The receiver counts in µs.
        let (timecode, code, at, full) = match rx.push(bytes, (clock.now() * 1000.0) as u64) {
            Some(MtcEvent::Frame {
                timecode,
                rate_code,
                at,
            }) => (timecode, rate_code, at, false),
            Some(MtcEvent::FullFrame {
                timecode,
                rate_code,
                at,
            }) => (timecode, rate_code, at, true),
            None => return,
        };
        if let Some(i) = lock(&f).timecode.get_mut(&k) {
            i.watch.heard(Heard {
                tc: timecode,
                rate: Some(mtc_rate_of(code)),
                drop_frame: code & 3 == 2,
                at: at as f64 / 1000.0,
                full,
            });
        }
    }));
    session
        .connect(to)
        .map_err(|e| State::Lost(format!("RTP-MIDI: {e}")))?;
    // The session invites again by itself when the connection is lost.
    while pause(stop, Duration::from_millis(250)) {
        let state = match session.peers().into_iter().find(|p| p.addr == to) {
            Some(p) if p.state == sm_rtpmidi::PeerState::Connected => State::Open(p.name),
            Some(p) if p.state == sm_rtpmidi::PeerState::Failed => State::Lost(format!(
                "no RTP-MIDI connection to {to} (is the session on?)"
            )),
            Some(_) => continue,
            None => return Ok(()),
        };
        set(found, key, state);
    }
    Ok(())
}

fn ltc(
    key: &Key,
    input: &str,
    channel: usize,
    found: &Arc<Mutex<Found>>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let host = cpal::default_host();
    let device = if input.is_empty() {
        host.default_input_device()
    } else {
        host.input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().is_ok_and(|n| n == input))
    }
    .ok_or_else(|| match input {
        "" => "this computer has no audio input".to_string(),
        n => format!("the audio input \"{n}\" is not connected"),
    })?;
    let name = device.name().unwrap_or_default();
    let conf = device
        .default_input_config()
        .map_err(|e| format!("{name}: {e}"))?;
    let channels = usize::from(conf.channels()).max(1);
    if channel >= channels {
        return Err(format!("{name} has only {channels} input channels"));
    }
    let rate = conf.sample_rate().0;
    let broken = Arc::new(AtomicBool::new(false));
    let (b, n) = (broken.clone(), name.clone());
    let failed = move |e: cpal::StreamError| {
        tracing::warn!("LTC on {n}: {e}");
        b.store(true, Ordering::Relaxed);
    };
    // The audio thread only hands the samples over; they are read below.
    let (tx, rx) = std::sync::mpsc::sync_channel::<(Instant, Vec<f32>)>(64);
    macro_rules! stream {
        ($t:ty, $to:expr) => {
            device.build_input_stream(
                &conf.config(),
                move |x: &[$t], _: &_| {
                    let mono = x.iter().skip(channel).step_by(channels).map($to).collect();
                    let _ = tx.try_send((Instant::now(), mono));
                },
                failed,
                None,
            )
        };
    }
    let stream = match conf.sample_format() {
        cpal::SampleFormat::F32 => stream!(f32, |s| *s),
        cpal::SampleFormat::I16 => stream!(i16, |s| f32::from(*s) / 32_768.0),
        cpal::SampleFormat::I32 => stream!(i32, |s| *s as f32 / 2_147_483_648.0),
        f => return Err(format!("{name}: sample format {f} is not supported")),
    }
    .map_err(|e| format!("{name}: {e}"))?;
    stream.play().map_err(|e| format!("{name}: {e}"))?;
    set(
        found,
        key,
        State::Open(format!("{name}, input {}", channel + 1)),
    );
    let clock = Clock::of(found, key);
    let mut decoder = LtcDecoder::new(rate);
    let (mut frames, mut pushed) = (Vec::new(), 0u64);
    while !stop.load(Ordering::Relaxed) && !broken.load(Ordering::Relaxed) {
        let (at, mono) = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(x) => x,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        pushed += mono.len() as u64;
        frames.clear();
        decoder.push(&mono, &mut frames);
        if frames.is_empty() {
            continue;
        }
        let now = clock.now() - at.elapsed().as_secs_f64() * 1000.0;
        if let Some(i) = lock(found).timecode.get_mut(key) {
            for f in frames.iter().filter(|f| !f.reverse) {
                let ago = pushed.saturating_sub(f.end_sample) as f64 * 1000.0 / f64::from(rate);
                i.watch.heard(Heard {
                    tc: f.timecode,
                    rate: None,
                    drop_frame: f.drop_frame,
                    // The frame's end; the same offset for every frame.
                    at: now - ago,
                    full: false,
                });
            }
        }
    }
    drop(stream);
    if broken.load(Ordering::Relaxed) {
        return Err(format!("{name}: the audio input stopped"));
    }
    Ok(())
}

/// This computer's audio inputs. Asking can take seconds: the list is read
/// on a thread, and what is known so far is returned at once.
pub fn audio_inputs() -> Vec<String> {
    static KNOWN: Mutex<(Vec<String>, Option<Instant>)> = Mutex::new((Vec::new(), None));
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if k.1.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
        k.1 = Some(Instant::now());
        let _ = std::thread::Builder::new()
            .name("pulse-audio-inputs".into())
            .spawn(|| {
                let names = cpal::default_host()
                    .input_devices()
                    .map(|d| d.filter_map(|d| d.name().ok()).collect())
                    .unwrap_or_default();
                KNOWN.lock().unwrap_or_else(|e| e.into_inner()).0 = names;
            });
    }
    k.0.clone()
}

pub(crate) struct TimecodeProbe {
    pub key: Key,
    pub rate: Option<FrameRate>,
    pub must_run: bool,
    /// Dropouts and jumps up to here are in the event log (by the input's
    /// clock; `None`: not run yet).
    pub told: Option<Ms>,
}

impl Probe for TimecodeProbe {
    fn cost(&self, _ctx: &Ctx) -> u32 {
        0
    }

    fn run<'a>(&'a mut self, ctx: &'a Ctx) -> BoxFut<'a, ProbeResult> {
        Box::pin(async move {
            let via = match &self.key {
                Key::Mtc(..) => "MTC over RTP-MIDI",
                Key::Ltc(..) => "LTC on an audio input",
            };
            let Some(i) = lock(&ctx.found).timecode.get(&self.key).cloned() else {
                return unknown(Depth::Data, "not listening", via);
            };
            // Not this computer's clock: that may be set, or stand still
            // while it sleeps.
            let now = i.clock.now() as Ms;
            let told = *self.told.get_or_insert(now);
            let from = match &i.state {
                State::Starting => return unknown(Depth::Data, "connecting", via),
                State::Blocked(e) => return unknown(Depth::Data, e.clone(), via),
                State::Lost(e) => {
                    let mut r = ProbeResult::new(Outcome::Fail, Depth::Data, e.clone());
                    r.via = via.into();
                    return r;
                }
                State::Open(n) => n,
            };
            let (o, msg) = i.watch.judge(self.rate, self.must_run, now);
            let mut r = ProbeResult::new(o, Depth::Data, msg);
            if i.watch.running(now) {
                if let Some(fps) = i.watch.measured_fps() {
                    r.metrics.push((Metric::Fps, fps));
                }
            }
            let (notes, newest) = i.watch.news(told);
            (r.notes, self.told) = (notes, Some(newest));
            r.via = via.into();
            r.raw = format!(
                "from \"{from}\", position {}, {} dropouts, {} jumps",
                i.watch.position().unwrap_or_else(|| "-".into()),
                i.watch.dropouts.len(),
                i.watch.jumps.len()
            );
            r
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_clock_that_was_set_does_not_stop_the_timecode() {
        let key = Key::Ltc(String::new(), 0);
        let ctx = Ctx::simple(Duration::from_secs(1));
        // This computer's clock was set by an hour since the input opened.
        let clock = Clock(
            Instant::now(),
            crate::monitor::now_ms() as f64 - 3_600_000.0,
        );
        let mut i = Input {
            state: State::Open("Line in".into()),
            watch: Watch::default(),
            clock,
        };
        for f in 0..100u64 {
            i.watch.heard(Heard {
                tc: sm_timecode::Timecode::from_frame_number(f, FrameRate::F25),
                rate: Some(FrameRate::F25),
                drop_frame: false,
                at: clock.now() - (100 - f) as f64 * 40.0,
                full: false,
            });
        }
        lock(&ctx.found).timecode.insert(key.clone(), i);
        let mut p = TimecodeProbe {
            key,
            rate: None,
            must_run: true,
            told: None,
        };
        let r = p.run(&ctx).await;
        assert_eq!(
            (r.outcome, r.message.as_str()),
            (Outcome::Ok, "runs, 25 fps")
        );
    }
}
