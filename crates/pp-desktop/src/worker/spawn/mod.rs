mod config;
mod connect;
#[cfg(test)]
pub(crate) mod connfix6_probe;
#[cfg(all(test, target_os = "linux"))]
mod connfix7_tests;
#[cfg(all(test, target_os = "linux"))]
mod connfix7b_tests;
#[cfg(test)]
mod connfix8_tests;
#[cfg(all(test, target_os = "linux"))]
mod connfix9_tests;
mod launcher;
mod order;
mod quit;
pub(crate) mod saved;
mod start_guard;
mod widgets;

pub use config::LaunchConfig;
pub(crate) use config::launch_data_dir;
pub use quit::{QUIT_SERVER_WAIT, QuitSignal};
#[cfg(test)]
pub(super) use order::{Lane, OrderedQueues, lane_of};

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use pp_protocol::{
    ConversationId, NoticeEvent, PocketClient, ServerEvent, access_mode_label, is_valid_access_mode,
};
use pp_state::AppAction;
use rune::AppHandle;
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::{debug, info, warn};

use super::{
    BackendCommand, BackendEvent, HiddenToken, cmd_agy, cmd_panels, dispatch::execute_command,
};
use crate::app_state::DesktopState;
use config::initial_access_mode;
pub(super) use connect::post_switch;
use connect::{
    ConnectAttempts, ConnectStep, ProbeOutcome, ServerChoice, StartedServer, set_aside,
    start_connection, switch_names_other_person, switch_session, token_for_connect,
};
use launcher::{
    AnyManagedChild, AuthRecovery, AuthRefused, LauncherExit, ManagedChild, SpawnedServer,
    blocked_app_owned_update,
    guard_app_owned_update_event, intercept_auth_refusal, on_launcher_stopped, open_connect_sheet,
    probe_local_server, resolve_auth_refusal, shutdown_any_child, take_any_child,
    try_spawn_and_wait, watch_managed_child,
};
use quit::stop_for_quit;
use saved::{SavedConnectionStore, StartupTarget, probe_saved_server, resolve_startup_with};
use start_guard::{OldServer, ServerStops};

/// The result of a local start of the person: its number, and the server or why it failed.
type LocalStartResult = (u64, Result<SpawnedServer, String>);

/// The local start that the worker waits for (X-161). `base`: the server choice that the start
/// belongs to; another choice after it makes the result stale. `keep`: a connection worked when
/// the start began, so it stays until the local server answers.
struct LocalWait {
    number: u64,
    base: u64,
    keep: bool,
}

/// The events of a local start of the person (X-161). The failure does not go out as a
/// `Disconnected` of the connection or as an error notice: its reason goes to `failure`, and the
/// worker sends it once, as `LocalStartFailed`. With a working connection (`keep`), the progress
/// notices do not go out either: the Connect dialog shows the start.
fn local_start_emit(
    emit_server: EmitServer,
    keep: bool,
    failure: Arc<Mutex<Option<String>>>,
) -> EmitServer {
    Arc::new(move |ev: ServerEvent| match ev {
        ServerEvent::Disconnected { reason } => {
            if let Ok(mut slot) = failure.lock() {
                *slot = Some(reason);
            }
        }
        ServerEvent::Notice(notice) if keep || notice.level == "error" => {}
        other => emit_server(other),
    })
}

/// Ends the local start of the person that runs (X-171, CONN-FIX-7): a Cancel or a close of the
/// Connect dialog, a Connect try, or another server choice. Its task stops, so a server that it
/// spawned stops with its whole process tree in the background (`StartedChild`). A server that
/// already answered, whose result waits in `results`, stops too. It does not wait for the
/// stops: the dialog is usable at once, and the next start waits for them (`wait_for_stops`).
async fn end_local_start(
    task: &mut Option<tokio::task::JoinHandle<()>>,
    running: &mut Option<u64>,
    results: &mut tokio_mpsc::UnboundedReceiver<LocalStartResult>,
    stops: &ServerStops,
) {
    if running.take().is_none() {
        return;
    }
    if let Some(task) = task.take() {
        task.abort();
        let _ = task.await;
    }
    while let Ok((_, result)) = results.try_recv() {
        if let Ok(server) = result {
            stops.stop_child(server.child);
        }
    }
}

/// What a Start press of the person does (X-161, CONN-FIX-7b).
#[derive(Debug, PartialEq, Eq)]
enum StartPress {
    /// The start of the person with this number runs: the press waits for it again.
    Join(u64),
    /// The first start of the app runs: the press waits for it.
    AlreadyStarting,
    /// A local server answers that this app does not start or stop now: connect to it.
    Found {
        url: String,
        token: String,
        access: Option<String>,
    },
    /// No local server runs: start one.
    Spawn,
}

/// Plans a Start press. `task_runs`: a start task runs; `person_start`: the number of the
/// start of the person that runs; `stopping`: this app stops a server now. `probe` looks for a
/// running local server.
///
/// A start that runs wins over the probe (CONN-FIX-7b): the probe can find the server of that
/// start before the start task saw it answer, and a connect to it ends the start task, whose
/// `StartedChild` then stops the server that the app just connected to. A server that this app
/// stops now is not one to connect to (CONN-FIX-7).
async fn plan_start_press<P, Fut>(
    task_runs: bool,
    person_start: Option<u64>,
    stopping: bool,
    probe: P,
) -> StartPress
where
    P: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Option<(String, String, Option<String>)>>,
{
    match (task_runs, person_start) {
        (true, Some(number)) => return StartPress::Join(number),
        (true, None) => return StartPress::AlreadyStarting,
        (false, _) => {}
    }
    if !stopping && let Some((url, token, access)) = probe().await {
        return StartPress::Found { url, token, access };
    }
    StartPress::Spawn
}

/// `true` while a start counts as running for a Start press. The start task runs (`task`), or
/// the start of the person (`person_start`) ended and its result waits in the worker's queue
/// (`result_waits`, X-251). A press that probes in that case finds the server of that start and
/// connects to it; the queued result then counts as stale, and its server stops.
fn start_runs(
    task: Option<&tokio::task::JoinHandle<()>>,
    person_start: Option<u64>,
    result_waits: bool,
) -> bool {
    task.is_some_and(|handle| !handle.is_finished()) || (person_start.is_some() && result_waits)
}

/// The reason of a failed local start, in words for a person.
fn local_start_failure(failure: &Mutex<Option<String>>) -> String {
    failure
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_else(|| "The local Pi Pocket server did not start.".to_string())
}

/// What a restart or start of the local server in another access mode gave. The child is boxed:
/// `tokio::process::Child` is large on Windows (`clippy::large_enum_variant`).
enum AccessSwitch {
    Switched {
        child: Box<tokio::process::Child>,
        url: String,
        token: String,
        mode: String,
        app_owned: bool,
        /// A working connection stayed while the server started (X-170).
        keep: bool,
    },
    Failed {
        mode: String,
        message: String,
        external_command: Option<String>,
    },
}

/// Ends the working connection for the start of another server, unless it stays until the new
/// server answers (`keep`, X-170, the SF-01 rule). Returns `true` when it ended.
fn leave_connection(
    keep: bool,
    sse_shutdown: &mut Option<watch::Sender<bool>>,
    active_client: &mut Option<PocketClient>,
) -> bool {
    if keep {
        return false;
    }
    if let Some(sd) = sse_shutdown.take() {
        let _ = sd.send(true);
    }
    *active_client = None;
    true
}

/// Starts a local server in access `mode` when no local server runs (X-170). `start` runs the
/// start with the emitter that it gets. With a working connection (`keep`), no event of the
/// start ends it or shows as an error notice: a failure gives one readable message, which says
/// that the current server stays connected.
async fn start_in_access_mode<F, Fut>(
    start: F,
    mode: String,
    keep: bool,
    emit_server: EmitServer,
) -> AccessSwitch
where
    F: FnOnce(EmitServer) -> Fut,
    Fut: std::future::Future<Output = Option<SpawnedServer>>,
{
    let failure = Arc::new(Mutex::new(None));
    let start_emit = if keep {
        local_start_emit(emit_server, true, failure.clone())
    } else {
        emit_server
    };
    match start(start_emit).await {
        Some(SpawnedServer { child, url, token, app_owned }) => AccessSwitch::Switched {
            child: Box::new(child),
            url,
            token,
            mode,
            app_owned,
            keep,
        },
        None => {
            let label = access_mode_label(&mode);
            let message = if keep {
                let reason = local_start_failure(&failure);
                let reason = if reason.contains("://") {
                    pp_state::readable_connection_error(&reason)
                } else {
                    reason.trim().to_string()
                };
                let stop = if reason.ends_with(['.', '!', '?']) { "" } else { "." };
                format!(
                    "Failed to start Pi Pocket server in {label} mode. {reason}{stop} \
                     The current server stays connected."
                )
            } else {
                format!("Failed to start Pi Pocket server in {label} mode.")
            };
            AccessSwitch::Failed {
                mode,
                message,
                external_command: None,
            }
        }
    }
}

/// Whether an access switch that restarts the managed local server keeps the working connection
/// until the new server answers (X-193). It does when a connection works and it is not to the
/// managed server: for example, a Connect to another server after a local start.
/// `connected_local`: the connection came from a local start or a found local server.
/// `managed_url`: the address of the managed server, when the worker knows it.
fn keeps_other_connection(
    working: bool,
    connected_local: bool,
    connection_url: Option<&str>,
    managed_url: Option<&str>,
) -> bool {
    if !working || connected_local {
        return false;
    }
    match (connection_url, managed_url) {
        (Some(connection), Some(managed)) => {
            pp_state::normalize_server_url(connection) != pp_state::normalize_server_url(managed)
        }
        _ => true,
    }
}

/// The address of the server process that an access switch stops first (X-193, X-207): the
/// watched server of the last start (`take_any_child` takes it first), else a process that a
/// stale start left (`set_aside`). `None`: the worker does not know the address.
fn stopped_server_url<'a>(
    managed_origin: Option<&'a (u64, String)>,
    watched_choice: Option<u64>,
    set_aside_url: Option<&'a str>,
) -> Option<&'a str> {
    match watched_choice {
        Some(choice) => managed_origin
            .filter(|(origin_choice, _)| *origin_choice == choice)
            .map(|(_, url)| url.as_str()),
        None => set_aside_url,
    }
}

