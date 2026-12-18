use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pp_protocol::{
    NoticeEvent, PocketClient, ServerEvent, UpdatesStatus, access_mode_label, compat,
    discovery::{
        ServerInstallSource, discover_local_server, ensure_server_installed, locate_node_runtime,
        read_server_package_version, spawn_server_from_source_with_access,
    },
    is_valid_access_mode,
};
use pp_state::ConnectionStatus;
use rune::AppHandle;
use tracing::{info, warn};

use crate::app_state::DesktopState;

/// Gracefully shuts down a Desktop-managed `pi-pocket --desktop` launcher process.
///
/// Dropping `stdin` triggers the launcher's built-in `--desktop` EOF shutdown path, which cleanly
/// tears down any Cloudflare tunnel or Tailscale Serve mount and releases `launcher.lock`.
/// Falls back to SIGKILL if the process does not exit within 5 seconds.
pub(super) async fn shutdown_managed_child(mut child: tokio::process::Child) {
    drop(child.stdin.take());
    if tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

pub(super) async fn probe_local_server(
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
pub(super) fn guard_app_owned_update_event(ev: ServerEvent) -> ServerEvent {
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
        Err(e) => Some(format!(
            "Could not check the server update before applying it: {e}"
        )),
    }
}

pub(super) async fn try_spawn_and_wait(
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
    use std::path::PathBuf;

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
