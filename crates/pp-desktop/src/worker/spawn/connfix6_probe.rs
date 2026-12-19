//! Test entry points of CONN-FIX-6 for `connfix_tests.rs`. They run the worker's own parts
//! (`begin_local_start`, `AccessSwitchRun`, `set_aside`, `keeps_other_connection`), which the
//! worker loop uses, with stand-ins for the server starts.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::watch;

#[cfg(unix)]
use super::connect::{StartedServer, set_aside};
#[cfg(unix)]
use super::launcher::shutdown_managed_child;
#[cfg(unix)]
use super::start_guard::ServerStops;
use super::{AccessSwitchRun, BackendEvent, begin_local_start};
#[cfg(unix)]
use super::{keeps_other_connection, stopped_server_url};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
}

/// What a local start of the person did while an access switch ran (X-206).
pub(crate) struct LocalStartDuringSwitch {
    /// The server starts that ran to the end: the one of the switch and the one of the local
    /// start, each in the same data folder.
    pub(crate) spawns: usize,
    /// The event for the window that the worker sends at the local start.
    pub(crate) switch_ended: Option<BackendEvent>,
    /// The switch still runs after the local start began.
    pub(crate) switch_runs: bool,
    /// The tasks of the connection end at once.
    pub(crate) leave_tasks: bool,
}

/// An access switch to LAN runs (`switch_keeps`: it keeps the working connection, X-170); its
/// server start ends after the local start began. Then the person starts the local server
/// (`keep`: a connection works, X-161). The local start begins as the worker loop does it.
pub(crate) fn local_start_during_switch(switch_keeps: bool, keep: bool) -> LocalStartDuringSwitch {
    runtime().block_on(async move {
        let spawns = Arc::new(AtomicUsize::new(0));
        let (gate_tx, mut gate_rx) = watch::channel(false);
        let switch_spawns = spawns.clone();
        let task = tokio::spawn(async move {
            let _ = gate_rx.wait_for(|open| *open).await;
            switch_spawns.fetch_add(1, Ordering::SeqCst);
        });
        let switch_task = task.abort_handle();
        let mut run = AccessSwitchRun::default();
        run.start(task, "lan".into(), switch_keeps);
        tokio::task::yield_now().await;

        let begin = begin_local_start(&mut run, keep);
        let local_spawns = spawns.clone();
        tokio::spawn(async move {
            local_spawns.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .expect("the local start runs");

        let _ = gate_tx.send(true);
        for _ in 0..64 {
            if switch_task.is_finished() {
                break;
            }
            tokio::task::yield_now().await;
        }
        let switch_runs = run.task.is_some();
        switch_task.abort();
        LocalStartDuringSwitch {
            spawns: spawns.load(Ordering::SeqCst),
            switch_ended: begin.switch_ended,
            switch_runs,
            leave_tasks: begin.leave_tasks,
        }
    })
}

/// The decision of an access switch about a typed Connect (X-207).
#[cfg(unix)]
pub(crate) struct SetAsideSwitch {
    /// The worker kept the process of the stale start.
    pub(crate) kept_process: bool,
    /// The switch keeps the connection while it stops the set-aside process first (X-193).
    pub(crate) keeps_connection: bool,
}

/// A stale local start left a server at `set_aside_url` (TR-18 `Keep`); the worker watches no
/// other server. The person typed a Connect to `connection_url`, which works. Then the person
/// presses an access chip: the decision of the switch, as the worker loop makes it.
#[cfg(unix)]
pub(crate) fn switch_after_typed_connect(set_aside_url: &str, connection_url: &str) -> SetAsideSwitch {
    runtime().block_on(async move {
        let child = tokio::process::Command::new("cat")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("cat starts");
        let mut spawned_child = None;
        let mut spawned_url = None;
        set_aside(
            StartedServer::Keep,
            child,
            set_aside_url.to_string(),
            &mut spawned_child,
            &mut spawned_url,
            &ServerStops::default(),
        );
        let kept_process = spawned_child.is_some();
        let managed_url = stopped_server_url(
            None,
            None,
            spawned_child.as_ref().and(spawned_url.as_deref()),
        );
        let keeps_connection = keeps_other_connection(true, false, Some(connection_url), managed_url);
        if let Some(child) = spawned_child.take() {
            shutdown_managed_child(child).await;
        }
        SetAsideSwitch {
            kept_process,
            keeps_connection,
        }
    })
}