/// What a local start of the person ends before it begins (X-161, X-206).
struct LocalStartBegin {
    /// The event that ends "Switching…" in the window, when an access switch ran (X-194).
    switch_ended: Option<BackendEvent>,
    /// No connection stays: the browser frames and the agy polls of the connection end.
    leave_tasks: bool,
}

/// The first step of a local start of the person. The newest choice wins (X-206): an access
/// switch that runs stops, kept or not, so that only one task starts a server in the data
/// folder. With a working connection (`keep`, X-161), nothing of it ends before the local
/// server answers.
fn begin_local_start(access_run: &mut AccessSwitchRun, keep: bool) -> LocalStartBegin {
    LocalStartBegin {
        switch_ended: access_run.stop(SwitchStop::OtherChoice),
        leave_tasks: !keep,
    }
}

/// Restarts the managed local server in access `mode`: the old server stops first. With a
/// working connection to another server (`keep`, X-193), the start runs as the X-170 start: no
/// event of it ends that connection, and a failure keeps it. With no such connection, the
/// present restart stays: a progress notice, and a hint on failure. The stop of the old server
/// counts in `stops` (CONN-FIX-7): it ends also when this switch stops first.
async fn restart_in_access_mode<F, Fut>(
    old_child: AnyManagedChild,
    start: F,
    mode: String,
    keep: bool,
    stops: ServerStops,
    emit_server: EmitServer,
) -> AccessSwitch
where
    F: FnOnce(EmitServer) -> Fut,
    Fut: std::future::Future<Output = Option<SpawnedServer>>,
{
    if keep {
        stops.run(old_child.shutdown());
        stops.idle().await;
        return start_in_access_mode(start, mode, true, emit_server).await;
    }
    let label = access_mode_label(&mode);
    emit_server(ServerEvent::Notice(NoticeEvent {
        level: "info".into(),
        link: None,
        message: format!("Restarting Pi Pocket server in {label} mode…"),
        server_origin: None,
    }));
    stops.run(old_child.shutdown());
    stops.idle().await;
    match start(emit_server).await {
        Some(SpawnedServer { child, url, token, app_owned }) => AccessSwitch::Switched {
            child: Box::new(child),
            url,
            token,
            mode,
            app_owned,
            keep: false,
        },
        None => {
            let hint = match mode.as_str() {
                "cloudflare" => "Ensure internet access is available and cloudflared can run.",
                "tailscale" | "tailscale-serve" => {
                    "Ensure Tailscale is installed, running, and connected on this machine."
                }
                "lan" => "Ensure a local network interface is connected.",
                _ => "Check your local Pi Pocket server installation.",
            };
            AccessSwitch::Failed {
                message: format!("Failed to start Pi Pocket server in {label} mode. {hint}"),
                mode,
                external_command: None,
            }
        }
    }
}

/// Why an access switch that runs stops before it ends (X-194).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SwitchStop {
    /// Another server choice: a Connect, a Connect try that answered, or a local start.
    OtherChoice,
    /// A Connect try or a close of the Connect dialog: only a switch that keeps the working
    /// connection stops (X-170).
    ConnectDialog,
    /// A new access switch takes its place and ends with its own event, or the worker ends.
    Replaced,
}

/// The access switch that runs: its task, its mode, and whether the working connection stays
/// until the new server answers (X-170, X-193). Each run has an id, which its outcome carries
/// (X-225).
#[derive(Default)]
struct AccessSwitchRun {
    task: Option<tokio::task::JoinHandle<()>>,
    mode: String,
    keep: bool,
    /// The id of the newest run.
    run: u64,
    /// A stopped task counts here until it is gone (X-226).
    stops: ServerStops,
}

impl AccessSwitchRun {
    fn new(stops: ServerStops) -> Self {
        Self {
            stops,
            ..Self::default()
        }
    }

    /// The id of the next run: its task sends it with its outcome. Call it just before
    /// [`Self::start`].
    fn next_run(&mut self) -> u64 {
        self.run = self.run.wrapping_add(1);
        self.run
    }

    fn start(&mut self, task: tokio::task::JoinHandle<()>, mode: String, keep: bool) {
        if let Some(old) = self.task.replace(task) {
            self.stops.end_task(old);
        }
        self.mode = mode;
        self.keep = keep;
    }

    /// The result of the switch came for the current server choice.
    fn finish(&mut self) {
        self.task = None;
        self.keep = false;
    }

    /// Takes the outcome of run `run` (X-225): `true` only while that run still runs; then the
    /// run ends. The outcome of a run that stopped or that another switch replaced can wait in
    /// the queue when it stops; it never acts.
    fn take_outcome(&mut self, run: u64) -> bool {
        if self.task.is_none() || run != self.run {
            return false;
        }
        self.finish();
        true
    }

    /// Stops the switch for `why`. Returns the one event that ends "Switching…" in the window
    /// (X-194). A replaced switch sends none: the switch after it ends with its own event.
    fn stop(&mut self, why: SwitchStop) -> Option<BackendEvent> {
        if why == SwitchStop::ConnectDialog && !self.keep {
            return None;
        }
        self.stops.end_task(self.task.take()?);
        let mode = std::mem::take(&mut self.mode);
        self.keep = false;
        let label = access_mode_label(&mode);
        match why {
            SwitchStop::Replaced => None,
            SwitchStop::ConnectDialog => Some(BackendEvent::AccessModeError {
                message: format!(
                    "The switch to {label} access stopped. The current server stays connected."
                ),
                mode,
                external_command: None,
            }),
            SwitchStop::OtherChoice => Some(BackendEvent::AccessSwitchEnded {
                message: format!(
                    "The switch to {label} access stopped because another server was chosen."
                ),
                mode,
            }),
        }
    }
}

/// The outcome of access switch run `run`, when that run still runs (X-225). A switch that
/// stopped, or that another switch replaced, while its outcome waited never acts: its outcome
/// is dropped, and the server that it started stops.
fn current_switch_outcome(
    access_run: &mut AccessSwitchRun,
    run: u64,
    outcome: AccessSwitch,
    stops: &ServerStops,
) -> Option<AccessSwitch> {
    if access_run.take_outcome(run) {
        return Some(outcome);
    }
    debug!(run, "Dropped the outcome of an access switch that stopped");
    if let AccessSwitch::Switched { child, .. } = outcome {
        stops.stop_child(*child);
    }
    None
}

/// What the worker does when `CancelConnect` comes while an access switch to `mode` runs
/// (CONN-FIX-10 tests): the event that it sends, and whether a late outcome of that switch still
/// acts. `keep`: the switch keeps the working connection (X-170).
#[cfg(test)]
pub(crate) fn cancel_connect_during_switch(mode: &str, keep: bool) -> (Option<BackendEvent>, bool) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    rt.block_on(async {
        let mut access_run = AccessSwitchRun::new(ServerStops::default());
        let run = access_run.next_run();
        access_run.start(tokio::spawn(std::future::pending()), mode.to_string(), keep);
        let answer = access_run.stop(SwitchStop::ConnectDialog);
        (answer, access_run.take_outcome(run))
    })
}

/// Spawns the background Tokio runtime thread that drives SSE streaming and HTTP actions.
pub fn spawn_backend_worker(
    cfg: LaunchConfig,
    tab_id: String,
    ui: AppHandle<DesktopState>,
    ev_tx: mpsc::Sender<BackendEvent>,
    cmd_rx: tokio_mpsc::UnboundedReceiver<BackendCommand>,
) {
    spawn_backend_worker_with_store(
        cfg,
        SavedConnectionStore::default_store(),
        tab_id,
        ui,
        ev_tx,
        cmd_rx,
    );
}

