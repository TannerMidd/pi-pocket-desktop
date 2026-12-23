use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pp_protocol::{
    NoticeEvent, PocketClient, ProtocolError, ServerEvent, UpdatesStatus, access_mode_label,
    compat,
    discovery::{
        ProfileKind, ServerInstallSource, default_data_dir, discover_local_server,
        ensure_server_installed, is_pid_or_descendant, locate_node_runtime, profile_kind,
        read_owner_token, read_server_package_version, resolve_data_dir,
        spawn_server_from_source_with_access,
    },
    is_valid_access_mode,
    sse::AUTH_REFUSED_REASON,
};
use pp_state::{ActiveModal, ConnectionStatus};
use rune::AppHandle;
use tokio::sync::{mpsc as tokio_mpsc, oneshot, watch};
use tracing::{info, warn};

use super::start_guard::{ServerStops, StartedChild, wait_for_stops};
use crate::app_state::DesktopState;
#[cfg(all(test, target_os = "linux"))]
pub(super) use crate::proc_tree::process_runs;
use crate::proc_tree::kill_child_tree;

/// Gracefully shuts down a Desktop-managed `pi-pocket --desktop` launcher process.
///
/// Dropping `stdin` triggers the launcher's built-in `--desktop` EOF shutdown path, which cleanly
/// tears down any Cloudflare tunnel or Tailscale Serve mount and releases `launcher.lock`.
/// Falls back to SIGKILL of the whole process tree if the process does not exit within 5
/// seconds.
pub(super) async fn shutdown_managed_child(mut child: tokio::process::Child) {
    drop(child.stdin.take());
    stop_after_grace(&mut child).await;
}

/// The time that a launcher whose standard input closed gets to stop its server and quit.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// Waits [`STOP_GRACE`] for `child` to quit. Then it kills `child` and every process under it
/// (CONN-FIX-7; on every platform since CONN-FIX-9, X-252): a launcher killed alone leaves its
/// server running, which holds the port and the data folder.
async fn stop_after_grace(child: &mut tokio::process::Child) {
    if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_ok() {
        return;
    }
    kill_child_tree(child).await;
}

/// Notification that a watched Desktop-managed launcher exited on its own (TR-16).
#[derive(Debug)]
pub(super) struct LauncherExit {
    pub(super) choice: u64,
    pub(super) status: Option<std::process::ExitStatus>,
}

/// A Desktop-managed `pi-pocket --desktop` launcher process watched by a background task (TR-16).
///
/// The watch task keeps the child's `stdin` pipe open while awaiting exit (note: `Child::wait`
/// drops `child.stdin` internally, so `stdin` is taken first and held separately). An unexpected
/// exit sends [`LauncherExit`] to the worker loop; [`ManagedChild::shutdown`] closes `stdin` for
/// a clean `--desktop` EOF stop without emitting an unexpected exit.
pub(super) struct ManagedChild {
    choice: u64,
    stop_tx: Option<oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

impl ManagedChild {
    pub(super) fn choice(&self) -> u64 {
        self.choice
    }

    pub(super) async fn shutdown(mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        let _ = self.task.await;
    }
}

/// Spawns a background task watching `child` after it is ready (TR-16).
pub(super) fn watch_managed_child(
    mut child: tokio::process::Child,
    choice: u64,
    exit_tx: tokio_mpsc::UnboundedSender<LauncherExit>,
) -> ManagedChild {
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        // Hold stdin outside `child` so `child.wait()` does not close it prematurely and trigger
        // the `--desktop` EOF shutdown path.
        let mut stdin = child.stdin.take();
        tokio::select! {
            biased;
            _ = stop_rx => {
                drop(stdin.take());
                stop_after_grace(&mut child).await;
            }
            res = child.wait() => {
                drop(stdin.take());
                let _ = exit_tx.send(LauncherExit {
                    choice,
                    status: res.ok(),
                });
            }
        }
    });
    ManagedChild {
        choice,
        stop_tx: Some(stop_tx),
        task,
    }
}

/// Either the actively watched managed launcher or a stale kept child process. The child is
/// boxed: `tokio::process::Child` is 272 bytes on Windows (`clippy::large_enum_variant`).
pub(super) enum AnyManagedChild {
    Watched(ManagedChild),
    Raw(Box<tokio::process::Child>),
}

impl AnyManagedChild {
    pub(super) async fn shutdown(self) {
        match self {
            Self::Watched(child) => child.shutdown().await,
            Self::Raw(child) => shutdown_managed_child(*child).await,
        }
    }
}

pub(super) fn take_any_child(
    watched: &mut Option<ManagedChild>,
    raw: &mut Option<tokio::process::Child>,
) -> Option<AnyManagedChild> {
    if let Some(w) = watched.take() {
        Some(AnyManagedChild::Watched(w))
    } else {
        raw.take().map(|child| AnyManagedChild::Raw(Box::new(child)))
    }
}

pub(super) async fn shutdown_any_child(
    watched: &mut Option<ManagedChild>,
    raw: &mut Option<tokio::process::Child>,
) {
    if let Some(w) = watched.take() {
        w.shutdown().await;
    }
    if let Some(r) = raw.take() {
        shutdown_managed_child(r).await;
    }
}

