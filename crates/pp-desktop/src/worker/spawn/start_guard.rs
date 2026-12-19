use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Duration;

use pp_protocol::{NoticeEvent, ServerEvent};
use tokio::process::Child;
use tokio::sync::watch;

use super::launcher::{AnyManagedChild, shutdown_managed_child};

/// The text that shows while a new start waits for the stop of an older server (CONN-FIX-7).
pub(super) const STOPPING_PREVIOUS: &str = "Stopping the previous Pi Pocket server…";

/// The stops of server processes that run in the background (X-171, CONN-FIX-7): the server of
/// a cancelled or replaced start, a stale start result, a replaced managed server. Each stop
/// counts until its process tree ended. A new start in the data folder waits for them
/// ([`wait_for_stops`]): 2 launchers never hold 1 data folder.
#[derive(Clone)]
pub(super) struct ServerStops(Arc<watch::Sender<usize>>);

impl Default for ServerStops {
    fn default() -> Self {
        Self(Arc::new(watch::channel(0).0))
    }
}

impl ServerStops {
    /// Runs `stop` in the background. It counts as running until it ends, or until the runtime
    /// drops it.
    pub(super) fn run<F>(&self, stop: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let ticket = StopTicket::new(self.0.clone());
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                stop.await;
                drop(ticket);
            });
        }
    }

    /// Stops a server process in the background: [`shutdown_managed_child`].
    pub(super) fn stop_child(&self, child: Child) {
        self.run(shutdown_managed_child(child));
    }

    /// Ends `task`, a task that can hold a server start (X-226, CONN-FIX-8). It counts as a
    /// stop until the task is gone: a server that the task held (`StartedChild`) counts as its
    /// own stop before that, so a new start that waits for the stops ([`wait_for_stops`]) never
    /// starts while the old server runs. The worker does not wait here.
    pub(super) fn end_task(&self, task: tokio::task::JoinHandle<()>) {
        if task.is_finished() {
            return;
        }
        task.abort();
        self.run(async move {
            let _ = task.await;
        });
    }

    /// The stops that run now.
    pub(super) fn running(&self) -> usize {
        *self.0.borrow()
    }

    /// Ends when no stop runs.
    pub(super) async fn idle(&self) {
        let mut rx = self.0.subscribe();
        let _ = rx.wait_for(|running| *running == 0).await;
    }
}

/// One stop that runs: the count goes down when it drops.
struct StopTicket(Arc<watch::Sender<usize>>);

impl StopTicket {
    fn new(count: Arc<watch::Sender<usize>>) -> Self {
        count.send_modify(|running| *running += 1);
        Self(count)
    }
}

impl Drop for StopTicket {
    fn drop(&mut self) {
        self.0.send_modify(|running| *running = running.saturating_sub(1));
    }
}

/// Waits until no stop of an older server process runs (CONN-FIX-7): a new server starts in
/// the data folder only when the process tree of the old one ended. A wait longer than
/// `notice_after` shows the quiet progress notice [`STOPPING_PREVIOUS`].
pub(super) async fn wait_for_stops(
    stops: &ServerStops,
    notice_after: Duration,
    emit: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    if tokio::time::timeout(notice_after, stops.idle()).await.is_ok() {
        return;
    }
    emit(ServerEvent::Notice(NoticeEvent {
        level: "info".into(),
        link: None,
        message: STOPPING_PREVIOUS.into(),
        server_origin: None,
    }));
    stops.idle().await;
}

/// The old server of an access switch until the switch task runs (X-226, CONN-FIX-8). A switch
/// that stops before its task ran drops it: then the server stops in the background, counted in
/// [`ServerStops`]. Without it, a dropped raw process ran on in the data folder.
pub(super) struct OldServer(Option<AnyManagedChild>, ServerStops);

impl OldServer {
    pub(super) fn new(server: AnyManagedChild, stops: ServerStops) -> Self {
        Self(Some(server), stops)
    }

    /// Hands the server to the switch: the drop no longer stops it.
    pub(super) fn take(mut self) -> AnyManagedChild {
        self.0.take().expect("an old server is handed on once")
    }
}

impl Drop for OldServer {
    fn drop(&mut self) {
        if let Some(server) = self.0.take() {
            self.1.run(server.shutdown());
        }
    }
}

/// A server process that a start task spawned and has not handed to the worker yet (X-171).
/// When the task is cancelled (`JoinHandle::abort`) or ends without the server, the drop stops
/// the process tree in the background, counted in the worker's [`ServerStops`]: its standard
/// input closes (a `--desktop` launcher quits), then a kill after the grace time of
/// [`shutdown_managed_child`].
pub(super) struct StartedChild(Option<Child>, ServerStops);

impl StartedChild {
    pub(super) fn new(child: Child, stops: ServerStops) -> Self {
        Self(Some(child), stops)
    }

    /// Hands the process on: the drop no longer stops it.
    pub(super) fn into_inner(mut self) -> Child {
        self.0.take().expect("a started child is handed on once")
    }
}

impl Deref for StartedChild {
    type Target = Child;

    fn deref(&self) -> &Child {
        self.0.as_ref().expect("a started child is handed on once")
    }
}

impl DerefMut for StartedChild {
    fn deref_mut(&mut self) -> &mut Child {
        self.0.as_mut().expect("a started child is handed on once")
    }
}

impl Drop for StartedChild {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            self.1.stop_child(child);
        } else {
            let _ = child.start_kill();
        }
    }
}