/// Spawns the background Tokio runtime thread with an explicit [`SavedConnectionStore`]
/// (production uses `default_store()`; tests inject a temp-dir path).
pub(crate) fn spawn_backend_worker_with_store(
    cfg: LaunchConfig,
    saved_store: SavedConnectionStore,
    tab_id: String,
    ui: AppHandle<DesktopState>,
    ev_tx: mpsc::Sender<BackendEvent>,
    mut cmd_rx: tokio_mpsc::UnboundedReceiver<BackendCommand>,
) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to start tokio runtime");

        rt.block_on(async move {
            let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
                let ev_tx = ev_tx.clone();
                let ui = ui.clone();
                Arc::new(move |ev: BackendEvent| {
                    let _ = ev_tx.send(ev);
                    ui.wake();
                })
            };
            // UPD: the app's own update runs without a server connection.
            let app_updater = crate::updater::Worker::new(emit.clone(), {
                let ui = ui.clone();
                Arc::new(move |step| match step {
                    crate::updater::Quit::Ask(answer) => ui.request_quit_then(rune::QuitReason::Update, answer),
                    crate::updater::Quit::Cancel => ui.cancel_quit(),
                    crate::updater::Quit::Now => ui.quit(),
                })
            });
            // `true` while the connected server is one this app installed (bundled or managed):
            // its own updater must not move it outside the supported version range (X-01).
            let server_app_owned = Arc::new(AtomicBool::new(false));
            let emit_server: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
                let emit = emit.clone();
                let owned = server_app_owned.clone();
                Arc::new(move |ev: ServerEvent| {
                    let ev = if owned.load(Ordering::Relaxed) {
                        guard_app_owned_update_event(ev)
                    } else {
                        ev
                    };
                    emit(BackendEvent::Server(ev));
                })
            };

            let shared_connection_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let last_desktop_theme_stamp: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let mut active_client: Option<PocketClient> = None;
            let mut sse_shutdown: Option<watch::Sender<bool>> = None;
            // Each start result carries the number of its server choice (TR-18).
            type BootstrapResult = (u64, Option<SpawnedServer>);
            // The choice number, the run id (X-225) and the outcome of an access switch.
            type AccessSwitchOutcome = (u64, u64, AccessSwitch);
            let mut browser_frames_task: Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)> =
                None;
            let mut agy_poll_task: Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)> =
                None;
            let mut dictation_task: Option<(
                u64,
                tokio_mpsc::UnboundedSender<crate::dictation::DictationControl>,
                tokio::task::JoinHandle<()>,
            )> = None;
            let abort_dictation = |slot: &mut Option<(
                u64,
                tokio_mpsc::UnboundedSender<crate::dictation::DictationControl>,
                tokio::task::JoinHandle<()>,
            )>| {
                if let Some((_, ctrl_tx, _handle)) = slot.take() {
                    let _ = ctrl_tx.send(crate::dictation::DictationControl::Abort);
                }
            };
            let mut assistant_turn_task: Option<(
                u64,
                watch::Sender<bool>,
                tokio::task::JoinHandle<()>,
            )> = None;
            let stop_assistant_turn = |slot: &mut Option<(
                u64,
                watch::Sender<bool>,
                tokio::task::JoinHandle<()>,
            )>| {
                if let Some((_, cancel_tx, handle)) = slot.take() {
                    let _ = cancel_tx.send(true);
                    handle.abort();
                }
            };
            let mut speech_coordinator = crate::speech::SpeechCoordinator::new(Arc::new(
                crate::speech::RuneAudioPlayback,
            ));
            let mut spawned_child: Option<tokio::process::Child> = None;
            // The address of `spawned_child`, the process of a stale start (X-207).
            let mut spawned_url: Option<String> = None;
            let mut watched_launcher: Option<ManagedChild> = None;
            let (launcher_exit_tx, mut launcher_exit_rx) =
                tokio_mpsc::unbounded_channel::<LauncherExit>();
            let (auth_refused_tx, mut auth_refused_rx) =
                tokio_mpsc::unbounded_channel::<AuthRefused>();
            let auth_retry_done = Arc::new(AtomicBool::new(false));
            let mut current_access_mode: String = initial_access_mode(&cfg);
            let (bootstrap_tx, mut bootstrap_rx) =
                tokio_mpsc::unbounded_channel::<BootstrapResult>();
            let mut bootstrap_task: Option<tokio::task::JoinHandle<()>> = None;
            let (access_switch_tx, mut access_switch_rx) =
                tokio_mpsc::unbounded_channel::<AccessSwitchOutcome>();
            // The choice number and address of the managed server that the worker connected to,
            // and whether the connection came from a local server (X-193).
            let mut managed_origin: Option<(u64, String)> = None;
            let mut connected_local = false;
            let mut switch_seq: u64 = 0;
            let mut subscription_seqs = cmd_panels::SubscriptionSeqs::default();
            let mut desktop_theme_polling = false;
            // The session that each new connection names, kept across connections (TR-02).
            let sse_link = pp_protocol::sse::SseLink::default();
            let mut server_choice = ServerChoice::default();
            // User commands of one conversation run in order (TR-06).
            let mut ordered = order::OrderedQueues::default();
            // Events of a connection that is no longer the current one are dropped (ST-14, TR-12).
            let mut scope = ConnectionScope::new(emit.clone(), server_app_owned.clone(), sse_link.clone());
            // A Connect while a connection works asks the new address first (SF-01).
            let mut attempts = ConnectAttempts::default();
            let (probe_tx, mut probe_rx) = tokio_mpsc::unbounded_channel::<ProbeOutcome>();
            // The person of the last `hello`: a switch to another person on the same server
            // names no session of the person before (X-132).
            let mut last_person: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            // The local start that the person asked for, and the task that runs it (X-161).
            let (local_start_tx, mut local_start_rx) =
                tokio_mpsc::unbounded_channel::<LocalStartResult>();
            let mut local_seq: u64 = 0;
            let mut local_running: Option<u64> = None;
            let mut local_wait: Option<LocalWait> = None;
            // The stops of server processes that run in the background: a new start waits for
            // them (CONN-FIX-7).
            let stops = ServerStops::default();
            let mut access_run = AccessSwitchRun::new(stops.clone());
            // Set when the app quits (CONN-FIX-7b): it learns when the servers stopped.
            let mut quit_done: Option<QuitSignal> = None;

            // Starts a connection to `$url`. The old connection's command tasks, queues and polls
            // can no longer emit; on another server, the next connection names no session (TR-02)
            // and the link forgets the last person (X-104). The window learns the address and the
            // key first (`ConnectionStarted`): after it, no event of the old connection comes
            // (SF-01), and the key is kept for its origin once the connection works (SF-02).
            macro_rules! connect_to {
                ($url:expr, $token:expr, $choice:expr, $local:expr, $reset_retry:expr) => {{
                    let url: String = $url;
                    let token: String = $token;
                    connected_local = $local;
                    if scope.begin(&url) {
                        sse_link.reset();
                    }
                    if $reset_retry {
                        auth_retry_done.store(false, Ordering::SeqCst);
                    }
                    ordered = order::OrderedQueues::default();
                    active_client = None;
                    last_person = Arc::new(Mutex::new(None));
                    (scope.emit)(BackendEvent::ConnectionStarted {
                        url: url.clone(),
                        token: HiddenToken(token.clone()),
                    });
                    let wrapped = intercept_auth_refusal(
                        note_person(scope.emit_server.clone(), last_person.clone()),
                        AuthRefused {
                            choice: $choice,
                            url: url.clone(),
                            token: token.clone(),
                            local: $local,
                        },
                        auth_refused_tx.clone(),
                        auth_retry_done.clone(),
                    );
                    start_connection(
                        url,
                        token,
                        &tab_id,
                        &mut sse_shutdown,
                        &mut active_client,
                        &shared_connection_id,
                        &last_desktop_theme_stamp,
                        &wrapped,
                        &sse_link,
                    );
                }};
            }

            // X-226: the server of an ended start counts as a stop until it ended.
            let cancel_bootstrap = |slot: &mut Option<tokio::task::JoinHandle<()>>| {
                if let Some(handle) = slot.take() {
                    stops.end_task(handle);
                }
            };

            // Ends the access switch that runs, for `$why`. The window learns it, so its access
            // panel does not wait on (X-170, X-194).
            macro_rules! stop_access_switch {
                ($why:expr) => {{
                    if let Some(ev) = access_run.stop($why) {
                        emit(ev);
                    }
                }};
            }

            let launch_bootstrap = |slot: &mut Option<tokio::task::JoinHandle<()>>,
                                    repo_dir: Option<PathBuf>,
                                    data_dir: Option<PathBuf>,
                                    access_mode: String,
                                    ui_handle: AppHandle<DesktopState>,
                                    emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync>,
                                    tx: tokio_mpsc::UnboundedSender<BootstrapResult>,
                                    number: u64| {
                if let Some(prev) = slot.take() {
                    stops.end_task(prev);
                }
                let stops = stops.clone();
                *slot = Some(tokio::spawn(async move {
                    let result = try_spawn_and_wait(
                        repo_dir.as_deref(),
                        data_dir.as_deref(),
                        Some(access_mode.as_str()),
                        false,
                        &stops,
                        &ui_handle,
                        &emit_srv,
                    )
                    .await;
                    let _ = tx.send((number, result));
                }));
            };

            let stop_browser_frames =
                |slot: &mut Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)>| {
                    if let Some((sd, handle)) = slot.take() {
                        let _ = sd.send(true);
                        handle.abort();
                    }
                };

            let stop_agy_polling =
                |slot: &mut Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)>| {
                    if let Some((sd, handle)) = slot.take() {
                        let _ = sd.send(true);
                        handle.abort();
                    }
                };

            // Initial connection / remembered server / auto-discovery & seamless local bootstrap
            let startup = resolve_startup_with(
                &cfg,
                &saved_store,
                |url, token| async move { probe_saved_server(&url, &token).await },
                || probe_local_server(cfg.data_dir.as_deref()),
            )
            .await;
            let mut saved_connection = startup.saved_connection;
            if let Some(fb) = startup.fallback {
                emit(BackendEvent::SavedServerFallback {
                    url: fb.url,
                    message: fb.message,
                    kept: fb.kept,
                });
            } else if let Some(ref saved) = saved_connection {
                emit(BackendEvent::SavedServerChanged {
                    url: Some(saved.url.clone()),
                });
            }
            match startup.target {
                StartupTarget::Explicit { url, token } => {
                    let choice = server_choice.next();
                    connect_to!(url, token, choice, false, true);
                }
                StartupTarget::Saved(saved) => {
                    let choice = server_choice.next();
                    connect_to!(saved.url, saved.token, choice, false, true);
                }
                StartupTarget::LocalRunning {
                    url,
                    token,
                    access_mode,
                } => {
                    if let Some(mode) = access_mode {
                        current_access_mode = mode.clone();
                        emit(BackendEvent::DetectedServerAccess { mode, url: None });
                    }
                    info!(url = %url, access = %current_access_mode, "Connected directly to running local Pi Pocket server");
                    let choice = server_choice.next();
                    connect_to!(url, token, choice, true, true);
                }
                StartupTarget::AutoSpawn => {
                    launch_bootstrap(
                        &mut bootstrap_task,
                        cfg.repo_dir.clone(),
                        cfg.data_dir.clone(),
                        current_access_mode.clone(),
                        ui.clone(),
                        emit_server.clone(),
                        bootstrap_tx.clone(),
                        server_choice.next(),
                    );
                }
                StartupTarget::Disconnected => {
                    emit_server(ServerEvent::Disconnected {
                        reason: "No running local Pi Pocket server found. Connect or start one."
                            .into(),
                    });
                }
            }

            // 6-second Omarchy desktop theme poll timer
            let mut theme_poll_interval = tokio::time::interval(Duration::from_secs(6));
            theme_poll_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Consume immediate first tick
            theme_poll_interval.tick().await;

            // Command dispatch + periodic desktop theme sync loop
            loop {
                tokio::select! {
                    Some((number, bootstrap_result)) = bootstrap_rx.recv() => {
                        let place = server_choice
                            .place(number, spawned_child.is_some() || watched_launcher.is_some());
                        if place != StartedServer::Connect {
                            // TR-18: the person chose another server after this start.
                            if let Some(stale) = bootstrap_result {
                                set_aside(
                                    place,
                                    stale.child,
                                    stale.url,
                                    &mut spawned_child,
                                    &mut spawned_url,
                                    &stops,
                                );
                            }
                            continue;
                        }
                        bootstrap_task = None;
                        if let Some(SpawnedServer { child, url, token, app_owned }) = bootstrap_result {
                            if let Some(prev) = watched_launcher.replace(watch_managed_child(
                                child,
                                number,
                                launcher_exit_tx.clone(),
                            )) {
                                stops.run(prev.shutdown());
                            }
                            managed_origin = Some((number, url.clone()));
                            server_app_owned.store(app_owned, Ordering::Relaxed);
                            connect_to!(url, token, number, true, true);
                        }
                    }
                    Some((number, run, outcome)) = access_switch_rx.recv() => {
                        let Some(switch_outcome) =
                            current_switch_outcome(&mut access_run, run, outcome, &stops)
                        else {
                            continue;
                        };
                        let place = server_choice
                            .place(number, spawned_child.is_some() || watched_launcher.is_some());
                        if place != StartedServer::Connect {
                            // TR-18: the person chose another server after this switch started.
                            if let AccessSwitch::Switched { child, url, .. } = switch_outcome {
                                set_aside(
                                    place,
                                    *child,
                                    url,
                                    &mut spawned_child,
                                    &mut spawned_url,
                                    &stops,
                                );
                            }
                            continue;
                        }
                        match switch_outcome {
                            AccessSwitch::Switched {
                                child,
                                url,
                                token,
                                mode,
                                app_owned,
                                keep,
                            } => {
                                // X-170: the working connection ends only now that the new
                                // server answers.
                                let choice = if keep { server_choice.next() } else { number };
                                if keep {
                                    stop_browser_frames(&mut browser_frames_task);
                                    stop_agy_polling(&mut agy_poll_task);
                                }
                                if let Some(prev) = watched_launcher.replace(watch_managed_child(
                                    *child,
                                    choice,
                                    launcher_exit_tx.clone(),
                                )) {
                                    stops.run(prev.shutdown());
                                }
                                managed_origin = Some((choice, url.clone()));
                                server_app_owned.store(app_owned, Ordering::Relaxed);
                                current_access_mode = mode.clone();
                                connect_to!(url.clone(), token, choice, true, true);
                                emit(BackendEvent::AccessModeSwitched {
                                    mode: mode.clone(),
                                    url: Some(url),
                                    message: format!(
                                        "Server access switched to {}",
                                        access_mode_label(&mode)
                                    ),
                                });
                            }
                            AccessSwitch::Failed {
                                mode,
                                message,
                                external_command,
                            } => {
                                emit(BackendEvent::AccessModeError {
                                    mode,
                                    message,
                                    external_command,
                                });
                            }
                        }
                    }
                    Some((number, result)) = local_start_rx.recv() => {
                        if local_running == Some(number) {
                            local_running = None;
                        }
                        let fresh = local_wait.as_ref().is_some_and(|w| {
                            w.number == number && w.base == server_choice.current()
                        });
                        if !fresh {
                            // Cancelled, or another server choice came after it: no switch,
                            // and the server of the start stops (X-171, CONN-FIX-7).
                            if let Ok(stale) = result {
                                stops.stop_child(stale.child);
                            }
                            continue;
                        }
                        let Some(wait) = local_wait.take() else {
                            continue;
                        };
                        bootstrap_task = None;
                        match result {
                            Ok(SpawnedServer { child, url, token, app_owned }) => {
                                // The local server answered: only now the working connection
                                // ends, by the path of a Connect try that answered (SF-01).
                                let choice = if wait.keep { server_choice.next() } else { wait.base };
                                attempts.cancel();
                                stop_access_switch!(SwitchStop::OtherChoice);
                                stop_browser_frames(&mut browser_frames_task);
                                stop_agy_polling(&mut agy_poll_task);
                                if let Some(prev) = watched_launcher.replace(watch_managed_child(
                                    child,
                                    choice,
                                    launcher_exit_tx.clone(),
                                )) {
                                    stops.run(prev.shutdown());
                                }
                                managed_origin = Some((choice, url.clone()));
                                server_app_owned.store(app_owned, Ordering::Relaxed);
                                connect_to!(url, token, choice, true, true);
                            }
                            Err(reason) => {
                                warn!("Local start failed; the open connection stays");
                                emit(BackendEvent::LocalStartFailed { reason });
                            }
                        }
                    }
                    Some(outcome) = probe_rx.recv() => {
                        match attempts.finish(outcome) {
                            Some(ConnectStep::Switch { url, token, person }) => {
                                if let Some(saved) = saved_store.save(&url, &token) {
                                    let saved_url = saved.url.clone();
                                    saved_connection = Some(saved);
                                    emit(BackendEvent::SavedServerChanged {
                                        url: Some(saved_url),
                                    });
                                }
                                if switch_names_other_person(
                                    &url,
                                    &token,
                                    person.as_deref(),
                                    active_client.as_ref(),
                                    last_person.lock().ok().and_then(|g| g.clone()).as_deref(),
                                ) {
                                    sse_link.reset();
                                }
                                end_local_start(
                                    &mut bootstrap_task,
                                    &mut local_running,
                                    &mut local_start_rx,
                                    &stops,
                                )
                                .await;
                                cancel_bootstrap(&mut bootstrap_task);
                                stop_access_switch!(SwitchStop::OtherChoice);
                                let choice = server_choice.next();
                                stop_browser_frames(&mut browser_frames_task);
                                stop_agy_polling(&mut agy_poll_task);
                                abort_dictation(&mut dictation_task);
                                stop_assistant_turn(&mut assistant_turn_task);
                                speech_coordinator.stop();
                                server_app_owned.store(false, Ordering::Relaxed);
                                connect_to!(url, token, choice, false, true);
                            }
                            Some(ConnectStep::Failed { url, token, reason }) => {
                                if reason == pp_protocol::sse::AUTH_REFUSED_REASON
                                    && saved_connection
                                        .as_ref()
                                        .is_some_and(|s| s.same_origin(&url) && s.token == token.trim())
                                {
                                    warn!(
                                        url = %url,
                                        "Saved server refused the saved access key; clearing saved connection"
                                    );
                                    saved_store.clear();
                                    saved_connection = None;
                                    emit(BackendEvent::SavedServerChanged { url: None });
                                }
                                warn!("Connect try failed; the open connection stays");
                                emit(BackendEvent::ConnectProbeFailed { url, reason });
                            }
                            None => {}
                        }
                    }
                    Some(exit) = launcher_exit_rx.recv() => {
                        if watched_launcher
                            .as_ref()
                            .is_some_and(|w| w.choice() == exit.choice)
                        {
                            watched_launcher = None;
                        }
                        if server_choice.place(exit.choice, false) == StartedServer::Connect {
                            on_launcher_stopped(
                                exit,
                                &mut sse_shutdown,
                                &mut active_client,
                                Some(&ui),
                                &scope.emit_server,
                            );
                        }
                    }
                    Some(refused) = auth_refused_rx.recv() => {
                        if server_choice.place(refused.choice, false) != StartedServer::Connect {
                            continue;
                        }
                        match resolve_auth_refusal(
                            &refused,
                            cfg.data_dir.as_deref(),
                            &auth_retry_done,
                        ) {
                            AuthRecovery::Reconnect { url, token } => {
                                connect_to!(url, token, refused.choice, true, false);
                            }
                            AuthRecovery::OpenConnect { url } => {
                                if saved_connection
                                    .as_ref()
                                    .is_some_and(|s| s.same_origin(&refused.url))
                                {
                                    warn!(
                                        url = %refused.url,
                                        "Server refused access key on event stream; clearing saved connection"
                                    );
                                    saved_store.clear();
                                    saved_connection = None;
                                    emit(BackendEvent::SavedServerChanged { url: None });
                                }
                                if let Some(sd) = sse_shutdown.take() {
                                    let _ = sd.send(true);
                                }
                                active_client = None;
                                (scope.emit_server)(ServerEvent::Disconnected {
                                    reason: pp_protocol::sse::AUTH_REFUSED_REASON.to_string(),
                                });
                                open_connect_sheet(&ui, url);
                            }
                        }
                    }
                    _ = theme_poll_interval.tick(), if desktop_theme_polling => {
                        if let Some(client) = active_client.clone() {
                            let emit_poll = scope.emit_server.clone();
                            let stamps = last_desktop_theme_stamp.clone();
                            tokio::spawn(async move {
                                if let Ok(resp) = client.get_desktop_theme().await {
                                    let new_stamp = resp.theme.as_ref().map(|t| t.stamp.clone());
                                    let changed = stamps
                                        .lock()
                                        .ok()
                                        .map(|mut g| {
                                            if *g != new_stamp {
                                                *g = new_stamp;
                                                true
                                            } else {
                                                false
                                            }
                                        })
                                        .unwrap_or(true);
                                    if changed {
                                        emit_poll(ServerEvent::DesktopThemeLoaded(resp.theme));
                                    }
                                }
                            });
                        }
                    }
                    maybe_cmd = cmd_rx.recv() => {
                        let Some(cmd) = maybe_cmd else {
                            break;
                        };
                        match cmd {
                            BackendCommand::App(AppAction::Connect { url, token }) => {
                                let token = token_for_connect(
                                    &url,
                                    token,
                                    active_client.as_ref(),
                                    saved_connection.as_ref(),
                                );
                                attempts.cancel();
                                if switch_names_other_person(
                                    &url,
                                    &token,
                                    None,
                                    active_client.as_ref(),
                                    last_person.lock().ok().and_then(|g| g.clone()).as_deref(),
                                ) {
                                    sse_link.reset();
                                }
                                end_local_start(
                                    &mut bootstrap_task,
                                    &mut local_running,
                                    &mut local_start_rx,
                                    &stops,
                                )
                                .await;
                                cancel_bootstrap(&mut bootstrap_task);
                                stop_access_switch!(SwitchStop::OtherChoice);
                                let choice = server_choice.next();
                                stop_browser_frames(&mut browser_frames_task);
                                stop_agy_polling(&mut agy_poll_task);
                                abort_dictation(&mut dictation_task);
                                stop_assistant_turn(&mut assistant_turn_task);
                                speech_coordinator.stop();
                                server_app_owned.store(false, Ordering::Relaxed);
                                connect_to!(url, token, choice, false, true);
                            }
                            cmd @ (BackendCommand::SetAppUpdateChecks { .. }
                            | BackendCommand::CheckAppUpdate
                            | BackendCommand::ApplyAppUpdate { .. }) => {
                                app_updater.handle(cmd);
                            }
                            BackendCommand::StopServersForQuit { done } => {
                                // CONN-FIX-7b: the app quits; the end of the loop stops the
                                // servers of this app.
                                quit_done = Some(done);
                                break;
                            }
                            BackendCommand::TryConnect { url, token } => {
                                let token = token_for_connect(
                                    &url,
                                    token.0,
                                    active_client.as_ref(),
                                    saved_connection.as_ref(),
                                );
                                // X-171: the local start ends; its server stops.
                                local_wait = None;
                                end_local_start(
                                    &mut bootstrap_task,
                                    &mut local_running,
                                    &mut local_start_rx,
                                    &stops,
                                )
                                .await;
                                stop_access_switch!(SwitchStop::ConnectDialog);
                                attempts.try_connect(url, token, probe_tx.clone());
                            }
                            BackendCommand::CancelConnect => {
                                attempts.cancel();
                                // X-171: the local start ends, and the server that it spawned
                                // stops with its process tree. The working connection stays.
                                local_wait = None;
                                end_local_start(
                                    &mut bootstrap_task,
                                    &mut local_running,
                                    &mut local_start_rx,
                                    &stops,
                                )
                                .await;
                                stop_access_switch!(SwitchStop::ConnectDialog);
                            }
                            BackendCommand::ForgetSavedServer => {
                                saved_store.clear();
                                saved_connection = None;
                                emit(BackendEvent::SavedServerChanged { url: None });
                            }
                            BackendCommand::App(AppAction::SpawnLocalServer) => {
                                attempts.cancel();
                                // X-161: with a working connection, nothing of it ends before
                                // the local server answers.
                                let keep = active_client.is_some()
                                    && shared_connection_id
                                        .lock()
                                        .is_ok_and(|g| g.is_some());
                                // X-206: an access switch that runs stops first, kept or not.
                                let begin = begin_local_start(&mut access_run, keep);
                                let switch_stopped = begin.switch_ended.is_some();
                                if let Some(ev) = begin.switch_ended {
                                    emit(ev);
                                }
                                if begin.leave_tasks {
                                    stop_browser_frames(&mut browser_frames_task);
                                    stop_agy_polling(&mut agy_poll_task);
                                    abort_dictation(&mut dictation_task);
                                    stop_assistant_turn(&mut assistant_turn_task);
                                    speech_coordinator.stop();
                                }
                                // X-251: a start whose result waits still runs.
                                let running = start_runs(
                                    bootstrap_task.as_ref(),
                                    local_running,
                                    !local_start_rx.is_empty(),
                                );
                                // CONN-FIX-7: a server that this app stops now (also the server
                                // of the switch that just stopped) is not one to connect to.
                                let stopping = stops.running() > 0 || switch_stopped;
                                let press = plan_start_press(running, local_running, stopping, || {
                                    probe_local_server(cfg.data_dir.as_deref())
                                })
                                .await;
                                if let StartPress::Found { url, token, access } = press {
                                    if let Some(mode) = access {
                                        current_access_mode = mode.clone();
                                        emit(BackendEvent::DetectedServerAccess {
                                            mode,
                                            url: None,
                                        });
                                    }
                                    local_wait = None;
                                    cancel_bootstrap(&mut bootstrap_task);
                                    stop_browser_frames(&mut browser_frames_task);
                                    stop_agy_polling(&mut agy_poll_task);
                                    abort_dictation(&mut dictation_task);
                                    stop_assistant_turn(&mut assistant_turn_task);
                                    speech_coordinator.stop();
                                    let choice = server_choice.next();
                                    server_app_owned.store(false, Ordering::Relaxed);
                                    connect_to!(url, token, choice, true, true);
                                } else if let StartPress::Join(number) = press {
                                    // A start of the person runs: wait for it again.
                                    let base = if keep {
                                        server_choice.current()
                                    } else {
                                        server_choice.next()
                                    };
                                    local_wait = Some(LocalWait { number, base, keep });
                                } else if press == StartPress::AlreadyStarting {
                                    emit_server(ServerEvent::Notice(NoticeEvent {
                                        level: "info".into(),
                                        link: None,
                                        message: "Local Pi Pocket server is already starting…"
                                            .into(),
                                        server_origin: None,
                                    }));
                                } else {
                                    if !keep {
                                        shutdown_any_child(
                                            &mut watched_launcher,
                                            &mut spawned_child,
                                        )
                                        .await;
                                    }
                                    local_seq = local_seq.wrapping_add(1);
                                    let number = local_seq;
                                    let base = if keep {
                                        server_choice.current()
                                    } else {
                                        server_choice.next()
                                    };
                                    let failure = Arc::new(Mutex::new(None));
                                    let start_emit =
                                        local_start_emit(emit_server.clone(), keep, failure.clone());
                                    let repo_dir = cfg.repo_dir.clone();
                                    let data_dir = cfg.data_dir.clone();
                                    let access_mode = current_access_mode.clone();
                                    let ui_handle = ui.clone();
                                    let tx = local_start_tx.clone();
                                    let start_stops = stops.clone();
                                    cancel_bootstrap(&mut bootstrap_task);
                                    bootstrap_task = Some(tokio::spawn(async move {
                                        let result = try_spawn_and_wait(
                                            repo_dir.as_deref(),
                                            data_dir.as_deref(),
                                            Some(access_mode.as_str()),
                                            keep,
                                            &start_stops,
                                            &ui_handle,
                                            &start_emit,
                                        )
                                        .await
                                        .ok_or_else(|| local_start_failure(&failure));
                                        let _ = tx.send((number, result));
                                    }));
                                    local_running = Some(number);
                                    local_wait = Some(LocalWait { number, base, keep });
                                }
                            }
                            BackendCommand::SwitchAccessMode { mode } => {
                                if !is_valid_access_mode(&mode) {
                                    emit(BackendEvent::AccessModeError {
                                        mode: mode.clone(),
                                        message: format!("Unsupported access mode: {mode}"),
                                        external_command: None,
                                    });
                                    continue;
                                }
                                let previous_mode =
                                    std::mem::replace(&mut current_access_mode, mode.clone());
                                attempts.cancel();
                                local_wait = None;
                                local_running = None;
                                cancel_bootstrap(&mut bootstrap_task);
                                access_run.stop(SwitchStop::Replaced);
                                // A connection works; it is to another server than the managed
                                // one, or no local server runs: it stays until the new server
                                // answers (X-170, X-193, the SF-01 rule).
                                let working = active_client.is_some()
                                    && shared_connection_id.lock().is_ok_and(|g| g.is_some());
                                let managed_url = stopped_server_url(
                                    managed_origin.as_ref(),
                                    watched_launcher.as_ref().map(|w| w.choice()),
                                    spawned_child.as_ref().and(spawned_url.as_deref()),
                                );
                                let keeps_other = keeps_other_connection(
                                    working,
                                    connected_local,
                                    scope.url.as_deref(),
                                    managed_url,
                                );

                                if let Some(old_child) =
                                    take_any_child(&mut watched_launcher, &mut spawned_child)
                                {
                                    let keep = keeps_other;
                                    if keep {
                                        current_access_mode = previous_mode;
                                    } else {
                                        scope.end_widgets();
                                        stop_browser_frames(&mut browser_frames_task);
                                        stop_agy_polling(&mut agy_poll_task);
                                        abort_dictation(&mut dictation_task);
                                        stop_assistant_turn(&mut assistant_turn_task);
                                        speech_coordinator.stop();
                                    }
                                    leave_connection(keep, &mut sse_shutdown, &mut active_client);

                                    let repo_dir = cfg.repo_dir.clone();
                                    let data_dir = cfg.data_dir.clone();
                                    let ui_handle = ui.clone();
                                    let emit_srv = emit_server.clone();
                                    let tx = access_switch_tx.clone();
                                    let number = if keep {
                                        server_choice.current()
                                    } else {
                                        server_choice.next()
                                    };
                                    let start_mode = mode.clone();
                                    let run_mode = mode.clone();
                                    let start_stops = stops.clone();
                                    let run_stops = stops.clone();
                                    // X-226: a switch that stops before its task ran still
                                    // stops the old server, counted.
                                    let old_server = OldServer::new(old_child, stops.clone());
                                    let run = access_run.next_run();
                                    let task = tokio::spawn(async move {
                                        let start = |emit: EmitServer| async move {
                                            try_spawn_and_wait(
                                                repo_dir.as_deref(),
                                                data_dir.as_deref(),
                                                Some(start_mode.as_str()),
                                                keep,
                                                &start_stops,
                                                &ui_handle,
                                                &emit,
                                            )
                                            .await
                                        };
                                        let outcome = restart_in_access_mode(
                                            old_server.take(),
                                            start,
                                            mode,
                                            keep,
                                            run_stops,
                                            emit_srv,
                                        )
                                        .await;
                                        let _ = tx.send((number, run, outcome));
                                    });
                                    access_run.start(task, run_mode, keep);
                                } else if cfg.url.is_none()
                                    && (stops.running() > 0
                                        || probe_local_server(cfg.data_dir.as_deref())
                                            .await
                                            .is_none())
                                {
                                    // No local server runs, or only one that this app stops
                                    // now (CONN-FIX-7): start one in the chosen mode. The start
                                    // waits for the stop.
                                    let keep = working;
                                    if keep {
                                        current_access_mode = previous_mode;
                                    } else {
                                        scope.end_widgets();
                                        stop_browser_frames(&mut browser_frames_task);
                                        stop_agy_polling(&mut agy_poll_task);
                                        abort_dictation(&mut dictation_task);
                                        stop_assistant_turn(&mut assistant_turn_task);
                                        speech_coordinator.stop();
                                    }
                                    leave_connection(keep, &mut sse_shutdown, &mut active_client);

                                    let repo_dir = cfg.repo_dir.clone();
                                    let data_dir = cfg.data_dir.clone();
                                    let ui_handle = ui.clone();
                                    let emit_srv = emit_server.clone();
                                    let tx = access_switch_tx.clone();
                                    let number = if keep {
                                        server_choice.current()
                                    } else {
                                        server_choice.next()
                                    };
                                    let start_mode = mode.clone();
                                    let run_mode = mode.clone();
                                    let start_stops = stops.clone();
                                    let run = access_run.next_run();
                                    let task = tokio::spawn(async move {
                                        let start = |emit: EmitServer| async move {
                                            try_spawn_and_wait(
                                                repo_dir.as_deref(),
                                                data_dir.as_deref(),
                                                Some(start_mode.as_str()),
                                                keep,
                                                &start_stops,
                                                &ui_handle,
                                                &emit,
                                            )
                                            .await
                                        };
                                        let outcome =
                                            start_in_access_mode(start, mode, keep, emit_srv).await;
                                        let _ = tx.send((number, run, outcome));
                                    });
                                    access_run.start(task, run_mode, keep);
                                } else {
                                    let cli_cmd = format!("pi-pocket --access {mode}");
                                    emit(BackendEvent::AccessModeError {
                                        mode: mode.clone(),
                                        message: format!(
                                            "This Pi Pocket server was started outside Desktop (not managed by this window). Restart it externally with `{cli_cmd}` to switch to {} mode.",
                                            access_mode_label(&mode)
                                        ),
                                        external_command: Some(cli_cmd),
                                    });
                                }
                            }
                            BackendCommand::SetDesktopThemePolling { enabled } => {
                                desktop_theme_polling = enabled;
                                if enabled && let Some(client) = active_client.clone() {
                                    let emit_poll = scope.emit_server.clone();
                                    let stamps = last_desktop_theme_stamp.clone();
                                    tokio::spawn(async move {
                                        if let Ok(resp) = client.get_desktop_theme().await {
                                            if let Ok(mut g) = stamps.lock() {
                                                *g = resp.theme.as_ref().map(|t| t.stamp.clone());
                                            }
                                            emit_poll(ServerEvent::DesktopThemeLoaded(resp.theme));
                                        }
                                    });
                                }
                            }
                            BackendCommand::StopBrowserFrames => {
                                stop_browser_frames(&mut browser_frames_task);
                            }
                            BackendCommand::StartBrowserFrames { conv_id } => {
                                stop_browser_frames(&mut browser_frames_task);
                                let Some(client) = active_client.clone() else {
                                    continue;
                                };
                                let (sd_tx, sd_rx) = watch::channel(false);
                                let emit_frames = scope.emit.clone();
                                let handle = cmd_panels::spawn_browser_frames(
                                    client,
                                    conv_id,
                                    sd_rx,
                                    emit_frames,
                                );
                                browser_frames_task = Some((sd_tx, handle));
                            }
                            BackendCommand::StopAgyPolling => {
                                stop_agy_polling(&mut agy_poll_task);
                            }
                            BackendCommand::StartAgyPolling { conv_id, run_id } => {
                                stop_agy_polling(&mut agy_poll_task);
                                let Some(client) = active_client.clone() else {
                                    continue;
                                };
                                let (sd_tx, sd_rx) = watch::channel(false);
                                let emit_agy = scope.emit.clone();
                                let handle = cmd_agy::spawn_agy_polling(
                                    client,
                                    conv_id,
                                    run_id,
                                    sd_rx,
                                    emit_agy,
                                );
                                agy_poll_task = Some((sd_tx, handle));
                            }
                            BackendCommand::StartDictation { session_id } => {
                                abort_dictation(&mut dictation_task);
                                let Some(client) = active_client.clone() else {
                                    emit(BackendEvent::DictationError {
                                        session_id,
                                        message: "Not connected to a Pi Pocket server.".into(),
                                    });
                                    emit(BackendEvent::DictationEnded { session_id });
                                    continue;
                                };
                                let (ctrl_tx, ctrl_rx) = tokio_mpsc::unbounded_channel();
                                let emit_dict = scope.emit.clone();
                                let backend: Arc<dyn crate::dictation::capture::AudioCaptureBackend> =
                                    Arc::new(crate::dictation::capture::RuneAudioCapture);
                                let handle = tokio::spawn(crate::dictation::run_dictation_session(
                                    session_id,
                                    client,
                                    backend,
                                    ctrl_rx,
                                    emit_dict,
                                ));
                                dictation_task = Some((session_id, ctrl_tx, handle));
                            }
                            BackendCommand::StopDictation { session_id } => {
                                if let Some((active_id, ctrl_tx, _)) = dictation_task.as_ref()
                                    && *active_id == session_id
                                {
                                    let _ = ctrl_tx.send(crate::dictation::DictationControl::Stop);
                                }
                            }
                            BackendCommand::AbortDictation { session_id } => {
                                if let Some((active_id, _, _)) = dictation_task.as_ref()
                                    && *active_id == session_id
                                {
                                    abort_dictation(&mut dictation_task);
                                }
                            }
                            BackendCommand::AssistantAsk {
                                turn_seq,
                                text,
                                request_id,
                                visible,
                            } => {
                                stop_assistant_turn(&mut assistant_turn_task);
                                let Some(client) = active_client.clone() else {
                                    emit(BackendEvent::AssistantAskFailed {
                                        turn_seq,
                                        status: None,
                                        error: "Not connected to a Pi Pocket server.".into(),
                                    });
                                    continue;
                                };
                                let (cancel_tx, cancel_rx) = watch::channel(false);
                                let emit_turn = scope.emit.clone();
                                let handle = tokio::spawn(super::cmd_assistant::run_assistant_turn(
                                    turn_seq,
                                    text,
                                    request_id,
                                    visible,
                                    client,
                                    cancel_rx,
                                    emit_turn,
                                ));
                                assistant_turn_task = Some((turn_seq, cancel_tx, handle));
                            }
                            BackendCommand::StopAssistantTurn { turn_seq } => {
                                if let Some((active_seq, _, _)) = assistant_turn_task.as_ref()
                                    && (*active_seq == turn_seq || turn_seq == 0)
                                {
                                    stop_assistant_turn(&mut assistant_turn_task);
                                }
                            }
                            BackendCommand::AssistantPrepareSpeech => {
                                if let Some(client) = active_client.clone() {
                                    speech_coordinator.handle(
                                        client,
                                        scope.emit.clone(),
                                        crate::speech::SpeechCommand::Prepare,
                                    );
                                }
                            }
                            BackendCommand::AssistantPrefetchSpeech { text } => {
                                if let Some(client) = active_client.clone() {
                                    speech_coordinator.handle(
                                        client,
                                        scope.emit.clone(),
                                        crate::speech::SpeechCommand::Prefetch { text },
                                    );
                                }
                            }
                            BackendCommand::AssistantSpeak {
                                turn_seq,
                                utterance_id,
                                text,
                                queue,
                            } => {
                                if let Some(client) = active_client.clone() {
                                    speech_coordinator.handle(
                                        client,
                                        scope.emit.clone(),
                                        crate::speech::SpeechCommand::Speak {
                                            turn_seq,
                                            utterance_id,
                                            text,
                                            queue,
                                        },
                                    );
                                } else {
                                    emit(BackendEvent::AssistantSpeechFailed {
                                        turn_seq,
                                        utterance_id,
                                        error: "Not connected to a Pi Pocket server.".into(),
                                    });
                                }
                            }
                            BackendCommand::AssistantStopSpeech => {
                                speech_coordinator.stop();
                            }
                            BackendCommand::App(AppAction::SwitchSession(id)) => {
                                switch_seq += 1;
                                switch_session(
                                    active_client.clone(),
                                    id,
                                    switch_seq,
                                    &sse_link,
                                    &shared_connection_id,
                                );
                            }
                            BackendCommand::Resync => {
                                connect::resync(
                                    active_client.is_some(),
                                    &sse_link,
                                    &shared_connection_id,
                                );
                            }
                            BackendCommand::Widget { scope: grant, ticket, request } => {
                                scope.run_widget(&mut ordered, active_client.clone(), grant, ticket, request);
                            }
                            BackendCommand::SignOut => {
                                scope.end_widgets();
                                saved_store.clear();
                                saved_connection = None;
                                emit(BackendEvent::SavedServerChanged { url: None });
                                abort_dictation(&mut dictation_task);
                                stop_assistant_turn(&mut assistant_turn_task);
                                speech_coordinator.stop();
                                super::cmd_account::sign_out_worker(active_client.take(), sse_shutdown.take(), &sse_link, &shared_connection_id, &scope.emit, &scope.emit_server);
                            }
                            other => {
                                let Some(client) = active_client.clone() else {
                                    if let Some(event) = super::cmd_design::offline(&other) {
                                        (scope.emit)(event);
                                    } else if let Some(event) = super::cmd_sessions::offline(&other) {
                                        (scope.emit)(event);
                                    } else if let BackendCommand::App(AppAction::LoadChanges(id)) = &other {
                                        (scope.emit)(BackendEvent::ChangesLoadFailed {
                                            conv_id: *id,
                                            error: "Not connected to a Pi Pocket server".into(),
                                        });
                                    } else if let BackendCommand::App(AppAction::ViewFile { id, request_id, .. }) = &other {
                                        (scope.emit_server)(ServerEvent::FileViewed {
                                            conversation_id: *id,
                                            request_id: *request_id,
                                            result: Err("Not connected to a Pi Pocket server".into()),
                                        });
                                    } else if !other.is_passive() {
                                        emit_server(ServerEvent::ActionError(
                                            "Not connected to a Pi Pocket server".into(),
                                        ));
                                    }
                                    continue;
                                };
                                let conn_id = shared_connection_id
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.clone());
                                let emit_ev = scope.emit.clone();
                                let emit_srv = scope.emit_server.clone();
                                let bg_map = bg_attempt_ids.clone();
                                let seq = subscription_seqs.next(&other).unwrap_or(switch_seq);
                                let guard_update = server_app_owned.load(Ordering::Relaxed)
                                    && matches!(other, BackendCommand::ApplyUpdates { .. });
                                let lane = order::lane_of(&other);
                                ordered.run(lane, async move {
                                    if guard_update
                                        && let Some(reason) =
                                            blocked_app_owned_update(&client, &emit_srv).await
                                    {
                                        warn!("{reason}");
                                        emit_srv(ServerEvent::ActionError(reason));
                                        return;
                                    }
                                    execute_command(
                                        client, conn_id, seq, bg_map, other,
                                        &emit_ev, &emit_srv,
                                    )
                                    .await;
                                });
                            }
                        }
                    }
                }
            }

            drop(ordered);
            attempts.cancel();
            stop_browser_frames(&mut browser_frames_task);
            stop_agy_polling(&mut agy_poll_task);
            abort_dictation(&mut dictation_task);
            stop_assistant_turn(&mut assistant_turn_task);
            speech_coordinator.stop();
            if let Some(sd) = sse_shutdown.take() {
                let _ = sd.send(true);
            }
            // CONN-FIX-7, CONN-FIX-7b: every start that runs, and every server that this app
            // started, stops with its process tree. A server that the app found stays.
            let tasks = bootstrap_task.take().into_iter().chain(access_run.task.take()).collect();
            let managed = take_any_child(&mut watched_launcher, &mut spawned_child)
                .into_iter()
                .chain(take_any_child(&mut watched_launcher, &mut spawned_child))
                .collect();
            let queued = || {
                let mut servers = Vec::new();
                while let Ok((_, result)) = local_start_rx.try_recv() {
                    servers.extend(result.ok().map(|server| server.child));
                }
                while let Ok((_, result)) = bootstrap_rx.try_recv() {
                    servers.extend(result.map(|server| server.child));
                }
                while let Ok((_, _, outcome)) = access_switch_rx.try_recv() {
                    if let AccessSwitch::Switched { child, .. } = outcome {
                        servers.push(*child);
                    }
                }
                servers
            };
            stop_for_quit(tasks, queued, managed, &stops).await;
            if let Some(done) = quit_done {
                done.set();
            }
        });
    });
}

