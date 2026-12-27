//! Backups of unsaved work, for when the app or computer stops unexpectedly.
//!
//! Each running app owns a slot: a locked file plus the backup next to it. The
//! system drops the lock when the app ends, however it ends, so a backup whose
//! lock is free was left behind by a crash.

use pixel_core::Document;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(15);

pub struct Slot {
    base: PathBuf,
    /// Held open to keep the lock.
    _lock: File,
}

impl Slot {
    fn create(folder: &Path) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        for n in 0..1000 {
            let base = folder.join(format!("{}-{n}", std::process::id()));
            if let Ok(file) = File::create_new(base.with_extension("lock")) {
                file.try_lock()?;
                return Ok(Slot { base, _lock: file });
            }
        }
        Err(io::Error::other("no free backup slot"))
    }

    pub fn artwork(&self) -> PathBuf {
        self.base.with_extension(pixel_io::EXTENSION)
    }

    fn name_file(&self) -> PathBuf {
        self.base.with_extension("name")
    }

    /// The name the artwork had.
    pub fn name(&self) -> String {
        fs::read_to_string(self.name_file()).unwrap_or_else(|_| "Untitled".into())
    }

    fn write(&self, doc: &Document, name: &str) -> pixel_io::Result<()> {
        fs::write(self.name_file(), name)?;
        pixel_io::save_project(doc, &self.artwork())
    }

    fn clear(&self) {
        let _ = fs::remove_file(self.artwork());
        let _ = fs::remove_file(self.name_file());
    }

    pub fn remove(self) {
        self.clear();
        let lock = self.base.with_extension("lock");
        drop(self); // Windows cannot delete a file that is open.
        let _ = fs::remove_file(lock);
    }
}

enum Message {
    Write(Box<Document>, String),
    Clear,
    Adopt(Slot),
    Finish,
}

pub struct Recovery {
    worker: Option<(Sender<Message>, JoinHandle<()>)>,
    problems: Receiver<String>,
    /// Backups left by earlier sessions.
    pub found: Vec<Slot>,
    /// Revision in the backup, if there is one.
    written: Option<u64>,
    last: Option<Instant>,
}

impl Recovery {
    pub fn start(folder: &Path) -> Self {
        let found = leftovers(folder);
        let (report, problems) = channel();
        let worker = match Slot::create(folder) {
            Ok(slot) => {
                let (tx, rx) = channel();
                Some((tx, std::thread::spawn(move || work(slot, rx, report))))
            }
            Err(e) => {
                let _ = report.send(e.to_string());
                None
            }
        };
        Recovery { worker, problems, found, written: None, last: None }
    }

    fn send(&self, message: Message) {
        if let Some((tx, _)) = &self.worker {
            let _ = tx.send(message);
        }
    }

    /// Called every frame with unsaved work. Returns when to call again.
    pub fn keep(&mut self, doc: &Document, revision: u64, name: &str) -> Option<Duration> {
        if self.written == Some(revision) {
            return None;
        }
        let waited = self.last.get_or_insert_with(Instant::now).elapsed();
        if waited < INTERVAL {
            return Some(INTERVAL - waited);
        }
        self.write_now(doc, revision, name);
        None
    }

    pub fn write_now(&mut self, doc: &Document, revision: u64, name: &str) {
        self.send(Message::Write(Box::new(doc.clone()), name.to_owned()));
        self.written = Some(revision);
        self.last = Some(Instant::now());
    }

    /// The work is saved or was given up on purpose.
    pub fn clear(&mut self) {
        if self.written.take().is_some() {
            self.send(Message::Clear);
        }
        self.last = None;
    }

    /// Carries on with a found backup, which stays on disk until the work is saved.
    pub fn adopt(&mut self, slot: Slot, revision: u64) {
        self.send(Message::Adopt(slot));
        self.written = Some(revision);
    }

    pub fn problem(&self) -> Option<String> {
        self.problems.try_recv().ok()
    }

    /// Ends normally: nothing to recover. Not done on drop, because a panic
    /// also drops, and then the backup is needed.
    pub fn finish(&mut self) {
        if let Some((tx, thread)) = self.worker.take() {
            let _ = tx.send(Message::Finish);
            let _ = thread.join();
        }
    }
}

fn work(mut slot: Slot, inbox: Receiver<Message>, report: Sender<String>) {
    let mut failing = false;
    for message in inbox {
        match message {
            Message::Write(doc, name) => {
                let result = slot.write(&doc, &name);
                if let Err(e) = &result
                    && !failing
                {
                    let _ = report.send(e.to_string());
                }
                failing = result.is_err();
            }
            Message::Clear => slot.clear(),
            Message::Adopt(other) => std::mem::replace(&mut slot, other).remove(),
            Message::Finish => return slot.remove(),
        }
    }
}

fn leftovers(folder: &Path) -> Vec<Slot> {
    let Ok(entries) = fs::read_dir(folder) else { return vec![] };
    let mut found = vec![];
    for path in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "lock")) {
        let Ok(file) = File::options().write(true).open(&path) else { continue };
        if file.try_lock().is_err() {
            continue; // Another window is still using it.
        }
        let slot = Slot { base: path.with_extension(""), _lock: file };
        if slot.artwork().exists() { found.push(slot) } else { slot.remove() }
    }
    found.sort_by_key(|s| std::cmp::Reverse(fs::metadata(s.artwork()).and_then(|m| m.modified()).ok()));
    found
}
