//! The app update in the app: its state, the worker's tasks, and the events (UPD).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{
    ApplyOutcome, Arch, CURRENT_VERSION, InstallKind, Release, RestartCommand, UpdateError,
    UpdateResult,
};
use crate::app_state::DesktopState;
use crate::worker::{BackendCommand, BackendEvent};

/// How long after start the first check waits (the window is up, the server starts first).
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(5);
/// How often the app asks again.
pub(crate) const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Steps that the person copies to install an update by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualSteps {
    pub reason: String,
    pub command: Option<String>,
    pub url: String,
}

/// What the Updates screen shows about this app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUpdateState {
    /// The preference `check_app_updates`.
    pub check_enabled: bool,
    pub checking: bool,
    /// A check ended (with or without a newer release).
    pub checked: bool,
    /// The newer release, if any.
    pub latest: Option<Release>,
    /// Why the last check failed. A rate limit is quiet: the screen says "could not check".
    pub check_error: Option<String>,
    /// Bytes done and the total, while it downloads.
    pub progress: Option<(u64, Option<u64>)>,
    /// The file is verified and installs.
    pub installing: bool,
    /// The app quits to start the new version.
    pub restarting: bool,
    pub apply_error: Option<String>,
    pub manual: Option<ManualSteps>,
    /// What an update that ran while the app was closed left (Windows, macOS).
    pub last_result: Option<UpdateResult>,
    /// "Sessions are working: update anyway?" shows.
    pub confirm_busy: bool,
}

impl Default for AppUpdateState {
    fn default() -> Self {
        Self {
            check_enabled: true,
            checking: false,
            checked: false,
            latest: None,
            check_error: None,
            progress: None,
            installing: false,
            restarting: false,
            apply_error: None,
            manual: None,
            last_result: None,
            confirm_busy: false,
        }
    }
}

impl AppUpdateState {
    /// A download or an install runs.
    pub(crate) fn busy(&self) -> bool {
        self.progress.is_some() || self.installing || self.restarting
    }
}

/// What the updater wants of the app's quit.
pub(crate) enum Quit {
    /// May the app quit? The person can have a widget with a text that is not saved. The app stays open for now.
    Ask(Box<dyn FnOnce(bool) + Send>),
    /// The app does not quit now, after a yes.
    Cancel,
    Now,
}

pub(crate) type Quitter = Arc<dyn Fn(Quit) + Send + Sync>;

/// `false` also when nobody can answer.
pub(super) async fn may_quit(quit: &Quitter) -> bool {
    let (tell, answer) = tokio::sync::oneshot::channel();
    quit(Quit::Ask(Box::new(move |yes| {
        let _ = tell.send(yes);
    })));
    answer.await.unwrap_or(false)
}

/// The worker's side: what each command does. The worker runs it without a server connection.
pub(crate) struct Worker {
    enabled: Arc<AtomicBool>,
    started: AtomicBool,
    emit: Arc<dyn Fn(BackendEvent) + Send + Sync>,
    quit: Quitter,
}

impl Worker {
    pub(crate) fn new(
        emit: Arc<dyn Fn(BackendEvent) + Send + Sync>,
        quit: Quitter,
    ) -> Arc<Self> {
        Arc::new(Self {
            enabled: Arc::new(AtomicBool::new(true)),
            started: AtomicBool::new(false),
            emit,
            quit,
        })
    }

    /// Handles an app update command. Call it from the worker's async loop.
    pub(crate) fn handle(self: &Arc<Self>, cmd: BackendCommand) {
        match cmd {
            BackendCommand::SetAppUpdateChecks { enabled } => {
                self.enabled.store(enabled, Ordering::Relaxed);
                if !self.started.swap(true, Ordering::Relaxed) {
                    let me = self.clone();
                    tokio::spawn(async move { me.run_schedule().await });
                }
            }
            BackendCommand::CheckAppUpdate => {
                let emit = self.emit.clone();
                tokio::spawn(async move { check_and_emit(&emit).await });
            }
            BackendCommand::ApplyAppUpdate { release } => {
                let emit = self.emit.clone();
                let quit = self.quit.clone();
                tokio::spawn(async move { update(&emit, &quit, *release).await });
            }
            _ => {}
        }
    }