type Emit = Arc<dyn Fn(BackendEvent) + Send + Sync>;
type EmitServer = Arc<dyn Fn(ServerEvent) + Send + Sync>;

/// Passes every event to `emit_srv` and keeps the person of each `hello` in `last_person`.
fn note_person(emit_srv: EmitServer, last_person: Arc<Mutex<Option<String>>>) -> EmitServer {
    Arc::new(move |ev: ServerEvent| {
        if let ServerEvent::Hello(hello) = &ev
            && let Ok(mut person) = last_person.lock()
        {
            *person = Some(hello.user.id.clone());
        }
        emit_srv(ev);
    })
}

/// The emits of the current connection (ST-14, TR-12).
///
/// Each connection has a number. Its command tasks, queues, polls and stream get emits that send
/// only while that number is the current one. A send holds the number's lock, so once
/// [`ConnectionScope::begin`] returns, no event of an older connection can reach the window: a
/// slow answer of the server that the person left is dropped.
pub(super) struct ConnectionScope {
    current: Arc<Mutex<widgets::ActiveConnection>>,
    base: Emit,
    app_owned: Arc<AtomicBool>,
    /// The address of the current connection.
    url: Option<String>,
    /// Sends `BackendEvent`s of the current connection.
    pub(super) emit: Emit,
    /// Sends `ServerEvent`s of the current connection (with the X-01 update guard).
    pub(super) emit_server: EmitServer,
}

