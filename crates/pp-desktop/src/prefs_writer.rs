//! The one writer of the local preferences (X-98, ST-13, X-116). A change only queues a snapshot:
//! the UI thread never waits for the disk. One background thread keeps the newest snapshot and
//! writes it [`PREFS_SAVE_DEBOUNCE`] after the last change (at most ten times that after the first
//! one), so a burst of changes is one atomic write. A flush writes at once; quit flushes once.

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use pp_state::LocalPrefs;

/// Trailing debounce before dirty preferences go to disk (ST-13).
pub(crate) const PREFS_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

/// Name of the writer thread.
pub(crate) const WRITER_THREAD: &str = "pp-prefs-writer";

enum Job {
    Save(Box<LocalPrefs>),
    Flush(Sender<()>),
}

/// A queue to one writer thread.
pub struct PrefsWriter {
    tx: Sender<Job>,
}

impl PrefsWriter {
    /// Starts a writer thread with no debounce: it writes each burst of saves once.
    #[cfg(test)]
    pub fn spawn(write: impl FnMut(&LocalPrefs) + Send + 'static) -> Self {
        Self::spawn_debounced(Duration::ZERO, write)
    }

    /// Starts the writer thread. `write` runs on that thread, `debounce` after the last save of a
    /// burst, or at once on a flush.
    pub fn spawn_debounced(
        debounce: Duration,
        write: impl FnMut(&LocalPrefs) + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name(WRITER_THREAD.into())
            .spawn(move || run(rx, debounce, write))
            .expect("start the preferences writer thread");
        Self { tx }
    }

    /// Queues `prefs` and returns at once.
    pub fn save(&self, prefs: LocalPrefs) {
        let _ = self.tx.send(Job::Save(Box::new(prefs)));
    }

    /// Writes the newest queued snapshot now and waits for it, for at most `timeout`. Returns
    /// `true` when done.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (done_tx, done_rx) = mpsc::channel();
        if self.tx.send(Job::Flush(done_tx)).is_err() {
            return false;
        }
        done_rx.recv_timeout(timeout).is_ok()
    }
}

fn run(rx: Receiver<Job>, debounce: Duration, mut write: impl FnMut(&LocalPrefs)) {
    let mut pending: Option<Box<LocalPrefs>> = None;
    let mut deadline: Option<Instant> = None;
    let mut dirty_since: Option<Instant> = None;
    loop {
        let first = match deadline {
            None => match rx.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            },
            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    if let Some(prefs) = pending.take() {
                        write(&prefs);
                    }
                    return;
                }
            },
        };
        let mut flushes = Vec::new();
        let mut next = first;
        while let Some(job) = next {
            match job {
                Job::Save(prefs) => {
                    pending = Some(prefs);
                    let now = Instant::now();
                    let since = *dirty_since.get_or_insert(now);
                    deadline = Some((now + debounce).min(since + debounce * 10));
                }
                Job::Flush(done) => flushes.push(done),
            }
            next = rx.try_recv().ok();
        }
        let due = deadline.is_some_and(|at| Instant::now() >= at);
        if due || !flushes.is_empty() {
            if let Some(prefs) = pending.take() {
                write(&prefs);
            }
            deadline = None;
            dirty_since = None;
        }
        for done in flushes {
            let _ = done.send(());
        }
    }
}

static WRITER: OnceLock<PrefsWriter> = OnceLock::new();

fn writer() -> &'static PrefsWriter {
    WRITER.get_or_init(|| {
        PrefsWriter::spawn_debounced(PREFS_SAVE_DEBOUNCE, |prefs| {
            if let Err(err) = prefs.save() {
                tracing::warn!("Failed to save local preferences: {err}");
            }
        })
    })
}

/// Queues `prefs` for the default preferences file.
pub fn save(prefs: LocalPrefs) {
    writer().save(prefs);
}

/// Writes the queued snapshot before the app quits. Returns `true` when nothing is left.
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

    #[test]
    fn t45_x116_one_writer_debounces() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        // A debounce longer than the test: only a flush can write. Counts, no clock.
        let writes = Arc::new(AtomicUsize::new(0));
        let last: Arc<Mutex<Option<String>>> = Arc::default();
        let (count, newest) = (Arc::clone(&writes), Arc::clone(&last));
        let writer = PrefsWriter::spawn_debounced(Duration::from_secs(3600), move |prefs| {
            count.fetch_add(1, Ordering::SeqCst);
            *newest.lock().unwrap() = Some(prefs.theme_id.clone());
        });
        for n in 0..50 {
            writer.save(LocalPrefs {
                theme_id: format!("theme-{n}"),
                ..LocalPrefs::default()
            });
        }
        // The flush waits for the writer to take every queued save, so the count is exact.
        assert!(writer.flush(Duration::from_secs(10)));
        assert_eq!(writes.load(Ordering::SeqCst), 1, "50 saves are one write");
        assert_eq!(last.lock().unwrap().as_deref(), Some("theme-49"));
        assert!(writer.flush(Duration::from_secs(10)));
        assert_eq!(writes.load(Ordering::SeqCst), 1, "nothing left to write");

        // With a short debounce the writer writes by itself, once, after the burst.
        let (done_tx, done_rx) = mpsc::channel::<String>();
        let done_tx = Mutex::new(done_tx);
        let writer = PrefsWriter::spawn_debounced(Duration::from_millis(20), move |prefs| {
            let _ = done_tx.lock().unwrap().send(prefs.theme_id.clone());
        });
        for id in ["a", "b", "c"] {
            writer.save(LocalPrefs {
                theme_id: id.into(),
                ..LocalPrefs::default()
            });
        }
        let first = done_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the debounced write");
        assert!(writer.flush(Duration::from_secs(10)));
        let mut all = vec![first];
        all.extend(done_rx.try_iter());
        assert_eq!(
            all.last().map(String::as_str),
            Some("c"),
            "the newest snapshot"
        );
        assert!(all.len() <= 3, "{all:?}");
    }
}
