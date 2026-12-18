use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pp_protocol::{
    NoticeEvent, PocketClient, ProtocolError, ServerEvent, UpdatesStatus, access_mode_label,
    compat,
    discovery::{
        ServerInstallSource, discover_local_server, ensure_server_installed, is_pid_or_descendant,
        locate_node_runtime, read_server_package_version, spawn_server_from_source_with_access,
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
    match tokio::time::timeout(timeout, client.get_json::<serde_json::Value>("/api/me")).await {
        Ok(Ok(_)) => true,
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

        if let Some((url, token)) = probe_spawned_server(data_dir, child_pid).await {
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
}
