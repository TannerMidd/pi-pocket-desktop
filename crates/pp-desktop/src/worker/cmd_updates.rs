use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use pp_protocol::types::NoticeEvent;
use pp_protocol::{PocketClient, ProtocolError, ServerEvent, compat, discovery};
use serde_json::Value;
use tracing::warn;

use super::{BackendCommand, BackendEvent, user_facing_error};
use crate::proc_tree::ProcessTreeGuard;

/// Runs the `BackendCommand`s of the `updates` area (`settings.server` lane).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), ProtocolError> {
    match cmd {
        BackendCommand::LoadUpdatesStatus => {
            match client.get_updates_status().await {
                Ok(status) => {
                    emit_srv(ServerEvent::UpdatesStatusLoaded(status));
                }
                Err(err) => {
                    warn!("LoadUpdatesStatus failed: {err}");
                    emit(BackendEvent::UpdatesStatusFailed {
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::CheckUpdates => {
            match client.check_updates().await {
                Ok(status) => {
                    emit_srv(ServerEvent::UpdatesStatusLoaded(status));
                }
                Err(err) => {
                    warn!("CheckUpdates failed: {err}");
                    emit(BackendEvent::UpdatesCheckFailed {
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::ApplyUpdates {
            confirm_warning,
            allow_busy,
        } => {
            apply_updates(&client, confirm_warning, allow_busy, emit, emit_srv).await;
        }
        BackendCommand::UpdateManagedServer => {
            update_managed_server(emit, emit_srv).await;
        }
        other => unreachable!("cmd_updates got a command of another area: {other:?}"),
    }
    Ok(())
}

/// Returns a user-facing busy reason when `err` is an HTTP 409 refusing an update because
/// sessions are currently working.
pub(crate) fn busy_conflict_message(err: &ProtocolError) -> Option<String> {
    let ProtocolError::Api {
        status: 409,
        message,
        ..
    } = err
    else {
        return None;
    };
    let lower = message.to_ascii_lowercase();
    let looks_busy = lower.contains("busy")
        || lower.contains("works in a session")
        || lower.contains("work in a session")
        || lower.contains("sessions are working")
        || lower.contains("session is working")
        || lower.contains("active session");
    if looks_busy {
        Some(user_facing_error(err))
    } else {
        None
    }
}

async fn apply_updates(
    client: &PocketClient,
    confirm_warning: bool,
    allow_busy: bool,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    match client.apply_updates_with(confirm_warning, allow_busy).await {
        Ok(resp) => {
            let version = resp.version.trim().to_string();
            let notice_msg = if version.is_empty() {
                "Updating Pi Pocket. The app comes back after the restart.".to_string()
            } else {
                format!("Updating to {version}. The app comes back after the restart.")
            };
            emit(BackendEvent::UpdatesApplyStarted { version });
            emit_srv(ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                link: None,
                message: notice_msg,
                server_origin: super::server_origin_of(client.base_url()),
            }));
        }
        Err(err) => {
            if !allow_busy && let Some(message) = busy_conflict_message(&err) {
                emit(BackendEvent::UpdatesApplyBusy { message });
                return;
            }
            warn!("ApplyUpdates failed: {err}");
            let lost_contact = matches!(err, ProtocolError::Http(_));
            let error = if lost_contact {
                "Lost contact with the server. An update may still go on: checking status…"
                    .to_string()
            } else {
                user_facing_error(&err)
            };
            emit(BackendEvent::UpdatesApplyFailed {
                error,
                lost_contact,
            });
        }
    }
}

/// The `npm` arguments that install `spec` (`compat::server_update_spec`) into `managed_dir`.
pub(crate) fn managed_server_update_args(managed_dir: &Path, spec: &str) -> Vec<OsString> {
    vec![
        OsString::from("install"),
        OsString::from("--global"),
        OsString::from("--prefix"),
        managed_dir.as_os_str().to_os_string(),
        OsString::from("--no-audit"),
        OsString::from("--no-fund"),
        OsString::from("--omit=dev"),
        OsString::from("--ignore-scripts"),
        OsString::from(spec),
    ]
}

fn read_managed_installed_version(managed_dir: &Path) -> Option<String> {
    let candidates = [
        managed_dir
            .join("lib")
            .join("node_modules")
            .join(compat::SERVER_NPM_PACKAGE),
        managed_dir
            .join("node_modules")
            .join(compat::SERVER_NPM_PACKAGE),
        managed_dir.join("repo"),
    ];
    for pkg_dir in candidates {
        let entry = pkg_dir.join("bin").join("pi-pocket.js");
        if !entry.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(pkg_dir.join("package.json")) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if parsed.get("name").and_then(Value::as_str) != Some(compat::SERVER_NPM_PACKAGE) {
            continue;
        }
        if let Some(ver) = parsed
            .get("version")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            return Some(ver.to_string());
        }
    }
    None
}

fn has_managed_server_entry(managed_dir: &Path) -> bool {
    managed_dir
        .join("lib")
        .join("node_modules")
        .join(compat::SERVER_NPM_PACKAGE)
        .join("bin")
        .join("pi-pocket.js")
        .is_file()
        || managed_dir
            .join("node_modules")
            .join(compat::SERVER_NPM_PACKAGE)
            .join("bin")
            .join("pi-pocket.js")
            .is_file()
}

fn build_path_with_prefix(dir: &Path) -> OsString {
    let mut paths: Vec<PathBuf> = vec![dir.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

fn npm_command_for_node(node_bin: &Path) -> tokio::process::Command {
    let node_bin_dir = node_bin.parent();
    let npm_cli = node_bin_dir.and_then(|bin_dir| {
        let unix_cli = bin_dir.parent().map(|prefix| {
            prefix
                .join("lib")
                .join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js")
        });
        let win_cli = Some(
            bin_dir
                .join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js"),
        );
        unix_cli
            .filter(|p| p.is_file())
            .or_else(|| win_cli.filter(|p| p.is_file()))
    });

    #[cfg(windows)]
    let sibling_npm_names = ["npm.cmd", "npm"];
    #[cfg(not(windows))]
    let sibling_npm_names = ["npm"];

    let sibling_npm = node_bin_dir.and_then(|d| {
        sibling_npm_names
            .iter()
            .map(|name| d.join(name))
            .find(|p| p.is_file())
    });

    let mut cmd = if let Some(cli) = npm_cli {
        let mut c = tokio::process::Command::new(node_bin);
        c.arg(cli);
        c
    } else if let Some(npm_path) = sibling_npm {
        tokio::process::Command::new(npm_path)
    } else {
        #[cfg(windows)]
        {
            tokio::process::Command::new("npm.cmd")
        }
        #[cfg(not(windows))]
        {
            tokio::process::Command::new("npm")
        }
    };

    if let Some(bin_dir) = node_bin_dir {
        cmd.env("PATH", build_path_with_prefix(bin_dir));
    }
    cmd.env("NPM_CONFIG_UPDATE_NOTIFIER", "false")
        .env_remove("PI_POCKET_TOKEN")
        .env_remove("PI_POCKET_URL");
    pp_protocol::proc_util::no_console_async(&mut cmd);
    cmd
}

/// The longest time that the managed npm install runs: as the web's server update
/// (`NPM_TIMEOUT_MS` in `src/server/updates.ts`).
const NPM_INSTALL_LIMIT: Duration = Duration::from_secs(20 * 60);

async fn run_npm_install(node_bin: &Path, args: &[OsString]) -> Result<(), String> {
    run_npm_install_within(node_bin, args, NPM_INSTALL_LIMIT).await
}

/// Runs the npm install, at most `limit` (CONN-FIX-8). When the limit ends, or when the task of
/// the update stops (the app quits), npm and every process under it stop: no install runs on in
/// the managed folder.
async fn run_npm_install_within(
    node_bin: &Path,
    args: &[OsString],
    limit: Duration,
) -> Result<(), String> {
    let mut cmd = npm_command_for_node(node_bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // X-257: the child is killed when it drops, on every platform.
    cmd.kill_on_drop(true);
    let child = cmd
        .spawn()
        .map_err(|err| format!("Could not run npm install: {err}"))?;
    let pid = child.id();
    let mut run = std::pin::pin!(tokio::time::timeout(limit, child.wait_with_output()));
    // X-257: declared after `run`, so it drops first when the task stops: the tree is listed
    // and killed while npm still runs. A kill of npm first (`kill_on_drop`) gives its children
    // a new parent, and no walk finds them after that.
    let mut tree = ProcessTreeGuard::new(pid);
    let out = match run.as_mut().await {
        Ok(Ok(out)) => {
            tree.disarm();
            out
        }
        Ok(Err(err)) => return Err(format!("Could not run npm install: {err}")),
        Err(_) => {
            drop(tree);
            return Err("Could not update the managed server: npm did not finish in time.".into());
        }
    };

    if out.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let detail = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("npm exited with an error");
    Err(format!("Could not update the managed server: {detail}"))
}

fn node_prepare_error_message(err: &ProtocolError) -> String {
    format!(
        "Could not prepare Node.js for server update: {}",
        user_facing_error(err)
    )
}

async fn update_managed_server(
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    let managed_dir = discovery::managed_server_dir();
    let node_bin = match discovery::ensure_node_installed(|_| {}).await {
        Ok(path) => path,
        Err(err) => {
            warn!("Could not prepare Node.js for server update: {err}");
            let msg = node_prepare_error_message(&err);
            emit(BackendEvent::ManagedServerUpdateFailed { error: msg });
            return;
        }
    };

    let profile = super::spawn::launch_data_dir();
    update_managed_server_with(&managed_dir, &profile, emit, emit_srv, |args| {
        let node = node_bin.clone();
        let owned_args = args.to_vec();
        async move { run_npm_install(&node, &owned_args).await }
    })
    .await;
}

/// Installs [`compat::server_update_spec`] into `managed_dir` using `runner`, never below the version
/// that is there or that the profile in `data_dir` needs, and emits
/// [`BackendEvent::ManagedServerUpdated`] or [`BackendEvent::ManagedServerUpdateFailed`].
pub(crate) async fn update_managed_server_with<F, Fut>(
    managed_dir: &Path,
    data_dir: &Path,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    runner: F,
) where
    F: FnOnce(&[OsString]) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    if let Err(err) = std::fs::create_dir_all(managed_dir) {
        let msg = format!(
            "Could not create managed server folder {}: {err}",
            managed_dir.display()
        );
        warn!("{msg}");
        emit(BackendEvent::ManagedServerUpdateFailed { error: msg });
        return;
    }

    let installed = read_managed_installed_version(managed_dir);
    let floors = [
        installed.as_deref().and_then(|version| version.parse().ok()),
        discovery::profile_kind(data_dir).min_server(),
    ];
    let Some(spec) = compat::server_update_spec(floors.into_iter().flatten()) else {
        let msg = format!(
            "The installed Pi Pocket server is newer than this app supports ({}). \
             Update Pi Pocket Desktop.",
            compat::supported_label()
        );
        warn!("{msg}");
        emit(BackendEvent::ManagedServerUpdateFailed { error: msg });
        return;
    };
    let args = managed_server_update_args(managed_dir, &spec);
    if let Err(err) = runner(&args).await {
        warn!("UpdateManagedServer failed: {err}");
        emit(BackendEvent::ManagedServerUpdateFailed { error: err });
        return;
    }

    if !has_managed_server_entry(managed_dir) {
        let msg = format!(
            "npm finished, but the managed Pi Pocket server entry was not found in {}.",
            managed_dir.display()
        );
        warn!("{msg}");
        emit(BackendEvent::ManagedServerUpdateFailed { error: msg });
        return;
    }

    let version = read_managed_installed_version(managed_dir);
    let managed_dir_str = managed_dir.display().to_string();
    let notice = match version.as_deref() {
        Some(ver) => format!(
            "Installed Pi Pocket server v{ver} in the managed folder. Restart the server to use it."
        ),
        None => format!(
            "Updated the managed Pi Pocket server ({}). Restart the server to use it.",
            compat::supported_label()
        ),
    };
    emit(BackendEvent::ManagedServerUpdated {
        version,
        managed_dir: managed_dir_str,
    });
    emit_srv(ServerEvent::Notice(NoticeEvent {
        level: "info".into(),
        link: None,
        message: notice,
        server_origin: None,
    }));
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::{PocketClient, ServerEvent, compat};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::app_state::DesktopState;
    use crate::worker::dispatch::execute_command;
    use crate::worker::{BackendCommand, BackendEvent};

    use super::{managed_server_update_args, update_managed_server_with};

    async fn mock_updates_apply_server() -> (
        String,
        Arc<Mutex<Vec<(String, String, Value)>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback mock server");
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<(String, String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_srv = seen.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let seen_srv = seen_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut first = req.lines().next().unwrap_or("").split_whitespace();
                    let method = first.next().unwrap_or("").to_string();
                    let path = first.next().unwrap_or("").to_string();
                    let body_str = req.split("\r\n\r\n").nth(1).unwrap_or("").trim();
                    let body_json: Value =
                        serde_json::from_str(body_str).unwrap_or(Value::Null);
                    seen_srv
                        .lock()
                        .unwrap()
                        .push((method.clone(), path.clone(), body_json.clone()));

                    let (status, resp_body) = if path.ends_with("/updates/apply") {
                        let allow_busy = body_json
                            .get("allowBusy")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        if !allow_busy {
                            (
                                "409 Conflict",
                                r#"{"error":"Pi works in a session now: update when it is done."}"#,
                            )
                        } else {
                            ("200 OK", r#"{"restarting":true,"version":"0.36.2"}"#)
                        }
                    } else {
                        ("404 Not Found", r#"{"error":"Not found"}"#)
                    };

                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), seen, task)
    }

    #[tokio::test]
    async fn b112c_p186_apply_409_busy_then_apply_anyway_posts_allow_busy() {
        let (base_url, seen, server_task) = mock_updates_apply_server().await;
        let client = PocketClient::new(&base_url, "test-token").expect("client");

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        let bg_map = Arc::new(Mutex::new(HashMap::new()));

        // 1. First Apply without allow_busy hits 409 busy -> UpdatesApplyBusy (state "busy").
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            bg_map.clone(),
            BackendCommand::ApplyUpdates {
                confirm_warning: false,
                allow_busy: false,
            },
            &emit,
            &emit_srv,
        )
        .await;

        let captured = events.lock().unwrap().clone();
        assert!(
            captured.iter().any(|ev| matches!(
                ev,
                BackendEvent::UpdatesApplyBusy { message }
                    if message.contains("works in a session")
            )),
            "409 busy must emit UpdatesApplyBusy, got: {captured:?}"
        );
        assert!(
            !captured
                .iter()
                .any(|ev| matches!(ev, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "409 busy must not also emit ActionError, got: {captured:?}"
        );

        let mut st = DesktopState::new_with_demo(None, None, false);
        for ev in captured {
            st.apply_backend_event(ev);
        }
        assert!(
            st.updates.apply_busy.is_some(),
            "DesktopState must enter busy state after 409 busy"
        );
        assert!(
            st.updates.polling_since.is_none(),
            "409 busy must not start restart polling"
        );

        // 2. Apply anyway posts allowBusy: true and starts restart polling.
        events.lock().unwrap().clear();
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            2,
            bg_map,
            BackendCommand::ApplyUpdates {
                confirm_warning: false,
                allow_busy: true,
            },
            &emit,
            &emit_srv,
        )
        .await;

        let calls = seen.lock().unwrap().clone();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "POST");
        assert!(calls[0].1.ends_with("/updates/apply"), "got {}", calls[0].1);
        assert_eq!(
            calls[0].2,
            json!({ "confirmWarning": false, "allowBusy": false })
        );
        assert_eq!(
            calls[1].2,
            json!({ "confirmWarning": false, "allowBusy": true })
        );

        let captured2 = events.lock().unwrap().clone();
        assert!(
            captured2.iter().any(|ev| matches!(
                ev,
                BackendEvent::UpdatesApplyStarted { version } if version == "0.36.2"
            )),
            "Apply anyway must emit UpdatesApplyStarted, got: {captured2:?}"
        );
        st.now_secs = 25.0;
        for ev in captured2 {
            st.apply_backend_event(ev);
        }
        assert!(
            st.updates.apply_busy.is_none(),
            "busy state must clear once Apply anyway succeeds"
        );
        assert_eq!(
            st.updates.polling_since,
            Some(25.0),
            "successful apply must start restart polling on frame clock"
        );

        server_task.abort();
    }

    #[test]
    fn b112c_x41_managed_server_update_args_use_the_given_spec() {
        let dir = std::path::Path::new("/tmp/pp-managed-test");
        let args = managed_server_update_args(dir, "pi-pocket@>=0.36.7 <0.38.0");
        let strings: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(strings.contains(&"install".to_string()));
        assert!(strings.contains(&"--global".to_string()));
        assert!(strings.contains(&"--prefix".to_string()));
        assert!(strings.contains(&dir.display().to_string()));
        assert!(
            strings.contains(&"pi-pocket@>=0.36.7 <0.38.0".to_string()),
            "must install the given spec, got: {strings:?}"
        );
        assert!(
            !strings.iter().any(|s| s.contains("@latest")),
            "must never install @latest: {strings:?}"
        );
    }

    /// SEC-FIX-1 (finding 2): the server update runs no npm install scripts, and npm never gets
    /// the owner token or the server URL from the app's environment.
    #[test]
    fn sec2_npm_update_has_no_scripts_and_no_token() {
        let args = managed_server_update_args(std::path::Path::new("/tmp/pp-managed-test"), "pi-pocket");
        assert!(args.iter().any(|a| a == "--ignore-scripts"), "{args:?}");
        let cmd = super::npm_command_for_node(std::path::Path::new("/nonexistent/node"));
        let removed: Vec<String> = cmd
            .as_std()
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for key in ["PI_POCKET_TOKEN", "PI_POCKET_URL"] {
            assert!(removed.iter().any(|k| k == key), "{key} removed: {removed:?}");
        }
    }

    #[tokio::test]
    async fn b112c_x41_update_managed_server_installs_and_emits_outcome() {
        let tmp = std::env::temp_dir().join(format!(
            "ppd-b112c-managed-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };

        let seen_args: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = seen_args.clone();
        let pkg_dir = tmp.join("lib").join("node_modules").join("pi-pocket");
        let pkg_dir_clone = pkg_dir.clone();

        update_managed_server_with(&tmp, &tmp.join("data"), &emit, &emit_srv, move |args| {
            *seen_clone.lock().unwrap() = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            async move {
                std::fs::create_dir_all(pkg_dir_clone.join("bin")).unwrap();
                std::fs::write(
                    pkg_dir_clone.join("package.json"),
                    r#"{"name":"pi-pocket","version":"0.36.2"}"#,
                )
                .unwrap();
                std::fs::write(pkg_dir_clone.join("bin").join("pi-pocket.js"), "// ok").unwrap();
                Ok(())
            }
        })
        .await;

        let passed = seen_args.lock().unwrap().clone();
        assert!(passed.contains(&compat::server_update_spec([]).unwrap()));

        let captured = events.lock().unwrap().clone();
        assert!(
            captured.iter().any(|ev| matches!(
                ev,
                BackendEvent::ManagedServerUpdated { version: Some(v), .. } if v == "0.36.2"
            )),
            "expected ManagedServerUpdated with 0.36.2, got: {captured:?}"
        );
        assert!(
            captured.iter().any(|ev| matches!(
                ev,
                BackendEvent::Server(ServerEvent::Notice(n))
                    if n.level == "info" && n.message.contains("0.36.2")
            )),
            "expected info notice naming installed version, got: {captured:?}"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn a_managed_update_never_goes_back() {
        let tmp = std::env::temp_dir().join(format!("ppd-no-downgrade-{}", std::process::id()));
        let (managed, data) = (tmp.join("server"), tmp.join("data"));
        let pkg = managed.join("lib").join("node_modules").join("pi-pocket");
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(pkg.join("bin").join("pi-pocket.js"), "").unwrap();

        let tested = pp_protocol::compat::TESTED_SERVER_VERSION;
        let tested = format!("pi-pocket@>={tested} <0.38.0");

        for (installed, config, expected) in [
            ("0.37.0-beta.99", "{}", Some(tested.as_str())),
            ("0.37.99", "{}", Some("pi-pocket@>=0.37.99 <0.38.0")),
            ("0.36.7", r#"{"cleanSlate":true}"#, Some(tested.as_str())),
            ("0.36.7", "{", Some(tested.as_str())),
            ("0.38.0", "{}", None),
        ] {
            let package = json!({ "name": "pi-pocket", "version": installed });
            std::fs::write(pkg.join("package.json"), package.to_string()).unwrap();
            std::fs::write(data.join("config.json"), config).unwrap();
            let seen = Arc::new(Mutex::new(None));
            let failed = Arc::new(Mutex::new(false));
            let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
                let failed = failed.clone();
                Arc::new(move |ev| {
                    *failed.lock().unwrap() |=
                        matches!(ev, BackendEvent::ManagedServerUpdateFailed { .. });
                })
            };
            let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(|_| {});
            let args_seen = seen.clone();
            update_managed_server_with(&managed, &data, &emit, &emit_srv, move |args| {
                *args_seen.lock().unwrap() =
                    args.last().map(|spec| spec.to_string_lossy().into_owned());
                async { Ok(()) }
            })
            .await;
            assert_eq!(seen.lock().unwrap().as_deref(), expected, "{installed} {config}");
            assert_eq!(*failed.lock().unwrap(), expected.is_none(), "{installed}");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn t58_x134_node_prepare_error_uses_user_facing_error() {
        let (reserved, unreachable) = crate::worker::tests::reserve_refused_loopback_url().await;

        let client = PocketClient::new(&unreachable, "tok").unwrap();
        let err = client
            .get_updates_status()
            .await
            .expect_err("closed port must fail");
        drop(reserved);
        let msg = super::node_prepare_error_message(&err);
        let lower = msg.to_ascii_lowercase();
        assert!(
            !lower.contains("http://")
                && !lower.contains("error sending request")
                && !lower.contains("for url"),
            "X-134: node prepare error leaked raw transport text: {msg:?}"
        );
        assert!(msg.contains("Cannot reach the server"), "{msg:?}");
    }

    // ── CONN-FIX-8 ───────────────────────────────────────────────────────────────────────────
    //
    // The managed npm install (a finding of CONN-FIX-7b) has a time limit, and npm with every
    // process under it stops when the limit ends or when the task of the update stops. The
    // stand-in npm is a shell script with a child, run through `sh` as `node npm-cli.js` runs.

    /// A stand-in npm in a temporary Node.js prefix: `bin/node` is `sh`, and
    /// `lib/node_modules/npm/bin/npm-cli.js` starts a child and waits. It writes its own pid
    /// and the pid of its child beside it.
    #[cfg(target_os = "linux")]
    const FAKE_NPM: &str = "echo $$ > \"$0.self\"\n\
         sleep 600 &\n\
         echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0.child\"\n\
         wait\n";

    #[cfg(target_os = "linux")]
    struct FakeNpm {
        prefix: std::path::PathBuf,
        cli: std::path::PathBuf,
    }

    #[cfg(target_os = "linux")]
    impl FakeNpm {
        fn new() -> Self {
            Self::with_script(FAKE_NPM)
        }

        fn with_script(script: &str) -> Self {
            let prefix =
                std::env::temp_dir().join(format!("ppd-connfix8-npm-{}", uuid::Uuid::new_v4()));
            let bin = prefix.join("bin");
            let cli_dir = prefix.join("lib/node_modules/npm/bin");
            std::fs::create_dir_all(&bin).expect("bin folder");
            std::fs::create_dir_all(&cli_dir).expect("npm folder");
            std::os::unix::fs::symlink("/bin/sh", bin.join("node")).expect("node stand-in");
            let cli = cli_dir.join("npm-cli.js");
            std::fs::write(&cli, script).expect("npm stand-in");
            Self { prefix, cli }
        }

        fn node(&self) -> std::path::PathBuf {
            self.prefix.join("bin").join("node")
        }

        /// The pids of the stand-in npm and its child, once both run.
        async fn tree(&self) -> [u32; 2] {
            let read = |ext: &str| {
                std::fs::read_to_string(self.cli.with_extension(format!("js.{ext}")))
                    .ok()
                    .and_then(|text| text.trim().parse::<u32>().ok())
            };
            for _ in 0..500 {
                if let (Some(npm), Some(child)) = (read("self"), read("child")) {
                    return [npm, child];
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            panic!("the stand-in npm did not start its child");
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for FakeNpm {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.prefix);
        }
    }

    /// `true` while `pid` runs; a zombie does not run.
    #[cfg(target_os = "linux")]
    fn runs(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
            stat.rsplit_once(')')
                .is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X']))
        })
    }

    /// Fails when a process of `pids` still runs after a bound for a loaded machine; a failed
    /// test kills them.
    #[cfg(target_os = "linux")]
    async fn assert_tree_gone<const N: usize>(pids: [u32; N], label: &str) {
        for _ in 0..300 {
            if !pids.iter().any(|&pid| runs(pid)) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let left: Vec<u32> = pids.into_iter().filter(|&pid| runs(pid)).collect();
        let _ = std::process::Command::new("kill")
            .arg("-KILL")
            .args(left.iter().map(u32::to_string))
            .status();
        panic!("{label}: processes of npm still run: {left:?}");
    }

    /// The app quits (or the update task stops) while npm installs: npm and its child stop.
    /// Before CONN-FIX-8 they ran on in the managed folder.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn connfix8_npm_install_stops_with_its_task() {
        let npm = FakeNpm::new();
        let node = npm.node();
        let task = tokio::spawn(async move {
            let args = vec![std::ffi::OsString::from("install")];
            super::run_npm_install(&node, &args).await
        });
        let tree = npm.tree().await;
        task.abort();
        let _ = task.await;
        assert_tree_gone(tree, "CONN-FIX-8: a stopped npm install").await;
    }

    /// An npm install that does not end stops at the limit, with every process under it, and
    /// the update fails with a readable reason.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn connfix8_npm_install_has_a_time_limit() {
        let npm = FakeNpm::new();
        let args = vec![std::ffi::OsString::from("install")];
        let node = npm.node();
        let run = super::run_npm_install_within(&node, &args, std::time::Duration::from_secs(2));
        let (result, tree) = tokio::join!(run, npm.tree());
        assert_eq!(
            result,
            Err("Could not update the managed server: npm did not finish in time.".to_string())
        );
        assert_tree_gone(tree, "CONN-FIX-8: an npm install past its limit").await;
        assert!(super::NPM_INSTALL_LIMIT >= std::time::Duration::from_secs(20 * 60));
    }

    // ── CONN-FIX-9 ───────────────────────────────────────────────────────────────────────────

    /// A stand-in npm with a child and a grandchild: a subshell that starts `sleep`. It writes
    /// the pid of the grandchild beside it too.
    #[cfg(target_os = "linux")]
    const FAKE_NPM_TREE: &str = "echo $$ > \"$0.self\"\n\
         ( sleep 600 & echo $! > \"$0.gtmp\" && mv \"$0.gtmp\" \"$0.grand\"; wait ) &\n\
         echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0.child\"\n\
         wait\n";

    /// X-257: the future of the install drops while npm runs (its task stops, also without an
    /// abort): npm, its child and its grandchild stop. npm is killed on its drop
    /// (`kill_on_drop`), and the tree kill runs first, so the walk still finds the grandchild.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn connfix9_x257_install_child_killed_on_drop() {
        let npm = FakeNpm::with_script(FAKE_NPM_TREE);
        let node = npm.node();
        let args = vec![std::ffi::OsString::from("install")];
        let mut run = Box::pin(super::run_npm_install(&node, &args));
        let [npm_pid, child] = tokio::select! {
            result = &mut run => panic!("the stand-in npm ended: {result:?}"),
            tree = npm.tree() => tree,
        };
        let grand_file = npm.cli.with_extension("js.grand");
        let mut grand = 0;
        for _ in 0..500 {
            if let Some(pid) = std::fs::read_to_string(&grand_file)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
            {
                grand = pid;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(grand != 0, "the stand-in npm starts its grandchild");
        assert!(runs(npm_pid) && runs(child) && runs(grand));

        drop(run);
        assert_tree_gone([npm_pid, child, grand], "X-257: a dropped npm install").await;
    }
}
