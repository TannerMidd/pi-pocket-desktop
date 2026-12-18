//! The stop of the servers of this app when the person quits (CONN-FIX-7b). The design of the
//! web's desktop apps (`docs/desktop-app.md`, "Quit"): Quit stops the launcher that the app
//! started, with its server; a server that another launcher started stays.

use std::fmt;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use tokio::process::Child;

use super::launcher::AnyManagedChild;
use super::start_guard::ServerStops;

/// The longest time that the quit waits for the server stops: the grace time of a launcher
/// (5 s), the tree kill, and a margin.
pub const QUIT_SERVER_WAIT: Duration = Duration::from_secs(7);

/// Set by the worker when every server process tree that this app started has ended at quit.
/// The quit cleanup waits for it, at most [`QUIT_SERVER_WAIT`].
#[derive(Clone, Default)]
pub struct QuitSignal(Arc<(Mutex<bool>, Condvar)>);

impl fmt::Debug for QuitSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("QuitSignal").field(&self.is_set()).finish()
    }
}

impl QuitSignal {
    pub(crate) fn set(&self) {
        let (done, ready) = &*self.0;
        *done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        ready.notify_all();
    }

    pub(crate) fn is_set(&self) -> bool {
        *self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until the signal is set, at most `limit`. Returns `true` when it is set.
    pub(crate) fn wait(&self, limit: Duration) -> bool {
        let (done, ready) = &*self.0;
        let guard = done.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = ready
            .wait_timeout_while(guard, limit, |done| !*done)
            .unwrap_or_else(|e| e.into_inner());
        *guard
    }
}

/// Stops what this app started, when the worker ends (the person quits): the start tasks end,
/// then the servers of results that wait in the queues (`queued`), and the managed servers
/// (`managed`) stop, each with its whole process tree. It returns when every stop ended: at
/// most the grace time and the tree kill of [`super::launcher`] after the tasks ended.
pub(super) async fn stop_for_quit<Q>(
    tasks: Vec<tokio::task::JoinHandle<()>>,
    queued: Q,
    managed: Vec<AnyManagedChild>,
    stops: &ServerStops,
) where
    Q: FnOnce() -> Vec<Child>,
{
    for task in &tasks {
        task.abort();
    }
    for task in tasks {
        let _ = task.await;
    }
    for child in queued() {
        stops.stop_child(child);
    }
    for server in managed {
        stops.run(server.shutdown());
    }
    stops.idle().await;
}
