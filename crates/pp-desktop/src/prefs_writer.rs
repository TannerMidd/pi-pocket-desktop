//! Writes the local preferences on a background thread (X-98). A press that changes a
//! preference (a theme card, a toggle) only queues a snapshot: the UI thread never waits for
//! the disk. The writer keeps only the newest snapshot of a burst, so it writes in order.

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use pp_state::LocalPrefs;

enum Job {
    Save(Box<LocalPrefs>),
    Flush(Sender<()>),
}

/// A queue to one writer thread.
pub struct PrefsWriter {
    tx: Sender<Job>,
}

impl PrefsWriter {
    /// Starts the writer thread. `write` runs on that thread, once for each burst of saves.
    pub fn spawn(write: impl FnMut(&LocalPrefs) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("pp-prefs-writer".into())
            .spawn(move || run(rx, write))
            .expect("start the preferences writer thread");
        Self { tx }
    }

    /// Queues `prefs` and returns at once.
    pub fn save(&self, prefs: LocalPrefs) {
        let _ = self.tx.send(Job::Save(Box::new(prefs)));
    }

    /// Waits until every queued save is on disk, for at most `timeout`. Returns `true` when done.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (done_tx, done_rx) = mpsc::channel();
        if self.tx.send(Job::Flush(done_tx)).is_err() {
            return false;
        }
        done_rx.recv_timeout(timeout).is_ok()
    }
}

fn run(rx: Receiver<Job>, mut write: impl FnMut(&LocalPrefs)) {
    while let Ok(first) = rx.recv() {
        let mut latest = None;
        let mut flushes = Vec::new();
        let mut next = Some(first);
        while let Some(job) = next {
            match job {
                Job::Save(prefs) => latest = Some(prefs),
                Job::Flush(done) => flushes.push(done),
            }
            next = rx.try_recv().ok();
        }
        if let Some(prefs) = latest {
            write(&prefs);
        }
        for done in flushes {
            let _ = done.send(());
        }
    }
}

static WRITER: OnceLock<PrefsWriter> = OnceLock::new();

/// Queues `prefs` for the default preferences file.
pub fn save(prefs: LocalPrefs) {
    WRITER
        .get_or_init(|| {
            PrefsWriter::spawn(|prefs| {
                if let Err(err) = prefs.save() {
                    tracing::warn!("Failed to save local preferences: {err}");
                }
            })
        })
        .save(prefs);
}

/// Waits for the queued saves before the app quits. Returns `true` when nothing is left.
pub fn flush(timeout: Duration) -> bool {
    WRITER.get().is_none_or(|writer| writer.flush(timeout))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use super::*;

    /// Rune reports a main-thread stall at 8 ms (`STALL_MS`, the launch-warning guard).
    const STALL_MS: u128 = 8;

    #[test]
    fn save_returns_before_a_slow_disk_write_and_flush_waits_for_the_newest() {
        let written: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = written.clone();
        let writer = PrefsWriter::spawn(move |prefs| {
            std::thread::sleep(Duration::from_millis(40));
            sink.lock().unwrap().push(prefs.theme_id.clone());
        });
        let started = Instant::now();
        for id in ["tokyo-night", "gruvbox", "catppuccin-latte"] {
            writer.save(LocalPrefs {
                theme_id: id.into(),
                ..LocalPrefs::default()
            });
        }
        let queued_in = started.elapsed().as_millis();
        assert!(
            queued_in < STALL_MS,
            "three saves blocked the caller {queued_in} ms"
        );
        assert!(writer.flush(Duration::from_secs(5)));
        let written = written.lock().unwrap().clone();
        assert_eq!(written.last().map(String::as_str), Some("catppuccin-latte"));
        assert!(
            written.len() <= 2,
            "a burst is written at most twice: {written:?}"
        );
    }

    #[test]
    fn writes_the_file_off_the_calling_thread() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-writer-{}", uuid::Uuid::new_v4()));
        let path = dir.join("prefs.json");
        let target = path.clone();
        let caller = std::thread::current().id();
        let thread_of_write: Arc<Mutex<Option<std::thread::ThreadId>>> = Arc::default();
        let seen = thread_of_write.clone();
        let writer = PrefsWriter::spawn(move |prefs| {
            *seen.lock().unwrap() = Some(std::thread::current().id());
            prefs.save_to(&target).expect("write prefs");
        });
        writer.save(LocalPrefs {
            theme_id: "gruvbox".into(),
            ..LocalPrefs::default()
        });
        assert!(writer.flush(Duration::from_secs(5)));
        assert_ne!(*thread_of_write.lock().unwrap(), Some(caller));
        assert_eq!(LocalPrefs::load_from(&path).theme_id, "gruvbox");
        let _ = std::fs::remove_dir_all(dir);
    }
}