    /// The start hook, then a check at start and every [`CHECK_EVERY`] while the preference is on.
    async fn run_schedule(self: Arc<Self>) {
        tokio::time::sleep(FIRST_CHECK_DELAY).await;
        let kind = super::detect_install_kind();
        if let Ok(cache) = super::cache_dir()
            && let Some(result) =
                tokio::task::spawn_blocking(move || super::after_start(&kind, &cache))
                    .await
                    .ok()
                    .flatten()
        {
            (self.emit)(BackendEvent::AppUpdateLastResult { result });
        }
        loop {
            if self.enabled.load(Ordering::Relaxed) {
                check_and_emit(&self.emit).await;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    }
}

async fn check_and_emit(emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>) {
    emit(BackendEvent::AppUpdateChecking);
    let result = super::check_latest(CURRENT_VERSION).await;
    emit(BackendEvent::AppUpdateChecked {
        result: result.map(|r| r.map(Box::new)),
    });
}

/// Downloads, verifies and installs `release`; then quits into the new app, or reports the
/// steps for a person, or the error. A failure leaves the installed app as it was.
async fn update(
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    quit: &Quitter,
    release: Release,
) {
    let Some(outcome) = download_and_apply(emit, quit, &release).await else {
        emit(BackendEvent::AppUpdateStopped);
        return;
    };
    // The install takes some seconds: a new text needs a new question.
    if matches!(outcome, Ok(ApplyOutcome::RestartInto(_))) && !may_quit(quit).await {
        emit(BackendEvent::AppUpdateManual {
            steps: ManualSteps {
                reason: "The new version is installed. It starts the next time you open Pi Pocket.".into(),
                command: None,
                url: release.notes_url.clone(),
            },
        });
        return;
    }
    if !matches!(outcome, Ok(ApplyOutcome::RestartInto(_) | ApplyOutcome::QuitForHelper)) {
        quit(Quit::Cancel);
    }
    finish(outcome, emit.as_ref(), &|| quit(Quit::Now), &start_detached);
}

/// What the app does with the result of an install:
/// - `RestartInto`: start the command detached, then quit through the normal path (its server
///   stops); a command that does not start keeps the app open with the error.
/// - `QuitForHelper`: the helper runs already; only quit, start nothing.
/// - `Manual`: show the steps; the app stays open.
/// - `Err`: show the error; the app stays open and nothing changed.
pub(crate) fn finish(
    outcome: Result<ApplyOutcome, UpdateError>,
    emit: &(dyn Fn(BackendEvent) + Send + Sync),
    quit: &(dyn Fn() + Send + Sync),
    start: &dyn Fn(&RestartCommand) -> Result<(), String>,
) {
    match outcome {
        Ok(ApplyOutcome::RestartInto(cmd)) => match start(&cmd) {
            Ok(()) => {
                emit(BackendEvent::AppUpdateRestarting);
                quit();
            }
            Err(error) => emit(BackendEvent::AppUpdateFailed { error }),
        },
        Ok(ApplyOutcome::QuitForHelper) => {
            emit(BackendEvent::AppUpdateRestarting);
            quit();
        }
        Ok(ApplyOutcome::Manual {
            reason,
            command,
            url,
        }) => emit(BackendEvent::AppUpdateManual {
            steps: ManualSteps {
                reason,
                command,
                url,
            },
        }),
        Err(error) => emit(BackendEvent::AppUpdateFailed {
            error: error.to_string(),
        }),
    }
}

/// `None`: the person did not want to quit, so nothing is installed.
async fn download_and_apply(
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    quit: &Quitter,
    release: &Release,
) -> Option<Result<ApplyOutcome, UpdateError>> {
    let kind = super::detect_install_kind();
    let file = match download(emit, &kind, release).await {
        Ok(file) => file,
        Err(error) => return Some(Err(error)),
    };
    if kind == InstallKind::Other {
        return Some(super::apply(&kind, &file, release));
    }
    // Before the install: on Windows, a helper waits for the end of the app after it.
    if !may_quit(quit).await {
        return None;
    }
    emit(BackendEvent::AppUpdateInstalling);
    let release = release.clone();
    let done = tokio::task::spawn_blocking(move || apply_or_discard(&kind, &file, &release)).await;
    Some(done.map_err(|e| UpdateError::Io(e.to_string())).and_then(|outcome| outcome))
}

/// The verified file. An installation that cannot update itself downloads nothing.
async fn download(
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    kind: &InstallKind,
    release: &Release,
) -> Result<std::path::PathBuf, UpdateError> {
    if *kind == InstallKind::Other {
        return Ok(std::path::PathBuf::new());
    }
    let asset = super::asset_for(kind, Arch::current(), release)
        .ok_or(UpdateError::NoAsset)?
        .clone();
    let cache = super::cache_dir()?;
    let last = std::sync::Mutex::new(u64::MAX);
    let progress = |done: u64, total: Option<u64>| {
        let step = total.map_or(done / (1024 * 1024), |t| done * 100 / t.max(1));
        if let Ok(mut last) = last.lock()
            && *last != step
        {
            *last = step;
            emit(BackendEvent::AppUpdateProgress { done, total });
        }
    };
    super::download_verified(&asset, release, &cache, &progress).await
}

/// Installs `file`; a refused file is deleted, so it never stays in the cache. `Manual` keeps it,
/// because its steps use it.
pub(super) fn apply_or_discard(
    kind: &InstallKind,
    file: &std::path::Path,
    release: &Release,
) -> Result<ApplyOutcome, UpdateError> {
    let result = super::apply(kind, file, release);
    if result.is_err() {
        let _ = std::fs::remove_file(file);
    }
    result
}

/// The command for `cmd` that outlives the app: its own process group (Unix), no window
/// (Windows), and stdin, stdout and stderr on null, so that the app's end or its terminal does not
/// stop it.
pub(crate) fn detached_command(cmd: &RestartCommand) -> std::process::Command {
    let mut command = std::process::Command::new(&cmd.program);
    command
        .args(&cmd.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    pp_protocol::proc_util::no_console(&mut command);
    command
}

/// Starts `cmd` detached ([`detached_command`]).
pub(crate) fn start_detached(cmd: &RestartCommand) -> Result<(), String> {
    detached_command(cmd)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start the new version: {e}"))
}

impl DesktopState {
    /// Sends the preference to the worker; the first send also starts the schedule.
    pub(crate) fn sync_app_update_checks(&mut self) {
        let enabled = self.app_update.check_enabled;
        self.send_command(BackendCommand::SetAppUpdateChecks { enabled });
    }

    pub(crate) fn set_check_app_updates(&mut self, enabled: bool) {
        self.app_update.check_enabled = enabled;
        self.sync_app_update_checks();
        self.save_prefs();
    }

    pub(crate) fn check_app_update_now(&mut self) {
        if self.app_update.checking || self.app_update.busy() {
            return;
        }
        self.app_update.checking = true;
        self.app_update.check_error = None;
        self.send_command(BackendCommand::CheckAppUpdate);
    }

    /// "Update and restart": asks first while sessions of this app's server work.
    pub(crate) fn start_app_update(&mut self, confirmed: bool) {
        let Some(release) = self.app_update.latest.clone() else {
            return;
        };
        if self.app_update.busy() {
            return;
        }
        if !confirmed && self.app.sessions.iter().any(|s| s.busy) {
            self.app_update.confirm_busy = true;
            return;
        }
        self.app_update.confirm_busy = false;
        self.app_update.apply_error = None;
        self.app_update.manual = None;
        self.app_update.progress = Some((0, None));
        self.send_command(BackendCommand::ApplyAppUpdate {
            release: Box::new(release),
        });
    }

    /// Applies an app update event; returns whether something changed.
    pub(crate) fn on_app_update_event(&mut self, ev: BackendEvent) {
        let u = &mut self.app_update;
        match ev {
            BackendEvent::AppUpdateChecking => u.checking = true,
            BackendEvent::AppUpdateChecked { result } => {
                u.checking = false;
                match result {
                    Ok(latest) => {
                        u.checked = true;
                        u.check_error = None;
                        u.latest = latest.map(|r| *r);
                    }
                    Err(err) => u.check_error = Some(err.to_string()),
                }
            }
            BackendEvent::AppUpdateProgress { done, total } => u.progress = Some((done, total)),
            BackendEvent::AppUpdateInstalling => {
                u.progress = None;
                u.installing = true;
            }
            BackendEvent::AppUpdateStopped => {
                u.progress = None;
                u.installing = false;
            }
            BackendEvent::AppUpdateRestarting => {
                u.progress = None;
                u.installing = false;
                u.restarting = true;
            }
            BackendEvent::AppUpdateManual { steps } => {
                u.progress = None;
                u.installing = false;
                u.manual = Some(steps);
            }
            BackendEvent::AppUpdateFailed { error } => {
                u.progress = None;
                u.installing = false;
                u.restarting = false;
                u.apply_error = Some(error);
            }
            BackendEvent::AppUpdateLastResult { result } => u.last_result = Some(result),
            _ => {}
        }
    }
}