impl ConnectionScope {
    pub(super) fn new(base: Emit, app_owned: Arc<AtomicBool>, link: pp_protocol::sse::SseLink) -> Self {
        let current = Arc::new(Mutex::new(widgets::ActiveConnection::new(link)));
        let (emit, emit_server) = Self::emits(&current, 0, None, &base, &app_owned);
        Self {
            current,
            base,
            app_owned,
            url: None,
            emit,
            emit_server,
        }
    }

    /// Starts the scope of a new connection to `url`. Returns `true` when `url` is another server
    /// than the one of the connection before.
    pub(super) fn begin(&mut self, url: &str) -> bool {
        let number = {
            let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
            current.end();
            current.number += 1;
            current.number
        };
        let origin = super::server_origin_of(url);
        (self.emit, self.emit_server) =
            Self::emits(&self.current, number, origin, &self.base, &self.app_owned);
        let other = self.url.as_deref().is_some_and(|before| {
            pp_state::normalize_server_url(before) != pp_state::normalize_server_url(url)
        });
        self.url = Some(url.to_string());
        other
    }

    fn emits(
        current: &Arc<Mutex<widgets::ActiveConnection>>,
        number: u64,
        origin: Option<String>,
        base: &Emit,
        app_owned: &Arc<AtomicBool>,
    ) -> (Emit, EmitServer) {
        let emit: Emit = {
            let current = current.clone();
            let base = base.clone();
            Arc::new(move |ev: BackendEvent| {
                let mut current = current.lock().unwrap_or_else(|e| e.into_inner());
                if current.number == number && let Some(ev) = current.observe(ev) {
                    base(ev);
                }
            })
        };
        let emit_server: EmitServer = {
            let emit = emit.clone();
            let owned = app_owned.clone();
            Arc::new(move |ev: ServerEvent| {
                let ev = super::tag_server_notice(ev, &origin);
                let ev = if owned.load(Ordering::Relaxed) {
                    guard_app_owned_update_event(ev)
                } else {
                    ev
                };
                emit(BackendEvent::Server(ev));
            })
        };
        (emit, emit_server)
    }
}

