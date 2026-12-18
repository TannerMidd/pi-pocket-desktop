//! Debounced off-UI-thread saver for [`pp_state::LocalPrefs`] (ST-13).
//!
//! Calls to [`PrefsSaver::mark_dirty`] only replace the pending snapshot in memory and wake a
//! single lazily spawned background thread. The thread waits [`PREFS_SAVE_DEBOUNCE`] (500 ms)
//! after the last change before writing to disk, and flushes any dirty snapshot immediately when
//! [`PrefsSaver`] is dropped on app shutdown.

use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pp_state::LocalPrefs;

/// Trailing-edge debounce delay before writing dirty preferences to disk (ST-13).
pub(crate) const PREFS_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

pub(crate) type PrefsSaveSink = Arc<dyn Fn(&LocalPrefs) -> io::Result<()> + Send + Sync>;

struct SaverState {
    pending: Option<LocalPrefs>,
    deadline: Option<Instant>,
    shutdown: bool,
}

struct SaverInner {
    state: Mutex<SaverState>,
    wake: Condvar,
    debounce: Duration,
    sink: PrefsSaveSink,
}

pub(crate) struct PrefsSaver {
    inner: Option<Arc<SaverInner>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    flush_global_writer: bool,
}

impl PrefsSaver {
    /// Disabled saver (demo mode / default test mode): never spawns a thread or writes disk.
    pub(crate) fn disabled() -> Self {
        Self {
            inner: None,
            thread: Mutex::new(None),
            flush_global_writer: false,
        }
    }

    /// Production saver: 500 ms trailing debounce delegating to `prefs_writer::save`.
    pub(crate) fn new_default() -> Self {
        let mut saver = Self::with_sink(
            PREFS_SAVE_DEBOUNCE,
            Arc::new(|prefs| {
                crate::prefs_writer::save(prefs.clone());
                Ok(())
            }),
        );
        saver.flush_global_writer = true;
        saver
    }

    /// Creates a saver with a custom debounce duration and write sink.
    pub(crate) fn with_sink(debounce: Duration, sink: PrefsSaveSink) -> Self {
        Self {
            inner: Some(Arc::new(SaverInner {
                state: Mutex::new(SaverState {
                    pending: None,
                    deadline: None,
                    shutdown: false,
                }),
                wake: Condvar::new(),
                debounce,
                sink,
            })),
            thread: Mutex::new(None),
            flush_global_writer: false,
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.inner.is_some()
    }

    /// Marks preferences dirty with the latest snapshot and resets the trailing debounce window.
    ///
    /// Never performs file I/O on the calling (UI) thread.
    pub(crate) fn mark_dirty(&self, snapshot: LocalPrefs) {
        let Some(inner) = &self.inner else {
            return;
        };

        {
            let mut guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.shutdown {
                return;
            }
            guard.pending = Some(snapshot);
            guard.deadline = Some(Instant::now() + inner.debounce);
            inner.wake.notify_one();
        }

        let mut slot = self.thread.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            let worker_inner = Arc::clone(inner);
            match thread::Builder::new()
                .name("pp-prefs-saver".to_string())
                .spawn(move || saver_loop(worker_inner))
            {
                Ok(handle) => *slot = Some(handle),
                Err(err) => {
                    tracing::warn!("Failed to spawn prefs saver thread: {err}");
                }
            }
        }
    }

    fn flush_and_shutdown(&self) {
        if let Some(inner) = &self.inner {
            let mut guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            inner.wake.notify_all();
        }

        let handle = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        if self.flush_global_writer {
            crate::prefs_writer::flush(Duration::from_secs(2));
        }
    }
}

impl Drop for PrefsSaver {
    fn drop(&mut self) {
        self.flush_and_shutdown();
    }
}

fn write_prefs(sink: &PrefsSaveSink, prefs: &LocalPrefs) {
    if let Err(err) = sink(prefs) {
        tracing::warn!("Failed to save local preferences: {err}");
    }
}

fn saver_loop(inner: Arc<SaverInner>) {
    let mut guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(deadline) = guard.deadline {
            if guard.shutdown {
                let snapshot = guard.pending.take();
                guard.deadline = None;
                drop(guard);
                if let Some(prefs) = snapshot {
                    write_prefs(&inner.sink, &prefs);
                }
                return;
            }
            let now = Instant::now();
            if now < deadline {
                let wait = deadline - now;
                let (next_guard, _) = inner
                    .wake
                    .wait_timeout(guard, wait)
                    .unwrap_or_else(|e| e.into_inner());
                guard = next_guard;
                continue;
            }
            let snapshot = guard.pending.take();
            guard.deadline = None;
            drop(guard);
            if let Some(prefs) = snapshot {
                write_prefs(&inner.sink, &prefs);
            }
            guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
        } else {
            if guard.shutdown {
                return;
            }
            guard = inner.wake.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}