pub(super) fn format_launcher_stopped(status: Option<std::process::ExitStatus>) -> String {
    let Some(status) = status else {
        return "The local server stopped".to_string();
    };
    if let Some(code) = status.code() {
        return format!("The local server stopped (exit {code})");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("The local server stopped (signal {sig})");
        }
    }
    format!("The local server stopped ({status})")
}

/// Opens the Connect modal (which shows the disconnect reason and offers "Start Local Pi Pocket
/// Server") without clobbering edits if it is already open.
pub(super) fn open_connect_sheet(ui: &AppHandle<DesktopState>, url: String) {
    ui.update(move |st, _| {
        if st.app.active_modal != Some(ActiveModal::Connect) {
            if st.app.server_url.is_empty() && !url.is_empty() {
                st.app.server_url = url;
            }
            st.run_named_action("connect");
        }
    });
}

/// Handles an unexpected exit of the active managed launcher (TR-16): stops the SSE loop so it
/// does not spin on `Reconnecting`, clears `active_client`, emits `ServerEvent::Disconnected`
/// with the exit status, and opens the Connect sheet so the user can start the server again.
pub(super) fn on_launcher_stopped(
    exit: LauncherExit,
    sse_shutdown: &mut Option<watch::Sender<bool>>,
    active_client: &mut Option<PocketClient>,
    ui: Option<&AppHandle<DesktopState>>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    if let Some(sd) = sse_shutdown.take() {
        let _ = sd.send(true);
    }
    let url = active_client
        .as_ref()
        .map(|c| c.base_url().to_string())
        .unwrap_or_default();
    *active_client = None;
    let reason = format_launcher_stopped(exit.status);
    warn!("{reason}");
    emit_srv(ServerEvent::Disconnected { reason });
    if let Some(ui) = ui {
        open_connect_sheet(ui, url);
    }
}

/// Details of an SSE connection whose bearer token was refused (HTTP 401/403, TR-07).
#[derive(Clone)]
pub(super) struct AuthRefused {
    pub(super) choice: u64,
    pub(super) url: String,
    pub(super) token: String,
    pub(super) local: bool,
}

/// The key never shows in a log or a panic text (X-224).
impl std::fmt::Debug for AuthRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthRefused")
            .field("choice", &self.choice)
            .field("url", &self.url)
            .field("token", &crate::worker::HiddenToken(String::new()))
            .field("local", &self.local)
            .finish()
    }
}

/// Next step after an SSE auth refusal (TR-07).
#[derive(Clone, PartialEq, Eq)]
pub(super) enum AuthRecovery {
    /// Local server with a rotated `config.json` token: reconnect once with the new token.
    Reconnect { url: String, token: String },
    /// Remote server, unchanged/missing token, or second failure: surface `Disconnected` and open
    /// the Connect sheet.
    OpenConnect { url: String },
}

/// The key never shows in a log or a panic text (X-224).
impl std::fmt::Debug for AuthRecovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reconnect { url, .. } => f
                .debug_struct("Reconnect")
                .field("url", url)
                .field("token", &crate::worker::HiddenToken(String::new()))
                .finish(),
            Self::OpenConnect { url } => f.debug_struct("OpenConnect").field("url", url).finish(),
        }
    }
}

/// Wraps `emit_srv` for one SSE connection so an auth refusal (`AUTH_REFUSED_REASON`) is routed
/// back to the worker loop for a single local-token retry before surfacing `Disconnected`.
/// Receiving `ServerEvent::Hello` clears `auth_retry_done` so a later token rotation can recover
/// once again.
pub(super) fn intercept_auth_refusal(
    emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync>,
    info: AuthRefused,
    tx: tokio_mpsc::UnboundedSender<AuthRefused>,
    auth_retry_done: Arc<AtomicBool>,
) -> Arc<dyn Fn(ServerEvent) + Send + Sync> {
    Arc::new(move |ev: ServerEvent| {
        if matches!(&ev, ServerEvent::Hello(_)) {
            auth_retry_done.store(false, Ordering::SeqCst);
        }
        if matches!(
            &ev,
            ServerEvent::Disconnected { reason } if reason == AUTH_REFUSED_REASON
        ) {
            let _ = tx.send(info.clone());
            return;
        }
        emit_srv(ev);
    })
}

/// Decides whether an auth refusal can retry once with a fresh token from `config.json` (local
/// server only) or should open the Connect sheet (TR-07).
pub(super) fn resolve_auth_refusal(
    refused: &AuthRefused,
    data_dir: Option<&Path>,
    auth_retry_done: &AtomicBool,
) -> AuthRecovery {
    if refused.local && !auth_retry_done.swap(true, Ordering::SeqCst) {
        let dir = data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(default_data_dir);
        if let Ok(new_token) = read_owner_token(&dir)
            && new_token != refused.token
        {
            info!("Local server refused old token; reconnecting with updated token from config.json");
            return AuthRecovery::Reconnect {
                url: refused.url.clone(),
                token: new_token,
            };
        }
    }
    AuthRecovery::OpenConnect {
        url: refused.url.clone(),
    }
}

/// Finds the running local server of this user (a live `launcher-running.json`, SEC-02) and checks
/// that it answers as the owner's server.
pub(super) async fn probe_local_server(
    data_dir: Option<&Path>,
) -> Option<(String, String, Option<String>)> {
    let found = discover_local_server(data_dir)?;
    answers_as_owner_server(&found.url, &found.token)
        .await
        .then_some((found.url, found.token, found.access_mode))
}

