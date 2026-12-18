use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use pp_protocol::{
    ConversationId, NoticeEvent, PocketClient, ServerEvent, UpdatesStatus, access_mode_label,
    compat,
    discovery::{
        ServerInstallSource, default_data_dir, discover_local_server, ensure_server_installed,
        locate_node_runtime, read_launcher_access_mode, read_server_package_version,
        spawn_server_from_source_with_access,
    },
    is_valid_access_mode,
};
use pp_state::{AppAction, ConnectionStatus, LocalPrefs};
use rune::AppHandle;
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::{info, warn};

use super::{BackendCommand, BackendEvent, cmd_agy, cmd_panels, dispatch::execute_command, events_loop};
use crate::app_state::DesktopState;

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub url: Option<String>,
    pub token: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub repo_dir: PathBuf,
    pub auto_spawn: bool,
    pub access_mode: Option<String>,
    pub demo_scene: Option<String>,
}

impl LaunchConfig {
    pub fn from_env_and_args() -> Self {
        let mut url = std::env::var("PI_POCKET_URL").ok().filter(|s| !s.is_empty());
        let mut token = std::env::var("PI_POCKET_TOKEN")
            .ok()
            .filter(|s| !s.is_empty());
        let mut data_dir = std::env::var("PI_POCKET_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut access_mode = std::env::var("PI_POCKET_ACCESS")
            .ok()
            .filter(|s| is_valid_access_mode(s));
        let repo_dir = std::env::var("PI_POCKET_REPO")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/mnt/games/Development/pi-pocket"));
        let mut auto_spawn = true;
        let mut demo_scene = None;

        let args: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--url" if i + 1 < args.len() => {
                    url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--token" if i + 1 < args.len() => {
                    token = Some(args[i + 1].clone());
                    i += 2;
                }
                "--data-dir" if i + 1 < args.len() => {
                    data_dir = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--access" | "-a" if i + 1 < args.len() => {
                    if is_valid_access_mode(&args[i + 1]) {
                        access_mode = Some(args[i + 1].clone());
                    }
                    i += 2;
                }
                "--spawn-server" => {
                    auto_spawn = true;
                    i += 1;
                }
                "--no-auto-spawn" => {
                    auto_spawn = false;
                    i += 1;
                }
                "--demo" => {
                    demo_scene = Some(
                        args.get(i + 1)
                            .filter(|s| !s.starts_with('-'))
                            .cloned()
                            .unwrap_or_else(|| "chat".to_string()),
                    );
                    if args.get(i + 1).is_some_and(|s| !s.starts_with('-')) {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }

        Self {
            url,
            token,
            data_dir,
            repo_dir,
            auto_spawn,
            access_mode,
            demo_scene,
        }
    }
}
/// Spawns the background Tokio runtime thread that drives SSE streaming and HTTP actions.
pub fn spawn_backend_worker(
    cfg: LaunchConfig,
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
            let subagents_seq = Arc::new(AtomicU64::new(0));
            let last_desktop_theme_stamp: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let mut active_client: Option<PocketClient> = None;
            let mut sse_shutdown: Option<watch::Sender<bool>> = None;
            type BootstrapResult = Option<SpawnedServer>;
            enum AccessSwitchOutcome {
                Switched {
                    child: tokio::process::Child,
                    url: String,
                    token: String,
                    mode: String,
                    app_owned: bool,
                },
                Failed {
                    mode: String,
                    message: String,
                    external_command: Option<String>,
                },
            }
            let mut browser_frames_task: Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)> =
                None;
            let mut agy_poll_task: Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)> =
                None;
            let mut spawned_child: Option<tokio::process::Child> = None;
            let mut current_access_mode: String = cfg
                .access_mode
                .clone()
                .filter(|m| is_valid_access_mode(m))
                .or_else(|| {
                    if cfg!(test) {
                        None
                    } else {
                        let data_dir = cfg.data_dir.clone().unwrap_or_else(default_data_dir);
                        read_launcher_access_mode(&data_dir).or_else(|| {
                            LocalPrefs::load()
                                .access_mode
                                .filter(|m| is_valid_access_mode(m))
                        })
                    }
                })
                .unwrap_or_else(|| "local".to_string());
            let (bootstrap_tx, mut bootstrap_rx) =
                tokio_mpsc::unbounded_channel::<BootstrapResult>();
            let mut bootstrap_task: Option<tokio::task::JoinHandle<()>> = None;
            let (access_switch_tx, mut access_switch_rx) =
                tokio_mpsc::unbounded_channel::<AccessSwitchOutcome>();
            let mut access_switch_task: Option<tokio::task::JoinHandle<()>> = None;
            let mut switch_seq: u64 = 0;
            let mut desktop_theme_polling = false;

            let cancel_bootstrap = |slot: &mut Option<tokio::task::JoinHandle<()>>| {
                if let Some(handle) = slot.take() {
                    handle.abort();
                }
            };

            let launch_bootstrap = |slot: &mut Option<tokio::task::JoinHandle<()>>,
                                    repo_dir: PathBuf,
                                    data_dir: Option<PathBuf>,
                                    access_mode: String,
                                    ui_handle: AppHandle<DesktopState>,
                                    emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync>,
                                    tx: tokio_mpsc::UnboundedSender<BootstrapResult>| {
                if let Some(prev) = slot.take() {
                    prev.abort();
                }
                *slot = Some(tokio::spawn(async move {
                    let result = try_spawn_and_wait(
                        &repo_dir,
                        data_dir.as_deref(),
                        Some(access_mode.as_str()),
                        &ui_handle,
                        &emit_srv,
                    )
                    .await;
                    let _ = tx.send(result);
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

            let start_connection = |url: String,
                                    token: String,
                                    tab_id: &str,
                                    sse_shutdown: &mut Option<watch::Sender<bool>>,
                                    active_client: &mut Option<PocketClient>,
                                    shared_conn_id: &Arc<Mutex<Option<String>>>,
                                    last_stamp: &Arc<Mutex<Option<String>>>,
                                    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>| {
                if let Some(prev) = sse_shutdown.take() {
                    let _ = prev.send(true);
                }
                if let Ok(mut guard) = shared_conn_id.lock() {
                    *guard = None;
                }
                match PocketClient::new(&url, &token) {
                    Ok(client) => {
                        *active_client = Some(client.clone());
                        let (sd_tx, sd_rx) = watch::channel(false);
                        *sse_shutdown = Some(sd_tx);

                        let emit_cb = emit_srv.clone();
                        let conn_id_slot = shared_conn_id.clone();
                        let stamp_slot = last_stamp.clone();
                        let sse_client = client.clone();
                        let tab = tab_id.to_string();
                        events_loop::spawn_sse_loop(
                            client,
                            tab,
                            sd_rx,
                            emit_cb,
                            conn_id_slot,
                            stamp_slot,
                            sse_client,
                        );
                    }
                    Err(e) => {
                        emit_srv(ServerEvent::Disconnected {
                            reason: format!("Invalid server URL: {e}"),
                        });
                    }
                }
            };

            // Initial connection / auto-discovery & seamless local server bootstrap
            if let Some(url) = cfg.url.clone() {
                let token = cfg.token.clone().unwrap_or_default();
                start_connection(
                    url,
                    token,
                    &tab_id,
                    &mut sse_shutdown,
                    &mut active_client,
                    &shared_connection_id,
                    &last_desktop_theme_stamp,
                    &emit_server,
                );
            } else if let Some((url, token, detected_access)) =
                probe_local_server(cfg.data_dir.as_deref()).await
            {
                if let Some(mode) = detected_access {
                    current_access_mode = mode.clone();
                    emit(BackendEvent::DetectedServerAccess { mode, url: None });
                }
                info!(url = %url, access = %current_access_mode, "Connected directly to running local Pi Pocket server");
                start_connection(
                    url,
                    token,
                    &tab_id,
                    &mut sse_shutdown,
                    &mut active_client,
                    &shared_connection_id,
                    &last_desktop_theme_stamp,
                    &emit_server,
                );
            } else if cfg.auto_spawn {
                launch_bootstrap(
                    &mut bootstrap_task,
                    cfg.repo_dir.clone(),
                    cfg.data_dir.clone(),
                    current_access_mode.clone(),
                    ui.clone(),
                    emit_server.clone(),
                    bootstrap_tx.clone(),
                );
            } else {
                emit_server(ServerEvent::Disconnected {
                    reason: "No running local Pi Pocket server found. Connect or start one.".into(),
                });
            }

            // 6-second Omarchy desktop theme poll timer
            let mut theme_poll_interval = tokio::time::interval(Duration::from_secs(6));
            theme_poll_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Consume immediate first tick
            theme_poll_interval.tick().await;

            // Command dispatch + periodic desktop theme sync loop
            loop {
                tokio::select! {
                    Some(bootstrap_result) = bootstrap_rx.recv() => {
                        bootstrap_task = None;
                        if let Some(SpawnedServer { child, url, token, app_owned }) = bootstrap_result {
                            spawned_child = Some(child);
                            server_app_owned.store(app_owned, Ordering::Relaxed);
                            start_connection(
                                url,
                                token,
                                &tab_id,
                                &mut sse_shutdown,
                                &mut active_client,
                                &shared_connection_id,
                                &last_desktop_theme_stamp,
                                &emit_server,
                            );
                        }
                    }
                    Some(switch_outcome) = access_switch_rx.recv() => {
                        access_switch_task = None;
                        match switch_outcome {
                            AccessSwitchOutcome::Switched {
                                child,
                                url,
                                token,
                                mode,
                                app_owned,
                            } => {
                                spawned_child = Some(child);
                                server_app_owned.store(app_owned, Ordering::Relaxed);
                                current_access_mode = mode.clone();
                                start_connection(
                                    url.clone(),
                                    token,
                                    &tab_id,
                                    &mut sse_shutdown,
                                    &mut active_client,
                                    &shared_connection_id,
                                    &last_desktop_theme_stamp,
                                    &emit_server,
                                );
                                emit(BackendEvent::AccessModeSwitched {
                                    mode: mode.clone(),
                                    url: Some(url),
                                    message: format!(
                                        "Server access switched to {}",
                                        access_mode_label(&mode)
                                    ),
                                });
                            }
                            AccessSwitchOutcome::Failed {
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
                    _ = theme_poll_interval.tick(), if desktop_theme_polling => {
                        if let Some(client) = active_client.clone() {
                            let emit_poll = emit_server.clone();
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
                                cancel_bootstrap(&mut bootstrap_task);
                                cancel_bootstrap(&mut access_switch_task);
                                stop_browser_frames(&mut browser_frames_task);
                                stop_agy_polling(&mut agy_poll_task);
                                server_app_owned.store(false, Ordering::Relaxed);
                                start_connection(
                                    url,
                                    token,
                                    &tab_id,
                                    &mut sse_shutdown,
                                    &mut active_client,
                                    &shared_connection_id,
                                    &last_desktop_theme_stamp,
                                    &emit_server,
                                );
                            }
                            BackendCommand::App(AppAction::SpawnLocalServer) => {
                                cancel_bootstrap(&mut access_switch_task);
                                stop_browser_frames(&mut browser_frames_task);
                                stop_agy_polling(&mut agy_poll_task);
                                if let Some((url, token, detected_access)) =
                                    probe_local_server(cfg.data_dir.as_deref()).await
                                {
                                    if let Some(mode) = detected_access {
                                        current_access_mode = mode.clone();
                                        emit(BackendEvent::DetectedServerAccess {
                                            mode,
                                            url: None,
                                        });
                                    }
                                    cancel_bootstrap(&mut bootstrap_task);
                                    server_app_owned.store(false, Ordering::Relaxed);
                                    start_connection(
                                        url,
                                        token,
                                        &tab_id,
                                        &mut sse_shutdown,
                                        &mut active_client,
                                        &shared_connection_id,
                                        &last_desktop_theme_stamp,
                                        &emit_server,
                                    );
                                } else if bootstrap_task
                                    .as_ref()
                                    .is_some_and(|handle| !handle.is_finished())
                                {
                                    emit_server(ServerEvent::Notice(NoticeEvent {
                                        level: "info".into(),
                                        message: "Local Pi Pocket server is already starting…"
                                            .into(),
                                    }));
                                } else {
                                    if let Some(old) = spawned_child.take() {
                                        shutdown_managed_child(old).await;
                                    }
                                    launch_bootstrap(
                                        &mut bootstrap_task,
                                        cfg.repo_dir.clone(),
                                        cfg.data_dir.clone(),
                                        current_access_mode.clone(),
                                        ui.clone(),
                                        emit_server.clone(),
                                        bootstrap_tx.clone(),
                                    );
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
                                current_access_mode = mode.clone();
                                cancel_bootstrap(&mut bootstrap_task);
                                cancel_bootstrap(&mut access_switch_task);

                                if let Some(old_child) = spawned_child.take() {
                                    stop_browser_frames(&mut browser_frames_task);
                                    stop_agy_polling(&mut agy_poll_task);
                                    if let Some(sd) = sse_shutdown.take() {
                                        let _ = sd.send(true);
                                    }
                                    active_client = None;

                                    let repo_dir = cfg.repo_dir.clone();
                                    let data_dir = cfg.data_dir.clone();
                                    let ui_handle = ui.clone();
                                    let emit_srv = emit_server.clone();
                                    let tx = access_switch_tx.clone();
                                    access_switch_task = Some(tokio::spawn(async move {
                                        emit_srv(ServerEvent::Notice(NoticeEvent {
                                            level: "info".into(),
                                            message: format!(
                                                "Restarting Pi Pocket server in {} mode…",
                                                access_mode_label(&mode)
                                            ),
                                        }));
                                        shutdown_managed_child(old_child).await;
                                        match try_spawn_and_wait(
                                            &repo_dir,
                                            data_dir.as_deref(),
                                            Some(mode.as_str()),
                                            &ui_handle,
                                            &emit_srv,
                                        )
                                        .await
                                        {
                                            Some(SpawnedServer { child, url, token, app_owned }) => {
                                                let _ = tx.send(AccessSwitchOutcome::Switched {
                                                    child,
                                                    url,
                                                    token,
                                                    mode,
                                                    app_owned,
                                                });
                                            }
                                            None => {
                                                let hint = match mode.as_str() {
                                                    "cloudflare" => "Ensure internet access is available and cloudflared can run.",
                                                    "tailscale" | "tailscale-serve" => "Ensure Tailscale is installed, running, and connected on this machine.",
                                                    "lan" => "Ensure a local network interface is connected.",
                                                    _ => "Check your local Pi Pocket server installation.",
                                                };
                                                let _ = tx.send(AccessSwitchOutcome::Failed {
                                                    mode: mode.clone(),
                                                    message: format!(
                                                        "Failed to start Pi Pocket server in {} mode. {hint}",
                                                        access_mode_label(&mode)
                                                    ),
                                                    external_command: None,
                                                });
                                            }
                                        }
                                    }));
                                } else if cfg.url.is_none()
                                    && probe_local_server(cfg.data_dir.as_deref()).await.is_none()
                                {
                                    // No local server currently running — start a managed server in the requested mode.
                                    stop_browser_frames(&mut browser_frames_task);
                                    stop_agy_polling(&mut agy_poll_task);
                                    if let Some(sd) = sse_shutdown.take() {
                                        let _ = sd.send(true);
                                    }
                                    active_client = None;

                                    let repo_dir = cfg.repo_dir.clone();
                                    let data_dir = cfg.data_dir.clone();
                                    let ui_handle = ui.clone();
                                    let emit_srv = emit_server.clone();
                                    let tx = access_switch_tx.clone();
                                    access_switch_task = Some(tokio::spawn(async move {
                                        match try_spawn_and_wait(
                                            &repo_dir,
                                            data_dir.as_deref(),
                                            Some(mode.as_str()),
                                            &ui_handle,
                                            &emit_srv,
                                        )
                                        .await
                                        {
                                            Some(SpawnedServer { child, url, token, app_owned }) => {
                                                let _ = tx.send(AccessSwitchOutcome::Switched {
                                                    child,
                                                    url,
                                                    token,
                                                    mode,
                                                    app_owned,
                                                });
                                            }
                                            None => {
                                                let _ = tx.send(AccessSwitchOutcome::Failed {
                                                    mode: mode.clone(),
                                                    message: format!(
                                                        "Failed to start Pi Pocket server in {} mode.",
                                                        access_mode_label(&mode)
                                                    ),
                                                    external_command: None,
                                                });
                                            }
                                        }
                                    }));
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
                                    let emit_poll = emit_server.clone();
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
                                let emit_frames = emit.clone();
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
                                let emit_agy = emit.clone();
                                let handle = cmd_agy::spawn_agy_polling(
                                    client,
                                    conv_id,
                                    run_id,
                                    sd_rx,
                                    emit_agy,
                                );
                                agy_poll_task = Some((sd_tx, handle));
                            }
                            other => {
                                let Some(client) = active_client.clone() else {
                                    if !other.is_passive() {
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
                                let emit_ev = emit.clone();
                                let emit_srv = emit_server.clone();
                                let tab = tab_id.clone();
                                let sub_seq = subagents_seq.clone();
                                let bg_map = bg_attempt_ids.clone();
                                if matches!(
                                    other,
                                    BackendCommand::App(AppAction::SwitchSession(_))
                                        | BackendCommand::ForkSession { .. }
                                        | BackendCommand::ResendEntry { .. }
                                ) {
                                    switch_seq += 1;
                                }
                                let seq = switch_seq;
                                let guard_update = server_app_owned.load(Ordering::Relaxed)
                                    && matches!(other, BackendCommand::ApplyUpdates { .. });
                                tokio::spawn(async move {
                                    if guard_update
                                        && let Some(reason) =
                                            blocked_app_owned_update(&client, &emit_srv).await
                                    {
                                        warn!("{reason}");
                                        emit_srv(ServerEvent::ActionError(reason));
                                        return;
                                    }
                                    execute_command(
                                        client, conn_id, tab, seq, sub_seq, bg_map, other,
                                        &emit_ev, &emit_srv,
                                    )
                                    .await;
                                });
                            }
                        }
                    }
                }
            }

            cancel_bootstrap(&mut bootstrap_task);
            cancel_bootstrap(&mut access_switch_task);
            stop_browser_frames(&mut browser_frames_task);
            stop_agy_polling(&mut agy_poll_task);
            if let Some(sd) = sse_shutdown.take() {
                let _ = sd.send(true);
            }
            if let Some(child) = spawned_child.take() {
                shutdown_managed_child(child).await;
            }
        });
    });
}

/// Gracefully shuts down a Desktop-managed `pi-pocket --desktop` launcher process.
///
/// Dropping `stdin` triggers the launcher's built-in `--desktop` EOF shutdown path, which cleanly
/// tears down any Cloudflare tunnel or Tailscale Serve mount and releases `launcher.lock`.
/// Falls back to SIGKILL if the process does not exit within 5 seconds.
async fn shutdown_managed_child(mut child: tokio::process::Child) {
    drop(child.stdin.take());
    if tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

async fn probe_local_server(
    data_dir: Option<&Path>,
) -> Option<(String, String, Option<String>)> {
    let found = discover_local_server(data_dir)?;
    let probe_client = PocketClient::new(&found.url, &found.token).ok()?;
    let probe = tokio::time::timeout(Duration::from_secs(2), probe_client.probe_info()).await;
    if matches!(probe, Ok(Ok(_))) {
        Some((found.url, found.token, found.access_mode))
    } else {
        None
    }
}

/// A server process that this window started and now waits on.
struct SpawnedServer {
    child: tokio::process::Child,
    url: String,
    token: String,
    /// The app installed this server (bundled or managed), so the app keeps it in the supported
    /// version range. A global install or a dev checkout belongs to the user.
    app_owned: bool,
}

fn is_app_owned_source(source: &ServerInstallSource) -> bool {
    matches!(
        source,
        ServerInstallSource::Bundled(_) | ServerInstallSource::Managed(_)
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

/// Adds the block reason to the blockers of an updates status, so the Updates screen shows it and
/// disables "Update & Restart". Other events pass unchanged.
fn guard_app_owned_update_event(ev: ServerEvent) -> ServerEvent {
    match ev {
        ServerEvent::UpdatesStatusLoaded(mut status) => {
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
async fn blocked_app_owned_update(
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
        Err(e) => Some(format!(
            "Could not check the server update before applying it: {e}"
        )),
    }
}

async fn try_spawn_and_wait(
    repo_dir: &Path,
    data_dir: Option<&Path>,
    access_mode: Option<&str>,
    ui: &AppHandle<DesktopState>,
    emit: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Option<SpawnedServer> {
    let set_discovering = || {
        ui.update(|st, _| {
            st.app.connection = ConnectionStatus::Discovering;
        });
    };
    let emit_notice = |level: &str, message: String| {
        emit(ServerEvent::Notice(NoticeEvent {
            level: level.to_string(),
            message,
        }));
    };

    set_discovering();

    let source = match ensure_server_installed(Some(repo_dir), |status| {
        info!("{status}");
        set_discovering();
        emit_notice("info", status.to_string());
    })
    .await
    {
        Ok(src) => src,
        Err(e) => {
            let msg = e.to_string();
            warn!("Failed to install/locate local Pi Pocket server: {msg}");
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    };

    let node_label = locate_node_runtime()
        .map(|n| n.label())
        .unwrap_or("system");
    let server_version = read_server_package_version(&source);
    let version_label = server_version.as_deref().unwrap_or("unknown version");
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

    let mut child = match spawn_server_from_source_with_access(&source, data_dir, None, access_mode)
    {
        Ok(c) => c,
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

    // Poll up to 30 seconds (120 × 250ms) for the freshly started server (and any Cloudflare
    // Quick Tunnel / Tailscale Serve setup) to write config.json and answer /api/pocket/info.
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_millis(250)).await;

        if let Some((url, token, _)) = probe_local_server(data_dir).await {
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
                child,
                url,
                token,
                app_owned,
            });
        }

        if let Ok(Some(status)) = child.try_wait() {
            let msg = format!(
                "Pi Pocket server ({}, {mode_label}) exited before becoming ready ({status})",
                source.label()
            );
            warn!("{msg}");
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    }

    shutdown_managed_child(child).await;
    let msg = format!(
        "Timed out waiting for Pi Pocket server ({mode_label}) to start"
    );
    warn!("{msg}");
    emit_notice("error", msg.clone());
    emit(ServerEvent::Disconnected { reason: msg });
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