#[cfg(test)]
mod connfix3_tests {
    use super::*;

    fn notice(level: &str, message: &str) -> ServerEvent {
        ServerEvent::Notice(NoticeEvent {
            level: level.into(),
            link: None,
            message: message.into(),
            server_origin: None,
        })
    }

    fn collect() -> (Arc<Mutex<Vec<String>>>, EmitServer) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let out = seen.clone();
        let emit: EmitServer = Arc::new(move |ev: ServerEvent| {
            out.lock().unwrap().push(format!("{ev:?}"));
        });
        (seen, emit)
    }

    /// X-161: the events of a local start that keeps a working connection end no part of it:
    /// no `Disconnected` and no notice goes out; the reason of the failure is kept once.
    #[test]
    fn connfix3_x161_local_start_with_a_working_connection_sends_no_disconnect() {
        let (seen, emit) = collect();
        let failure = Arc::new(Mutex::new(None));
        let start = local_start_emit(emit, true, failure.clone());
        start(notice("info", "Starting Pi Pocket server 1.0 (bundled, Local)…"));
        start(notice("error", "Timed out waiting for Pi Pocket server (Local) to start"));
        start(ServerEvent::Disconnected {
            reason: "Timed out waiting for Pi Pocket server (Local) to start".into(),
        });
        assert!(seen.lock().unwrap().is_empty(), "{:?}", seen.lock().unwrap());
        assert_eq!(
            local_start_failure(&failure),
            "Timed out waiting for Pi Pocket server (Local) to start"
        );
    }

    /// With no working connection, the progress notices show as before; the failure goes once,
    /// as `LocalStartFailed`, which the window shows as before.
    #[test]
    fn connfix3_x161_local_start_with_no_connection_keeps_its_progress_notices() {
        let (seen, emit) = collect();
        let failure = Arc::new(Mutex::new(None));
        let start = local_start_emit(emit, false, failure.clone());
        start(notice("info", "Starting Pi Pocket server 1.0 (bundled, Local)…"));
        start(notice("error", "Failed to spawn local Pi Pocket server"));
        start(ServerEvent::Disconnected {
            reason: "Failed to spawn local Pi Pocket server".into(),
        });
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert!(seen[0].contains("Starting Pi Pocket server"));
        assert_eq!(
            local_start_failure(&failure),
            "Failed to spawn local Pi Pocket server"
        );
        assert_eq!(
            local_start_failure(&Mutex::new(None)),
            "The local Pi Pocket server did not start."
        );
    }
}