/// The server that the launcher this app started (`child_pid`) wrote to `launcher-running.json`,
/// once it answers. A server of another launcher is not this child's server (SEC-02).
async fn probe_spawned_server(data_dir: Option<&Path>, child_pid: u32) -> Option<(String, String)> {
    let found = discover_local_server(data_dir)?;
    if !is_pid_or_descendant(found.pid, child_pid) {
        return None;
    }
    answers_as_owner_server(&found.url, &found.token)
        .await
        .then_some((found.url, found.token))
}

/// `true` when `url` answers `GET /api/pocket/info` and accepts the owner token on `GET /api/me`.
/// A 401 or 403 means another server (another user's, or another data folder's) took the address.
async fn answers_as_owner_server(url: &str, token: &str) -> bool {
    let Ok(client) = PocketClient::new(url, token) else {
        return false;
    };
    let timeout = Duration::from_secs(2);
    if !matches!(
        tokio::time::timeout(timeout, client.probe_info()).await,
        Ok(Ok(_))
    ) {
        return false;
    }
    match tokio::time::timeout(timeout, client.me()).await {
        Ok(Ok(_) | Err(ProtocolError::Json(_))) => true,
        Ok(Err(ProtocolError::Api { status, .. })) => !matches!(status, 401 | 403),
        Ok(Err(_)) | Err(_) => false,
    }
}

/// A server process that this window started and now waits on.
pub(super) struct SpawnedServer {
    pub(super) child: tokio::process::Child,
    pub(super) url: String,
    pub(super) token: String,
    /// The app installed this server (bundled or managed), so the app keeps it in the supported
    /// version range. A global install or a dev checkout belongs to the user.
    pub(super) app_owned: bool,
}

fn is_app_owned_source(source: &ServerInstallSource) -> bool {
    matches!(
        source,
        ServerInstallSource::Bundled(_) | ServerInstallSource::Managed(_)
    )
}

/// Why the app does not start a server that is older than the profile needs, and what to do.
fn refused_profile_message(kind: ProfileKind, server_version: &str) -> String {
    // A notice shows 3 lines.
    if kind == ProfileKind::Unknown {
        return format!(
            "Could not read config.json of your profile, so server {server_version} did not start: \
             it can be too old for it. Repair or restore the file, or update Pi Pocket Desktop."
        );
    }
    format!(
        "Your profile needs a newer server: {server_version} would turn on features that you left \
         off. Update Pi Pocket Desktop, or connect to your newer server."
    )
}

