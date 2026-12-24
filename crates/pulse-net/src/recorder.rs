//! Writes the recording of the show ([`pulse_core::recording`]) to a file.
//! A thread of its own does the writing: a slow or full disk never holds up
//! the checks. The file appears after a minute, so just looking into a
//! profile leaves nothing behind.

use pulse_core::events::Event;
use pulse_core::model::{Id, Profile};
use pulse_core::recording::{Recorder, EXTENSION};
use pulse_core::status::{Engine, Ms, Overview};
use pulse_core::ProbeResult;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// A recording shorter than this is not kept.
pub const KEEP_AFTER_MS: Ms = 60_000;
/// Recordings kept in a folder; the oldest go first.
pub const KEPT: usize = 100;
/// A recording stops growing here (about three days of a large venue).
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Where to record to.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub dir: PathBuf,
    /// The file name without its extension.
    pub name: String,
    /// The file appears after so long ([`KEEP_AFTER_MS`]; tests: sooner).
    pub after: Ms,
}

/// What the window shows about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub path: Option<PathBuf>,
    pub error: Option<String>,
}

pub(crate) struct Running {
    rec: Recorder,
    tx: Option<mpsc::Sender<Vec<String>>>,
    writer: Option<std::thread::JoinHandle<()>>,
    /// Lines from before the file exists.
    held: Option<Vec<String>>,
    started: Ms,
    after: Ms,
}

impl Running {
    pub(crate) fn start(
        target: Target,
        p: &Profile,
        now: Ms,
        report: impl Fn(Result<PathBuf, String>) + Send + 'static,
    ) -> (Running, State) {
        let path = free_path(&target.dir, &target.name);
        let (tx, rx) = mpsc::channel::<Vec<String>>();
        let (dir, name) = (target.dir.clone(), target.name.clone());
        let writer = std::thread::Builder::new()
            .name("pulse-recorder".into())
            .spawn(move || {
                if let Err(e) = write(&dir, &name, &rx, |p| report(Ok(p))) {
                    report(Err(format!("The show is not recorded: {e}")));
                }
            });
        let error = writer.as_ref().err().map(|e| e.to_string());
        (
            Running {
                rec: Recorder::new(p, env!("CARGO_PKG_VERSION"), now),
                tx: Some(tx),
                writer: writer.ok(),
                held: Some(Vec::new()),
                started: now,
                after: target.after,
            },
            State {
                path: Some(path),
                error,
            },
        )
    }

    pub(crate) fn inventory(&mut self, p: &Profile) {
        self.rec.inventory(p);
    }
    pub(crate) fn result(&mut self, check: Id, r: &ProbeResult) {
        self.rec.result(check, r);
    }
    pub(crate) fn events(&mut self, es: &[Event]) {
        es.iter().for_each(|e| self.rec.event(e));
    }
    pub(crate) fn tick(&mut self, engine: &Engine, o: &Overview, now: Ms) {
        self.rec.status(engine, o, now);
        let mut lines = self.rec.take(now);
        if let Some(held) = &mut self.held {
            held.append(&mut lines);
            // The clock may have been set back.
            self.started = self.started.min(now);
            if now < self.started + self.after {
                return;
            }
            lines = self.held.take().unwrap_or_default();
        }
        self.send(lines);
    }

    fn send(&self, lines: Vec<String>) {
        if let (false, Some(tx)) = (lines.is_empty(), &self.tx) {
            let _ = tx.send(lines);
        }
    }
}

impl Drop for Running {
    /// The last lines go out; waits for the disk, on the monitor's thread.
    fn drop(&mut self) {
        let lines = self.rec.finish(crate::monitor::now_ms());
        if self.held.is_none() {
            self.send(lines);
        }
        self.tx = None;
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

/// `name`, or `name 2` ... if there is one already.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let path = |n: &str| dir.join(format!("{n}.{EXTENSION}"));
    let mut p = path(name);
    let mut i = 2;
    while p.exists() && i < 1000 {
        p = path(&format!("{name} {i}"));
        i += 1;
    }
    p
}

/// The file, new for sure: another Pulse may have taken the name by now.
fn create(dir: &Path, name: &str) -> std::io::Result<(std::fs::File, PathBuf)> {
    let mut tries = 0;
    loop {
        let path = free_path(dir, name);
        match std::fs::File::create_new(&path) {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 100 => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

fn write(
    dir: &Path,
    name: &str,
    rx: &mpsc::Receiver<Vec<String>>,
    created: impl Fn(PathBuf),
) -> std::io::Result<()> {
    let mut file: Option<std::fs::File> = None;
    let mut size = 0u64;
    while let Ok(lines) = rx.recv() {
        let f = match &mut file {
            Some(f) => f,
            None => {
                std::fs::create_dir_all(dir)?;
                tidy(dir);
                let (f, path) = create(dir, name)?;
                created(path);
                file.insert(f)
            }
        };
        let mut text = lines.join("\n");
        text.push('\n');
        size += text.len() as u64;
        if size > MAX_BYTES {
            return Err(std::io::Error::other("the recording is full (64 MB)"));
        }
        f.write_all(text.as_bytes())?;
    }
    Ok(())
}

/// The recordings in a folder, newest first.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == EXTENSION))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|(_, p)| p).collect()
}

/// Room for one more recording.
fn tidy(dir: &Path) {
    for old in list(dir).into_iter().skip(KEPT - 1) {
        let _ = std::fs::remove_file(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_recordings_are_tidied_up_and_names_stay_free() {
        let dir = std::env::temp_dir().join(format!("pulse-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..KEPT + 3 {
            std::fs::write(dir.join(format!("{i}.{EXTENSION}")), "x").unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        tidy(&dir);
        assert_eq!(list(&dir).len(), KEPT - 1);
        assert!(dir.join("notes.txt").exists());
        std::fs::write(dir.join(format!("Show.{EXTENSION}")), "x").unwrap();
        assert!(free_path(&dir, "Show").ends_with(format!("Show 2.{EXTENSION}")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_recording_never_overwrites_another() {
        let dir = std::env::temp_dir().join(format!("pulse-rec2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Profile::default();
        let t = Target {
            dir: dir.clone(),
            name: "Show".into(),
            after: 0,
        };
        // Two Pulses with the same profile start in the same minute; the
        // files appear only later.
        let e = Engine::new(&p, 0);
        let start = || Running::start(t.clone(), &p, 1000, |_| {}).0;
        let (mut a, mut b) = (start(), start());
        a.tick(&e, &e.overview(&p), 2000);
        b.tick(&e, &e.overview(&p), 2000);
        drop(a);
        drop(b);
        let files = list(&dir);
        assert_eq!(files.len(), 2, "{files:?}");
        for f in files {
            let text = std::fs::read_to_string(f).unwrap();
            assert!(
                pulse_core::recording::Recording::read(&text)
                    .unwrap()
                    .complete
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