#[cfg(test)]
mod connfix4_tests {
    use super::*;

    fn collect() -> (Arc<Mutex<Vec<String>>>, EmitServer) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let out = seen.clone();
        let emit: EmitServer = Arc::new(move |ev: ServerEvent| {
            out.lock().unwrap().push(format!("{ev:?}"));
        });
        (seen, emit)
    }

    fn progress(emit: &EmitServer) {
        emit(ServerEvent::Notice(NoticeEvent {
            level: "info".into(),
            link: None,
            message: "Starting Pi Pocket server 1.0 (bundled, LAN)…".into(),
            server_origin: None,
        }));
    }

    fn fail(emit: &EmitServer, reason: &str) {
        emit(ServerEvent::Notice(NoticeEvent {
            level: "error".into(),
            link: None,
            message: reason.into(),
            server_origin: None,
        }));
        emit(ServerEvent::Disconnected {
            reason: reason.into(),
        });
    }

    /// A process that stands in for a started server: it runs until its input closes.
    #[cfg(unix)]
    fn stand_in_child() -> tokio::process::Child {
        tokio::process::Command::new("cat")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("cat starts")
    }

    /// X-170: with a working remote connection, the access switch ends nothing of it while the
    /// local server starts: the event stream and the client stay, and no event of the start
    /// reaches the window. The server that answers comes back for the switch.
    #[cfg(unix)]
    #[tokio::test]
    async fn connfix4_x170_access_switch_keeps_remote_until_local_answers() {
        let (sd_tx, sd_rx) = watch::channel(false);
        let mut sse_shutdown = Some(sd_tx);
        let mut active_client = Some(PocketClient::new("http://127.0.0.1:4001", "tok-a").unwrap());
        assert!(!leave_connection(true, &mut sse_shutdown, &mut active_client));
        assert!(sse_shutdown.is_some(), "X-170: the event stream of A stays");
        assert!(!*sd_rx.borrow(), "X-170: the stream of A gets no stop");
        assert!(active_client.is_some(), "X-170: the client of A stays");

        let (seen, emit) = collect();
        let outcome = start_in_access_mode(
            |emit: EmitServer| async move {
                progress(&emit);
                Some(SpawnedServer {
                    child: stand_in_child(),
                    url: "http://127.0.0.1:8787".into(),
                    token: "tok-local".into(),
                    app_owned: true,
                })
            },
            "lan".into(),
            true,
            emit,
        )
        .await;
        let AccessSwitch::Switched { url, mode, keep, .. } = outcome else {
            panic!("the server answered: a switch");
        };
        assert_eq!((url.as_str(), mode.as_str(), keep), ("http://127.0.0.1:8787", "lan", true));
        assert!(
            seen.lock().unwrap().is_empty(),
            "X-170: no notice of the start while A works: {:?}",
            seen.lock().unwrap()
        );

        // With no working connection, the present behavior stays: the connection ends at once.
        assert!(leave_connection(false, &mut sse_shutdown, &mut active_client));
        assert!(sse_shutdown.is_none() && active_client.is_none());
        assert!(*sd_rx.borrow(), "the stream gets its stop");
    }

    /// X-170: a failed start with a working connection sends no `Disconnected` and no error
    /// notice (A stays); the access error says why, in words for a person.
    #[tokio::test]
    async fn connfix4_x170_failed_access_switch_stays_on_remote() {
        let (seen, emit) = collect();
        let outcome = start_in_access_mode(
            |emit: EmitServer| async move {
                progress(&emit);
                fail(&emit, "Timed out waiting for Pi Pocket server (LAN) to start");
                None
            },
            "lan".into(),
            true,
            emit,
        )
        .await;
        assert!(
            seen.lock().unwrap().is_empty(),
            "X-170: no Disconnected and no notice reach the window: {:?}",
            seen.lock().unwrap()
        );
        let AccessSwitch::Failed { mode, message, .. } = outcome else {
            panic!("the start failed");
        };
        assert_eq!(mode, "lan");
        assert_eq!(
            message,
            "Failed to start Pi Pocket server in LAN mode. Timed out waiting for Pi Pocket \
             server (LAN) to start. The current server stays connected."
        );

        // A raw transport error (a failed download names its address) becomes readable.
        let (_seen, emit) = collect();
        let outcome = start_in_access_mode(
            |emit: EmitServer| async move {
                fail(
                    &emit,
                    "error sending request for url (https://registry.example/pi-pocket.tgz)",
                );
                None
            },
            "lan".into(),
            true,
            emit,
        )
        .await;
        let AccessSwitch::Failed { message, .. } = outcome else {
            panic!("the start failed");
        };
        assert!(
            !message.contains("://") && !message.contains("error sending request"),
            "{message}"
        );
        assert!(message.ends_with("The current server stays connected."), "{message}");

        // With no working connection, the events go out as before.
        let (seen, emit) = collect();
        let outcome = start_in_access_mode(
            |emit: EmitServer| async move {
                fail(&emit, "Timed out waiting for Pi Pocket server (LAN) to start");
                None
            },
            "lan".into(),
            false,
            emit,
        )
        .await;
        assert_eq!(seen.lock().unwrap().len(), 2, "the notice and the Disconnected go out");
        let AccessSwitch::Failed { message, .. } = outcome else {
            panic!("the start failed");
        };
        assert_eq!(message, "Failed to start Pi Pocket server in LAN mode.");
    }

    #[cfg(unix)]
    const LOCAL_URL: &str = "http://127.0.0.1:8787";
    #[cfg(unix)]
    const SERVER_B: &str = "http://127.0.0.1:4002";
    #[cfg(unix)]
    const LAN_TIMEOUT: &str = "Timed out waiting for Pi Pocket server (LAN) to start";

    /// `true` while the process `pid` runs (a stopped and reaped process has no `/proc` entry).
    #[cfg(unix)]
    fn runs(pid: u32) -> bool {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }

    /// X-193: the app manages a local server, but the working connection is to server B (a
    /// Connect after the local start). An access switch keeps B: the old local server stops, the
    /// new one starts with no event to the window, and the switch comes back with `keep`, so the
    /// worker leaves B only now. A connection to the managed server keeps the present restart.
    #[cfg(unix)]
    #[tokio::test]
    async fn connfix5_x193_switch_with_managed_child_keeps_remote_until_local_answers() {
        assert!(
            keeps_other_connection(true, false, Some(SERVER_B), Some(LOCAL_URL)),
            "X-193: a connection to B stays while the managed server restarts"
        );
        assert!(
            keeps_other_connection(true, false, Some(SERVER_B), None),
            "X-193: with no known managed address, a Connect to B stays"
        );
        assert!(
            !keeps_other_connection(true, false, Some("http://127.0.0.1:8787/"), Some(LOCAL_URL)),
            "the managed server itself: the present restart"
        );
        assert!(
            !keeps_other_connection(true, true, Some(SERVER_B), Some(LOCAL_URL)),
            "a connection from a local start: the present restart"
        );
        assert!(
            !keeps_other_connection(false, false, Some(SERVER_B), Some(LOCAL_URL)),
            "no working connection: the present restart"
        );

        let old = stand_in_child();
        let old_pid = old.id().expect("the stand-in runs");
        let (seen, emit) = collect();
        let outcome = restart_in_access_mode(
            AnyManagedChild::Raw(Box::new(old)),
            |emit: EmitServer| async move {
                assert!(!runs(old_pid), "the old local server stops before the new one starts");
                progress(&emit);
                Some(SpawnedServer {
                    child: stand_in_child(),
                    url: LOCAL_URL.into(),
                    token: "tok-local".into(),
                    app_owned: true,
                })
            },
            "lan".into(),
            true,
            ServerStops::default(),
            emit,
        )
        .await;
        let AccessSwitch::Switched { url, mode, keep, .. } = outcome else {
            panic!("the server answered: a switch");
        };
        assert_eq!((url.as_str(), mode.as_str(), keep), (LOCAL_URL, "lan", true));
        assert!(
            seen.lock().unwrap().is_empty(),
            "X-193: no notice and no Disconnected of the restart while B works: {:?}",
            seen.lock().unwrap()
        );
    }

    /// X-193: a failed restart with a working connection to B ends nothing of B: no
    /// `Disconnected`, no notice, and one readable access error that says B stays. With no such
    /// connection, the present restart stays (its notices and its hint).
    #[cfg(unix)]
    #[tokio::test]
    async fn connfix5_x193_failed_restart_stays_on_remote() {
        let (seen, emit) = collect();
        let outcome = restart_in_access_mode(
            AnyManagedChild::Raw(Box::new(stand_in_child())),
            |emit: EmitServer| async move {
                progress(&emit);
                fail(&emit, LAN_TIMEOUT);
                None
            },
            "lan".into(),
            true,
            ServerStops::default(),
            emit,
        )
        .await;
        assert!(
            seen.lock().unwrap().is_empty(),
            "X-193: no Disconnected and no notice reach the window: {:?}",
            seen.lock().unwrap()
        );
        let AccessSwitch::Failed { mode, message, .. } = outcome else {
            panic!("the start failed");
        };
        assert_eq!(mode, "lan");
        assert_eq!(
            message,
            "Failed to start Pi Pocket server in LAN mode. Timed out waiting for Pi Pocket \
             server (LAN) to start. The current server stays connected."
        );

        let (seen, emit) = collect();
        let outcome = restart_in_access_mode(
            AnyManagedChild::Raw(Box::new(stand_in_child())),
            |emit: EmitServer| async move {
                fail(&emit, LAN_TIMEOUT);
                None
            },
            "lan".into(),
            false,
            ServerStops::default(),
            emit,
        )
        .await;
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3, "the restart notice, the error and the Disconnected: {seen:?}");
        assert!(seen[0].contains("Restarting Pi Pocket server in LAN mode"), "{seen:?}");
        let AccessSwitch::Failed { message, .. } = outcome else {
            panic!("the start failed");
        };
        assert_eq!(
            message,
            "Failed to start Pi Pocket server in LAN mode. Ensure a local network interface is \
             connected."
        );
    }

    /// X-194: every path that stops an access switch for another choice sends one event that
    /// ends "Switching…" in the window. A Connect try or a close of the dialog stops only a
    /// switch that keeps the connection (X-170). A new switch sends none: its own result ends it.
    #[tokio::test]
    async fn connfix5_x194_cancelled_switch_clears_switching() {
        // The cancel paths of the worker loop, and the stop that each one uses.
        let paths = [
            ("Connect", SwitchStop::OtherChoice),
            ("Connect try that answered", SwitchStop::OtherChoice),
            ("local start that answered", SwitchStop::OtherChoice),
            ("local start with no working connection", SwitchStop::OtherChoice),
            ("local start that finds a running server", SwitchStop::OtherChoice),
            ("Connect try", SwitchStop::ConnectDialog),
            ("close of the Connect dialog", SwitchStop::ConnectDialog),
            ("new access switch", SwitchStop::Replaced),
        ];
        for (path, why) in paths {
            for keep in [false, true] {
                let mut run = AccessSwitchRun::default();
                let task = tokio::spawn(std::future::pending::<()>());
                let abort = task.abort_handle();
                run.start(task, "lan".into(), keep);
                let event = run.stop(why);
                let stops = !(why == SwitchStop::ConnectDialog && !keep);
                tokio::task::yield_now().await;
                assert_eq!(abort.is_finished(), stops, "{path} (keep {keep}): the task stops");
                match (why, keep, &event) {
                    (SwitchStop::OtherChoice, _, Some(BackendEvent::AccessSwitchEnded { mode, message })) => {
                        assert_eq!(mode, "lan");
                        assert_eq!(
                            message,
                            "The switch to LAN access stopped because another server was chosen."
                        );
                    }
                    (SwitchStop::ConnectDialog, true, Some(BackendEvent::AccessModeError { message, .. })) => {
                        assert!(message.ends_with("The current server stays connected."), "{message}");
                    }
                    (SwitchStop::ConnectDialog, false, None) | (SwitchStop::Replaced, _, None) => {}
                    _ => panic!("X-194: {path} (keep {keep}) gave {event:?}"),
                }
                if stops {
                    assert!(run.stop(SwitchStop::OtherChoice).is_none(), "{path}: one event only");
                } else {
                    abort.abort();
                }
            }
        }

        // A switch whose result came ends with that result: a later choice sends nothing.
        let mut run = AccessSwitchRun::default();
        run.start(tokio::spawn(async {}), "lan".into(), true);
        run.finish();
        assert!(run.stop(SwitchStop::OtherChoice).is_none());
        assert!(run.stop(SwitchStop::ConnectDialog).is_none());
    }

    /// X-162: `ConnectionScope` tags server notices with the normalized origin of its connection
    /// (covering both SSE notices and worker command notices), while leaving pre-connection
    /// notices untagged.
    #[test]
    fn t68_x162_connection_scope_tags_server_notices_with_origin() {
        let seen: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let base: Emit = {
            let seen = seen.clone();
            Arc::new(move |ev| seen.lock().unwrap().push(ev))
        };
        let mut scope = ConnectionScope::new(base, Arc::new(AtomicBool::new(false)), Default::default());

        // Before `begin`, there is no server origin: notice stays untagged.
        (scope.emit_server)(ServerEvent::Notice(NoticeEvent {
            level: "info".into(),
            message: "Starting local server…".into(),
            link: None,
            server_origin: None,
        }));

        // After `begin`, notices through `scope.emit_server` get the server's normalized origin.
        scope.begin("HTTP://127.0.0.1:4001/some/path");
        let emit_a = scope.emit_server.clone();
        emit_a(ServerEvent::Notice(NoticeEvent {
            level: "info".into(),
            message: "Pi finished · Work on A".into(),
            link: None,
            server_origin: None,
        }));

        // Switching scope drops further emits of A and tags notices of B with B's origin.
        assert!(scope.begin("http://127.0.0.1:4002/"));
        emit_a(ServerEvent::Notice(NoticeEvent {
            level: "info".into(),
            message: "Stale emit of A".into(),
            link: None,
            server_origin: None,
        }));
        (scope.emit_server)(ServerEvent::Notice(NoticeEvent {
            level: "info".into(),
            message: "Pi finished · Work on B".into(),
            link: None,
            server_origin: None,
        }));

        let origins: Vec<(String, Option<String>)> = seen
            .lock()
            .unwrap()
            .iter()
            .filter_map(|ev| match ev {
                BackendEvent::Server(ServerEvent::Notice(n)) => {
                    Some((n.message.clone(), n.server_origin.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            origins,
            vec![
                ("Starting local server…".into(), None),
                (
                    "Pi finished · Work on A".into(),
                    Some("http://127.0.0.1:4001".into())
                ),
                (
                    "Pi finished · Work on B".into(),
                    Some("http://127.0.0.1:4002".into())
                ),
            ]
        );
    }
}