/// The version a server update would install (`latest.version` of the updates status).
fn update_target_version(status: &UpdatesStatus) -> Option<String> {
    status
        .latest
        .as_ref()?
        .get("version")?
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// Why an update of an app-owned server must not run: its target is outside the supported range.
fn app_owned_update_block_reason(status: &UpdatesStatus) -> Option<String> {
    let target = update_target_version(status)?;
    if compat::is_server_version_supported(&target) {
        return None;
    }
    Some(format!(
        "Pi Pocket {target} is outside the server versions this app supports ({}). \
         Update Pi Pocket Desktop to move to it.",
        compat::supported_label()
    ))
}

/// Where a newer Pi Pocket Desktop, with a newer server inside, comes from.
pub(crate) const DESKTOP_RELEASES_URL: &str =
    "https://github.com/TannerMidd/pi-pocket-desktop/releases";

/// The start of the server's blocker for an npm install that its user cannot write to
/// (`src/server/updates.ts` of Pi Pocket 0.36). It names the install folder (a read-only AppImage
/// mount, `/opt` of the `.deb`) and advises `npm install -g`, which is wrong for an app-owned server.
const SERVER_NOT_WRITABLE_BLOCKER: &str = "The server's user cannot write to ";

/// The blocker that replaces [`SERVER_NOT_WRITABLE_BLOCKER`] for an app-owned server (REL-1).
fn app_owned_not_writable_blocker() -> String {
    format!(
        "This Pi Pocket server is part of Pi Pocket Desktop. Update Pi Pocket Desktop in the \
         \"Pi Pocket Desktop\" section above to update it, or download it: {DESKTOP_RELEASES_URL}"
    )
}

/// Adds the block reason to the blockers of an updates status, so the Updates screen shows it and
/// disables "Update & Restart", and replaces the server's "cannot write" blocker with the way to
/// update an app-owned server. Other events pass unchanged.
pub(super) fn guard_app_owned_update_event(ev: ServerEvent) -> ServerEvent {
    match ev {
        ServerEvent::UpdatesStatusLoaded(mut status) => {
            let packaged = app_owned_not_writable_blocker();
            let mut replaced = false;
            status.blockers.retain(|blocker| {
                let not_writable = blocker.starts_with(SERVER_NOT_WRITABLE_BLOCKER);
                replaced |= not_writable;

                !not_writable
            });
            if replaced && !status.blockers.contains(&packaged) {
                status.blockers.push(packaged);
            }
            if let Some(reason) = app_owned_update_block_reason(&status)
                && !status.blockers.contains(&reason)
            {
                status.blockers.push(reason);
            }
            ServerEvent::UpdatesStatusLoaded(status)
        }
        other => other,
    }
}

/// Reads the updates status before an app-owned server applies an update. Returns the reason to
/// refuse, or `None` when the update can run.
pub(super) async fn blocked_app_owned_update(
    client: &PocketClient,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Option<String> {
    match client.get_updates_status().await {
        Ok(status) => {
            let reason = app_owned_update_block_reason(&status);
            if reason.is_some() {
                emit_srv(ServerEvent::UpdatesStatusLoaded(status));
            }
            reason
        }
        Err(e) => {
            warn!("Could not check the server update before applying it: {e}");
            Some(format!(
                "Could not check the server update before applying it: {}",
                super::super::user_facing_error(&e)
            ))
        }
    }
}

pub(super) async fn try_spawn_and_wait(
    repo_dir: Option<&Path>,
    data_dir: Option<&Path>,
    access_mode: Option<&str>,
    keep_status: bool,
    stops: &ServerStops,
    ui: &AppHandle<DesktopState>,
    emit: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Option<SpawnedServer> {
    let set_discovering = || {
        ui.update(move |st, _| {
            // X-161, X-170: a start that keeps a working connection leaves its status alone.
            if !keep_status && !st.local_start_try {
                st.app.connection = ConnectionStatus::Discovering;
            }
        });
    };
    let emit_notice = |level: &str, message: String| {
        emit(ServerEvent::Notice(NoticeEvent {
            level: level.to_string(),
            link: None,
            message,
            server_origin: None,
        }));
    };

    set_discovering();

    let source = match ensure_server_installed(repo_dir, |status| {
        info!("{status}");
        set_discovering();
        emit_notice("info", status.to_string());
    })
    .await
    {
        Ok(src) => src,
        Err(e) => {
            warn!("Failed to install/locate local Pi Pocket server: {e}");
            let msg = super::super::user_facing_error(&e);
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    };

    // CONN-FIX-7: the server of a cancelled or replaced start quits first.
    wait_for_stops(stops, Duration::from_secs(1), emit).await;
    let node_label = locate_node_runtime()
        .map(|n| n.label())
        .unwrap_or("system");
    // Nothing waits from here to the spawn: the server and the profile stay as they are read.
    let server_version = read_server_package_version(&source);
    let version_label = server_version.as_deref().unwrap_or("unknown version");
    let data_dir = &resolve_data_dir(data_dir);
    let profile = profile_kind(data_dir);
    if profile.refuses(server_version.as_deref()) {
        let msg = refused_profile_message(profile, version_label);
        warn!(source = source.label(), version = version_label, "{msg}");
        emit_notice("error", msg.clone());
        emit(ServerEvent::Disconnected { reason: msg });
        return None;
    }
    let app_owned = is_app_owned_source(&source);
    let compat_state = compat::check_server_version(server_version.as_deref());
    if let Some(warning) = compat_state.warning() {
        warn!(
            source = source.label(),
            version = version_label,
            supported = compat::SUPPORTED_SERVER_RANGE,
            "{warning}"
        );
    }
    let mode_label = access_mode
        .filter(|m| is_valid_access_mode(m))
        .map(access_mode_label)
        .unwrap_or("Local");
    info!(
        source = source.label(),
        version = version_label,
        tested = compat::TESTED_SERVER_VERSION,
        node = node_label,
        access = access_mode.unwrap_or("local"),
        entry = %source.entry_path().display(),
        "Starting local Pi Pocket server"
    );
    set_discovering();
    emit_notice(
        "info",
        format!(
            "Starting Pi Pocket server {version_label} ({}, {mode_label})…",
            source.label()
        ),
    );

    let mut child = match spawn_server_from_source_with_access(&source, Some(data_dir), None, access_mode)
    {
        Ok(c) => StartedChild::new(c, stops.clone()),
        Err(e) => {
            let msg = format!(
                "Failed to spawn local Pi Pocket server ({}): {e}",
                source.label()
            );
            warn!("{msg}");
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    };

    let Some(child_pid) = child.id() else {
        let msg = format!(
            "Pi Pocket server ({}, {mode_label}) exited before becoming ready",
            source.label()
        );
        warn!("{msg}");
        emit_notice("error", msg.clone());
        emit(ServerEvent::Disconnected { reason: msg });
        return None;
    };
    // Poll up to 30 seconds (120 × 250ms) for the freshly started server (and any Cloudflare
    // Quick Tunnel / Tailscale Serve setup) to name itself in launcher-running.json and answer.
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_millis(250)).await;

        if let Some((url, token)) = probe_spawned_server(Some(data_dir), child_pid).await {
            info!(
                url = %url,
                source = source.label(),
                access = access_mode.unwrap_or("local"),
                "Local Pi Pocket server is ready"
            );
            emit_notice(
                "info",
                format!(
                    "Pi Pocket server ready ({}, {mode_label})",
                    source.label()
                ),
            );
            return Some(SpawnedServer {
                child: child.into_inner(),
                url,
                token,
                app_owned,
            });
        }

        if let Ok(Some(status)) = child.try_wait() {
            let msg = format!(
                "Pi Pocket server ({}, {mode_label}) exited before becoming ready ({status}){}",
                source.label(),
                damaged_config_hint(data_dir)
            );
            warn!("{msg}");
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    }

    shutdown_managed_child(child.into_inner()).await;
    let msg = format!(
        "Timed out waiting for Pi Pocket server ({mode_label}) to start"
    );
    warn!("{msg}");
    emit_notice("error", msg.clone());
    emit(ServerEvent::Disconnected { reason: msg });
    None
}

/// Why the server did not start, when its `config.json` is there and is no JSON.
fn damaged_config_hint(data_dir: &Path) -> String {
    let config = data_dir.join("config.json");
    let damaged = std::fs::read(&config)
        .is_ok_and(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).is_err());
    if damaged {
        format!(". This file is damaged: {}", config.display())
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_start_error_names_only_a_damaged_config() {
        let dir = std::env::temp_dir().join(format!("ppd-config-hint-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(damaged_config_hint(&dir), "");
        let config = dir.join("config.json");
        std::fs::write(&config, r#"{"version":1}"#).unwrap();
        assert_eq!(damaged_config_hint(&dir), "");
        std::fs::write(&config, r#"{"version":1,"#).unwrap();
        assert!(damaged_config_hint(&dir).contains("config.json"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn status_with_latest(version: Option<&str>) -> UpdatesStatus {
        UpdatesStatus {
            version: compat::TESTED_SERVER_VERSION.into(),
            available: version.is_some(),
            latest: version.map(|v| serde_json::json!({ "tag": format!("v{v}"), "version": v })),
            ..UpdatesStatus::default()
        }
    }

    #[test]
    fn only_bundled_and_managed_servers_are_app_owned() {
        let p = PathBuf::from("/x/bin/pi-pocket.js");
        assert!(is_app_owned_source(&ServerInstallSource::Bundled(
            p.clone()
        )));
        assert!(is_app_owned_source(&ServerInstallSource::Managed(
            p.clone()
        )));
        assert!(!is_app_owned_source(&ServerInstallSource::GlobalBin(
            p.clone()
        )));
        assert!(!is_app_owned_source(&ServerInstallSource::DevCheckout(p)));
    }

    #[test]
    fn update_outside_the_supported_range_is_blocked() {
        let reason = app_owned_update_block_reason(&status_with_latest(Some("99.0.0"))).unwrap();
        assert!(reason.contains("99.0.0"), "{reason}");
        assert!(reason.contains(&compat::supported_label()), "{reason}");

        assert_eq!(
            app_owned_update_block_reason(&status_with_latest(Some(compat::TESTED_SERVER_VERSION))),
            None
        );
        assert_eq!(
            app_owned_update_block_reason(&status_with_latest(None)),
            None
        );
        let mut odd = status_with_latest(None);
        odd.latest = Some(serde_json::json!({ "tag": "v1" }));
        assert_eq!(app_owned_update_block_reason(&odd), None);
    }

    #[test]
    fn rel1_guard_replaces_the_npm_not_writable_blocker_of_a_packaged_server() {
        let mut status = status_with_latest(Some(compat::TESTED_SERVER_VERSION));
        status.blockers = vec![
            "The server's user cannot write to /tmp/.mount_PiPocXYZ/usr/share/pi-pocket-desktop/server/lib/node_modules/pi-pocket and its global node_modules folder. Update it as the user who owns it with `npm install -g pi-pocket@latest` (a system install may need sudo).".to_string(),
            "Other blocker".to_string(),
        ];
        let ServerEvent::UpdatesStatusLoaded(guarded) =
            guard_app_owned_update_event(ServerEvent::UpdatesStatusLoaded(status))
        else {
            panic!("the event kind must not change");
        };
        assert_eq!(guarded.blockers.len(), 2, "{:?}", guarded.blockers);
        assert_eq!(guarded.blockers[0], "Other blocker");
        let packaged = &guarded.blockers[1];
        assert!(packaged.contains("part of Pi Pocket Desktop"), "{packaged}");
        assert!(packaged.contains(DESKTOP_RELEASES_URL), "{packaged}");
        assert!(!packaged.contains("npm") && !packaged.contains("/tmp/"), "{packaged}");

        let again = guard_app_owned_update_event(ServerEvent::UpdatesStatusLoaded(guarded));
        let ServerEvent::UpdatesStatusLoaded(again) = again else {
            unreachable!()
        };
        assert_eq!(again.blockers.len(), 2, "the blocker must not repeat");
    }

    #[test]
    fn guard_adds_one_blocker_to_an_out_of_range_status() {
        let ev = ServerEvent::UpdatesStatusLoaded(status_with_latest(Some("99.0.0")));
        let ServerEvent::UpdatesStatusLoaded(guarded) = guard_app_owned_update_event(ev) else {
            panic!("the event kind must not change");
        };
        assert_eq!(guarded.blockers.len(), 1);
        let again = guard_app_owned_update_event(ServerEvent::UpdatesStatusLoaded(guarded));
        let ServerEvent::UpdatesStatusLoaded(again) = again else {
            unreachable!()
        };
        assert_eq!(again.blockers.len(), 1, "the blocker must not repeat");

        let ok = guard_app_owned_update_event(ServerEvent::UpdatesStatusLoaded(
            status_with_latest(Some(compat::TESTED_SERVER_VERSION)),
        ));
        let ServerEvent::UpdatesStatusLoaded(ok) = ok else {
            unreachable!()
        };
        assert!(ok.blockers.is_empty());

        assert!(matches!(
            guard_app_owned_update_event(ServerEvent::Closing),
            ServerEvent::Closing
        ));
    }

    /// A loopback server that answers `/api/pocket/info` like Pi Pocket and `/api/me` with
    /// `me_status`.
    async fn spawn_mock_pocket_server(me_status: u16) -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback mock server");
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let (status, body) = if first_line.starts_with("GET /api/pocket/info ") {
                        (200, r#"{"name":"Pi Pocket","bridge":1}"#)
                    } else if first_line.starts_with("GET /api/me ") {
                        match me_status {
                            200 => (200, r#"{"user":{"id":"owner","name":"Owner"}}"#),
                            s => (s, r#"{"error":"Unauthorized"}"#),
                        }
                    } else {
                        (404, r#"{"error":"Not found"}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), handle)
    }

    struct TempDataDir(PathBuf);

    impl TempDataDir {
        /// A data folder with an owner token and a `launcher-running.json` of `pid` at `url`.
        fn with_running(pid: u32, url: &str) -> Self {
            let path = std::env::temp_dir().join(format!("ppd-t03-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(
                path.join("config.json"),
                r#"{"ownerToken":"t03-dummy-token"}"#,
            )
            .unwrap();
            std::fs::write(
                path.join("launcher-running.json"),
                format!(r#"{{"version":1,"pid":{pid},"url":"{url}","desktop":true}}"#),
            )
            .unwrap();
            Self(path)
        }
    }

    impl Drop for TempDataDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn t03_sec02_probe_rejects_a_server_that_refuses_the_owner_token() {
        let my_pid = std::process::id();
        for status in [401, 403] {
            let (url, server) = spawn_mock_pocket_server(status).await;
            let dir = TempDataDir::with_running(my_pid, &url);
            assert_eq!(
                probe_local_server(Some(&dir.0)).await,
                None,
                "/api/me {status}: not this user's server"
            );
            server.abort();
        }

        let (url, server) = spawn_mock_pocket_server(200).await;
        let dir = TempDataDir::with_running(my_pid, &url);
        let (found_url, _, access) = probe_local_server(Some(&dir.0))
            .await
            .expect("the owner's own server is accepted");
        assert_eq!(found_url, url);
        assert_eq!(access, None);
        server.abort();
    }

    #[tokio::test]
    async fn t03_sec02_spawn_accepts_only_the_server_of_its_own_child() {
        let my_pid = std::process::id();
        let (url, server) = spawn_mock_pocket_server(200).await;
        let dir = TempDataDir::with_running(my_pid, &url);

        #[cfg(unix)]
        {
            let mut other = std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .expect("start a stand-in child");
            assert_eq!(
                probe_spawned_server(Some(&dir.0), other.id()).await,
                None,
                "launcher-running.json of another launcher is not the child's server"
            );
            let _ = other.kill();
            let _ = other.wait();
        }

        let (found_url, _) = probe_spawned_server(Some(&dir.0), my_pid)
            .await
            .expect("the child's own server is accepted");
        assert_eq!(found_url, url);
        server.abort();
    }

    /// Writes a temporary shell script cleanly (`write_all`, `sync_all`, drop handle) and spawns
    /// it through `sh <path>` so the newly written file is never executed directly by the kernel.
    /// Direct execution (`Command::new(&script)` with `0o755`) can fail with `ETXTBSY` ("Text file
    /// busy") under parallel `cargo test --workspace` when another test thread forks while the
    /// write handle is still open (X-164).
    #[cfg(unix)]
    fn spawn_temp_shell_script(
        dir: &Path,
        name: &str,
        body: &str,
    ) -> std::io::Result<tokio::process::Child> {
        use std::io::Write;

        std::fs::create_dir_all(dir)?;
        let script = dir.join(name);
        {
            let mut file = std::fs::File::create(&script)?;
            file.write_all(body.as_bytes())?;
            file.sync_all()?;
        }

        tokio::process::Command::new("sh")
            .arg(&script)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    }

    #[cfg(unix)]
    async fn run_watched_launcher_exits_after_ready() {
        use std::sync::Mutex;

        let dir = std::env::temp_dir().join(format!("ppd-t09-watch-{}", uuid::Uuid::new_v4()));
        let child = spawn_temp_shell_script(
            &dir,
            "fake-launcher.sh",
            "#!/bin/sh\nsleep 0.08\nexit 42\n",
        )
        .expect("spawn fake launcher");

        let (exit_tx, mut exit_rx) = tokio_mpsc::unbounded_channel();
        let _watched = watch_managed_child(child, 7, exit_tx);

        let exit = tokio::time::timeout(Duration::from_secs(5), exit_rx.recv())
            .await
            .expect("watcher must report child exit")
            .expect("exit channel open");
        assert_eq!(exit.choice, 7);
        assert_eq!(exit.status.and_then(|s| s.code()), Some(42));

        let (sd_tx, sd_rx) = watch::channel(false);
        let mut sse_shutdown = Some(sd_tx);
        let mut active_client =
            Some(PocketClient::new("http://127.0.0.1:8787", "tok").unwrap());
        let events: Arc<Mutex<Vec<ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };

        on_launcher_stopped(exit, &mut sse_shutdown, &mut active_client, None, &emit_srv);

        assert!(sse_shutdown.is_none(), "SSE shutdown handle must be cleared");
        assert!(*sd_rx.borrow(), "SSE loop must be told to stop");
        assert!(active_client.is_none(), "active client must be cleared");
        let seen = events.lock().unwrap();
        assert_eq!(seen.len(), 1);
        match &seen[0] {
            ServerEvent::Disconnected { reason } => {
                assert_eq!(reason, "The local server stopped (exit 42)");
            }
            other => panic!("expected Disconnected, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn t09_tr16_watched_launcher_emits_disconnected_when_script_exits_after_ready() {
        run_watched_launcher_exits_after_ready().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn t09_tr16_watched_launcher_keeps_stdin_open_and_shuts_down_quietly() {
        let dir = std::env::temp_dir().join(format!("ppd-t09-stdin-{}", uuid::Uuid::new_v4()));
        // Exits as soon as stdin hits EOF, mimicking `pi-pocket --desktop`.
        let child = spawn_temp_shell_script(
            &dir,
            "wait-stdin-eof.sh",
            "#!/bin/sh\ncat >/dev/null\nexit 7\n",
        )
        .expect("spawn stdin-watching launcher");

        let (exit_tx, mut exit_rx) = tokio_mpsc::unbounded_channel();
        let watched = watch_managed_child(child, 3, exit_tx);

        // Stdin must remain open while watched, so the script does not exit on its own.
        assert!(
            tokio::time::timeout(Duration::from_millis(120), exit_rx.recv())
                .await
                .is_err(),
            "watch_managed_child must not close stdin prematurely"
        );

        // Intentional shutdown closes stdin and must NOT emit an unexpected LauncherExit.
        tokio::time::timeout(Duration::from_secs(5), watched.shutdown())
            .await
            .expect("intentional shutdown finishes cleanly");
        assert!(
            exit_rx.try_recv().is_err(),
            "intentional shutdown must not report unexpected exit"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t09_tr07_local_auth_refusal_rereads_config_once_then_opens_connect() {
        let dir = std::env::temp_dir().join(format!("ppd-t09-auth-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), r#"{"ownerToken":"rotated-tok"}"#).unwrap();

        let retry_done = AtomicBool::new(false);
        let local_refused = AuthRefused {
            choice: 1,
            url: "http://127.0.0.1:8787".into(),
            token: "old-tok".into(),
            local: true,
        };

        // First refusal for local server: reads config.json and reconnects with the new token.
        assert_eq!(
            resolve_auth_refusal(&local_refused, Some(&dir), &retry_done),
            AuthRecovery::Reconnect {
                url: "http://127.0.0.1:8787".into(),
                token: "rotated-tok".into(),
            }
        );

        // Second refusal before a successful Hello: must NOT retry again; open Connect sheet.
        let second_refused = AuthRefused {
            choice: 1,
            url: "http://127.0.0.1:8787".into(),
            token: "rotated-tok".into(),
            local: true,
        };
        assert_eq!(
            resolve_auth_refusal(&second_refused, Some(&dir), &retry_done),
            AuthRecovery::OpenConnect {
                url: "http://127.0.0.1:8787".into(),
            }
        );

        // Fresh retry flag, but config.json still has the same refused token: open Connect sheet.
        let fresh_same = AtomicBool::new(false);
        assert_eq!(
            resolve_auth_refusal(&second_refused, Some(&dir), &fresh_same),
            AuthRecovery::OpenConnect {
                url: "http://127.0.0.1:8787".into(),
            }
        );

        // Remote server: never reads local config.json; opens Connect sheet directly.
        let remote_retry = AtomicBool::new(false);
        let remote_refused = AuthRefused {
            choice: 2,
            url: "https://remote.example.com".into(),
            token: "old-tok".into(),
            local: false,
        };
        assert_eq!(
            resolve_auth_refusal(&remote_refused, Some(&dir), &remote_retry),
            AuthRecovery::OpenConnect {
                url: "https://remote.example.com".into(),
            }
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t09_tr07_intercept_auth_refusal_routes_refusal_and_resets_retry_on_hello() {
        use std::sync::Mutex;

        let forwarded: Arc<Mutex<Vec<ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let forwarded = forwarded.clone();
            Arc::new(move |ev| forwarded.lock().unwrap().push(ev))
        };
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let retry_done = Arc::new(AtomicBool::new(true));
        let wrapped = intercept_auth_refusal(
            emit_srv,
            AuthRefused {
                choice: 5,
                url: "http://127.0.0.1:8787".into(),
                token: "tok-a".into(),
                local: true,
            },
            tx,
            retry_done.clone(),
        );

        // Normal Disconnect passes through untouched.
        wrapped(ServerEvent::Disconnected {
            reason: "Other reason".into(),
        });
        assert!(rx.try_recv().is_err());
        assert_eq!(forwarded.lock().unwrap().len(), 1);

        // Hello clears retry_done so future token rotations can retry once again.
        let hello = pp_protocol::sse::parse_sse_event(
            "hello",
            r#"{"connection":"c1","user":{"id":"u1","name":"Owner","role":"owner"}}"#,
        )
        .expect("parse hello");
        wrapped(hello);
        assert!(!retry_done.load(Ordering::SeqCst));
        assert_eq!(forwarded.lock().unwrap().len(), 2);

        // AUTH_REFUSED_REASON is intercepted and routed to the worker loop instead of forwarded.
        wrapped(ServerEvent::Disconnected {
            reason: AUTH_REFUSED_REASON.to_string(),
        });
        assert_eq!(forwarded.lock().unwrap().len(), 2);
        let caught = rx.try_recv().expect("auth refusal must be sent to worker");
        assert_eq!(caught.choice, 5);
        assert_eq!(caught.token, "tok-a");
        assert!(caught.local);
    }

    #[test]
    fn t09_connect_sheet_renders_disconnect_reason_and_start_button_without_overflow() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use rune::{Env, Runtime};

        for reason in [AUTH_REFUSED_REASON, "The local server stopped (exit 42)"] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.apply_backend_event(crate::worker::BackendEvent::Server(
                ServerEvent::Disconnected {
                    reason: reason.to_string(),
                },
            ));
            st.run_named_action("connect");
            assert_eq!(st.app.active_modal, Some(ActiveModal::Connect));

            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1280.0, 800.0),
                Env::new(true, 1.0),
            );
            for step in 0..3 {
                rt.frame(step as f64 * 0.5);
            }

            let elements = rt.elements();
            let texts: Vec<&str> = elements
                .iter()
                .filter(|e| !e.exiting)
                .filter_map(|e| e.text.as_deref())
                .collect();
            assert!(
                texts.iter().any(|t| t.contains(reason)),
                "Connect sheet must display {reason:?}, saw {texts:?}"
            );
            assert!(
                texts.iter().any(|t| t.contains("Start Local Pi Pocket Server")),
                "Connect sheet must offer Start Local Pi Pocket Server"
            );
            assert_no_horizontal_overflow(&rt, "connect", reason);
        }
    }

    /// X-134: `blocked_app_owned_update` on an unreachable server formats its reason through
    /// `user_facing_error` (no `http://` and no `error sending request`).
    #[tokio::test]
    async fn t58_x134_blocked_app_owned_update_uses_user_facing_error() {
        let (reserved, unreachable) = crate::worker::tests::reserve_refused_loopback_url().await;

        let client = PocketClient::new(&unreachable, "tok").unwrap();
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(|_| {});
        let msg = blocked_app_owned_update(&client, &emit_srv)
            .await
            .expect("unreachable server must return a refusal message");
        drop(reserved);
        let lower = msg.to_ascii_lowercase();
        assert!(
            !lower.contains("http://")
                && !lower.contains("error sending request")
                && !lower.contains("for url"),
            "X-134: blocked_app_owned_update leaked raw transport text: {msg:?}"
        );
    }

    /// X-164: `spawn_temp_shell_script` runs the script through `sh <path>` without marking the
    /// written file executable, avoiding direct `execve` (and thus `ETXTBSY`).
    #[cfg(unix)]
    #[tokio::test]
    async fn t69_x164_spawn_temp_shell_script_avoids_direct_exec() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("ppd-t69-helper-{}", uuid::Uuid::new_v4()));
        let mut child = spawn_temp_shell_script(&dir, "check.sh", "exit 17\n")
            .expect("spawn via sh without executable mode");
        let mode = std::fs::metadata(dir.join("check.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o111,
            0,
            "temp script should not need executable bits when launched through sh"
        );

        let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .expect("script must exit promptly")
            .expect("wait on script child");
        assert_eq!(status.code(), Some(17));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// X-164: stress test calling the watched-launcher script-exit test body 50 times concurrently
    /// across worker threads to verify parallel fork/exec never hits `ETXTBSY` ("Text file busy").
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "X-164 stress test: runs watched-launcher script spawn 50 times"]
    async fn t69_x164_watched_launcher_exits_after_ready_50x() {
        let mut set = tokio::task::JoinSet::new();
        for _ in 0..50 {
            set.spawn(run_watched_launcher_exits_after_ready());
            if set.len() >= 8 {
                set.join_next()
                    .await
                    .expect("join set non-empty")
                    .expect("watched-launcher iteration panicked");
            }
        }
        while let Some(res) = set.join_next().await {
            res.expect("watched-launcher iteration panicked");
        }
    }

    /// X-171: a start task that is cancelled after it spawned the server stops that server. The
    /// stand-in ignores the end of its input, so only the stop of the start guard ends it.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn connfix4_x171_cancelled_start_kills_spawned_server() {
        let dir = std::env::temp_dir().join(format!("ppd-x171-{}", uuid::Uuid::new_v4()));
        let child = spawn_temp_shell_script(
            &dir,
            "stubborn-server.sh",
            "#!/bin/sh\nexec sleep 600\n",
        )
        .expect("spawn stand-in server");
        let pid = child.id().expect("the stand-in runs");
        let alive = |pid: u32| {
            std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| !stat.contains(") Z "))
        };
        assert!(alive(pid));

        // The start task holds the spawned server, as `try_spawn_and_wait` does while it waits
        // for the server to answer; then the worker cancels it (`cancel_bootstrap`).
        let (held_tx, held_rx) = oneshot::channel();
        let start = tokio::spawn(async move {
            let _child = StartedChild::new(child, ServerStops::default());
            let _ = held_tx.send(());
            std::future::pending::<()>().await;
        });
        held_rx.await.expect("the start task holds the server");
        start.abort();
        let _ = start.await;

        let mut gone = false;
        for _ in 0..300 {
            if !alive(pid) {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !gone {
            let _ = std::process::Command::new("kill")
                .arg("-9")
                .arg(pid.to_string())
                .status();
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(gone, "X-171: the server of a cancelled start must stop");
    }
}
