//! The UI side of the preferences writer (ST-13, X-116): [`PrefsSaver::mark_dirty`] hands the
//! newest snapshot to the one background writer ([`crate::prefs_writer`]), which debounces and
//! writes it. Dropping the saver flushes that writer.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use pp_state::LocalPrefs;

use crate::prefs_writer::PrefsWriter;

#[cfg(test)]
pub(crate) use crate::prefs_writer::PREFS_SAVE_DEBOUNCE;

pub(crate) type PrefsSaveSink = Arc<dyn Fn(&LocalPrefs) -> io::Result<()> + Send + Sync>;

enum Target {
    /// Demo mode and default test mode: never writes.
    Off,
    /// The app's writer of the default prefs file.
    Default,
    /// A writer of its own with a custom write (tests).
    Own(PrefsWriter),
}

pub(crate) struct PrefsSaver {
    target: Target,
}

impl PrefsSaver {
    /// Disabled saver (demo mode / default test mode): never starts a thread or writes disk.
    pub(crate) fn disabled() -> Self {
        Self {
            target: Target::Off,
        }
    }

    /// Production saver: the app's one writer of the default prefs file.
    pub(crate) fn new_default() -> Self {
        Self {
            target: Target::Default,
        }
    }

    /// A saver with its own writer, `debounce`, and write sink.
    pub(crate) fn with_sink(debounce: Duration, sink: PrefsSaveSink) -> Self {
        let writer = PrefsWriter::spawn_debounced(debounce, move |prefs| {
            if let Err(err) = sink(prefs) {
                tracing::warn!("Failed to save local preferences: {err}");
            }
        });
        Self {
            target: Target::Own(writer),
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        !matches!(self.target, Target::Off)
    }

    /// Hands the latest snapshot to the writer, which writes it after the debounce.
    ///
    /// Never performs file I/O on the calling (UI) thread.
    pub(crate) fn mark_dirty(&self, snapshot: LocalPrefs) {
        match &self.target {
            Target::Off => {}
            Target::Default => crate::prefs_writer::save(snapshot),
            Target::Own(writer) => writer.save(snapshot),
        }
    }
}

impl Drop for PrefsSaver {
    fn drop(&mut self) {
        match &self.target {
            Target::Off => {}
            Target::Default => {
                crate::prefs_writer::flush(Duration::from_secs(2));
            }
            Target::Own(writer) => {
                writer.flush(Duration::from_secs(10));
            }
        }
    }
}
