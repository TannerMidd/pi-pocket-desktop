//! Headless tests for remembering the connected server across restarts (`connection.json`).
//! All tests use temporary directories only and never touch the user's real config or data dirs.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use pp_protocol::ServerEvent;
use pp_state::{ActiveModal, LocalPrefs, SavedConnection, SavedConnectionLoad};
use rune::{App, AppSpec, Env, Runtime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc as tokio_mpsc;

use crate::app_state::DesktopState;
use crate::text_flow::check::assert_no_horizontal_overflow;
use crate::worker::saved::{
    SavedConnectionStore, SavedProbeError, StartupTarget, probe_saved_server,
    probe_saved_server_with_timeout, resolve_startup_with,
};
use crate::worker::{
    BackendCommand, BackendEvent, HiddenToken, LaunchConfig, spawn_backend_worker_with_store,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("ppd-remember-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn connection_path(&self) -> PathBuf {
        self.0.join("pi-pocket-rune").join("connection.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn base_cfg(data_dir: Option<PathBuf>, auto_spawn: bool) -> LaunchConfig {
    LaunchConfig {
        url: None,
        token: None,
        data_dir,
        repo_dir: None,
        auto_spawn,
        access_mode: None,
        demo_scene: None,
    }
}

fn dummy_ui_handle() -> rune::AppHandle<DesktopState> {
    let app = App::new(AppSpec::without_init(
        "Pi Pocket Test",
        (800.0, 600.0),
        crate::ui::render_root,
    ));
    app.handle()
}

/// Mock Pi Pocket server answering `/api/me`, `/api/events`, and `/api/logout`.
/// `sse_401`: if true, `/api/me` succeeds with `key` while `/api/events` replies HTTP 401.
async fn mock_pocket_server(
    key: &'static str,
    sse_401: bool,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_srv = seen.clone();
    let task = tokio::spawn(async move {
        let mut open_streams = Vec::new();
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 2048];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = sock.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&buf).to_string();
            let line = head.lines().next().unwrap_or("").to_string();
            let auth = head.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("authorization")
                    .then(|| v.trim().to_string())
            });
            seen_srv.lock().unwrap().push(line.clone());
            let authorized = auth.as_deref() == Some(format!("Bearer {key}").as_str());

            if line.starts_with("GET /api/me") {
                let (status, json) = if authorized {
                    (
                        "200 OK",
                        r#"{"connection":"","user":{"id":"owner-1","name":"Owner","role":"owner"}}"#,
                    )
                } else {
                    ("401 Unauthorized", r#"{"error":"Unauthorized"}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            } else if line.starts_with("GET /api/events") {
                if !authorized || sse_401 {
                    let body = r#"{"error":"Unauthorized"}"#;
                    let resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                } else {
                    let body = "event: hello\ndata: {\"connection\":\"c-1\",\"user\":{\"id\":\"owner-1\",\"name\":\"Owner\",\"role\":\"owner\"},\"server\":{}}\n\n";
                    let resp =
                        format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{body}");
                    let _ = sock.write_all(resp.as_bytes()).await;
                    open_streams.push(sock);
                }
            } else if line.starts_with("POST /api/logout") {
                let body = r#"{"ok":true}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            } else {
                let body = r#"{}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        }
    });
    (format!("http://{addr}"), seen, task)
}

/// Mock server that always returns `status` on any request.
async fn status_server(status: &'static str) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"error":"denied"}"#;
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}"), task)
}

/// Mock server that accepts TCP connections and holds them open without answering (triggers timeout).
async fn stall_server() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            held.push(sock);
        }
    });
    (format!("http://{addr}"), task)
}

async fn recv_event_matching<F>(
    ev_rx: &mpsc::Receiver<BackendEvent>,
    timeout: Duration,
    mut predicate: F,
) -> Option<BackendEvent>
where
    F: FnMut(&BackendEvent) -> bool,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        while let Ok(ev) = ev_rx.try_recv() {
            if predicate(&ev) {
                return Some(ev);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

#[test]
fn remember_save_load_roundtrip_0600_and_token_absent_from_prefs_json() {
    let dir = TempDir::new("roundtrip-prefs");
    let conn_path = dir.connection_path();
    let prefs_path = dir.0.join("pi-pocket-rune").join("prefs.json");
    let secret = "tk-6";

    let saved = SavedConnection::new("HTTPS://Pocket-Box.Tail1234.ts.net:443/", secret).unwrap();
    saved.save_to(&conn_path).expect("save connection.json");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = fs::metadata(&conn_path).unwrap().permissions().mode() & 0o777;
        let dir_mode = fs::metadata(conn_path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600, "connection.json must have 0600 mode");
        assert_eq!(dir_mode, 0o700, "config dir must have 0700 mode");
    }

    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Loaded(SavedConnection {
            url: "https://pocket-box.tail1234.ts.net".into(),
            token: secret.into(),
        })
    );

    // Connect DesktopState with the same server + token and persist prefs.json beside it.
    let mut st = DesktopState::new_with_demo(None, None, false);
    st.take_backend_event(BackendEvent::ConnectionStarted {
        url: "https://pocket-box.tail1234.ts.net".into(),
        token: HiddenToken(secret.into()),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "https://pocket-box.tail1234.ts.net".into(),
    }));
    st.take_backend_event(BackendEvent::SavedServerChanged {
        url: Some("https://pocket-box.tail1234.ts.net".into()),
    });

    let prefs = st.to_local_prefs();
    prefs.save_to(&prefs_path).expect("save prefs.json");
    let prefs_text = fs::read_to_string(&prefs_path).unwrap();
    assert!(
        !prefs_text.contains(secret),
        "prefs.json must NEVER contain the access key: {prefs_text}"
    );
    // Round-trip prefs back to verify valid prefs file alongside connection.json.
    let loaded_prefs = LocalPrefs::load_from(&prefs_path);
    assert_eq!(loaded_prefs.theme_id, prefs.theme_id);
}

#[tokio::test]
async fn remember_restart_with_saved_connection_uses_it_and_skips_local_discovery() {
    let dir = TempDir::new("restart-saved");
    let conn_path = dir.connection_path();
    let (remote_url, remote_seen, remote_task) = mock_pocket_server("tk-7", false).await;

    SavedConnection::new(&remote_url, "tk-7")
        .unwrap()
        .save_to(&conn_path)
        .unwrap();

    // 1. Direct startup resolution skips local probe completely.
    let store = SavedConnectionStore::at_path(conn_path.clone());
    let local_probed = Arc::new(AtomicBool::new(false));
    let local_flag = local_probed.clone();
    let res = resolve_startup_with(
        &base_cfg(Some(dir.0.clone()), true),
        &store,
        |url, token| async move { probe_saved_server(&url, &token).await },
        move || async move {
            local_flag.store(true, Ordering::SeqCst);
            Some(("http://127.0.0.1:8787".into(), "local-tok".into(), None))
        },
    )
    .await;

    assert!(
        !local_probed.load(Ordering::SeqCst),
        "local discovery must be skipped when saved server answers"
    );
    assert_eq!(
        res.target,
        StartupTarget::Saved(SavedConnection::new(&remote_url, "tk-7").unwrap())
    );
    assert!(res.fallback.is_none());

    // 2. End-to-end worker startup connects to the saved server and ignores a running local server.
    let (local_url, local_seen, local_task) = mock_pocket_server("tk-19", false).await;
    let fake_data_dir = dir.0.join("local-data");
    fs::create_dir_all(&fake_data_dir).unwrap();
    fs::write(
        fake_data_dir.join("config.json"),
        r#"{"ownerToken":"tk-19"}"#,
    )
    .unwrap();
    fs::write(
        fake_data_dir.join("launcher-running.json"),
        format!(
            r#"{{"pid":{},"url":"{local_url}","desktop":false}}"#,
            std::process::id()
        ),
    )
    .unwrap();

    let (ev_tx, ev_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
    spawn_backend_worker_with_store(
        base_cfg(Some(fake_data_dir), false),
        SavedConnectionStore::at_path(conn_path),
        "tab-restart".into(),
        dummy_ui_handle(),
        ev_tx,
        cmd_rx,
    );

    let connected = recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::Server(ServerEvent::Connected { .. }))
    })
    .await
    .expect("worker connects to saved remote server");
    match connected {
        BackendEvent::Server(ServerEvent::Connected { url }) => {
            assert_eq!(url, remote_url);
        }
        other => panic!("unexpected event: {other:?}"),
    }

    drop(cmd_tx);
    remote_task.abort();
    local_task.abort();

    assert!(
        !remote_seen.lock().unwrap().is_empty(),
        "saved remote server must have been contacted"
    );
    assert!(
        local_seen.lock().unwrap().is_empty(),
        "local server must NOT be probed or contacted when saved server succeeds"
    );
}

#[tokio::test]
async fn remember_explicit_url_overrides_saved_without_overwriting_file() {
    let dir = TempDir::new("explicit-override");
    let conn_path = dir.connection_path();
    let original = SavedConnection::new("https://saved.tail1234.ts.net", "tk-8").unwrap();
    original.save_to(&conn_path).unwrap();

    let store = SavedConnectionStore::at_path(conn_path.clone());
    let mut cfg = base_cfg(None, true);
    cfg.url = Some("https://cli-override.example".into());
    cfg.token = Some("tk-9".into());

    let saved_probed = Arc::new(AtomicBool::new(false));
    let local_probed = Arc::new(AtomicBool::new(false));
    let sp = saved_probed.clone();
    let lp = local_probed.clone();

    let res = resolve_startup_with(
        &cfg,
        &store,
        move |_, _| async move {
            sp.store(true, Ordering::SeqCst);
            Ok(())
        },
        move || async move {
            lp.store(true, Ordering::SeqCst);
            None
        },
    )
    .await;

    assert_eq!(
        res.target,
        StartupTarget::Explicit {
            url: "https://cli-override.example".into(),
            token: "tk-9".into(),
        }
    );
    assert!(
        !saved_probed.load(Ordering::SeqCst),
        "explicit URL must not probe saved server"
    );
    assert!(
        !local_probed.load(Ordering::SeqCst),
        "explicit URL must not probe local server"
    );
    assert!(res.fallback.is_none());
    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Loaded(original),
        "explicit --url / PI_POCKET_URL must not overwrite or remove connection.json"
    );
}

#[tokio::test]
async fn remember_unreachable_and_timeout_fall_back_local_with_notice_and_keep_file() {
    // 1. Unreachable saved server -> fallback local, notice names saved URL, file kept.
    let dir = TempDir::new("unreachable");
    let conn_path = dir.connection_path();
    let (reserved, dead_url) = crate::worker::reserve_refused_loopback_url().await;
    let secret = "tk-10";
    let saved = SavedConnection::new(&dead_url, secret).unwrap();
    saved.save_to(&conn_path).unwrap();

    let store = SavedConnectionStore::at_path(conn_path.clone());
    let res = resolve_startup_with(
        &base_cfg(None, true),
        &store,
        |url, token| async move {
            probe_saved_server_with_timeout(&url, &token, Duration::from_secs(2)).await
        },
        || async {
            Some((
                "http://127.0.0.1:8787".into(),
                "local-tok".into(),
                Some("local".into()),
            ))
        },
    )
    .await;
    drop(reserved);

    assert_eq!(
        res.target,
        StartupTarget::LocalRunning {
            url: "http://127.0.0.1:8787".into(),
            token: "local-tok".into(),
            access_mode: Some("local".into()),
        }
    );
    let fb = res.fallback.expect("fallback notice must be surfaced");
    assert!(
        fb.kept,
        "unreachable saved server must keep connection.json"
    );
    assert_eq!(fb.url, saved.url);
    assert!(
        fb.message.contains(&saved.url),
        "notice must name saved URL: {}",
        fb.message
    );
    assert!(
        fb.message.contains("did not answer")
            && fb.message.contains("using this computer's server"),
        "notice must explain fallback: {}",
        fb.message
    );
    assert!(
        !fb.message.contains(secret),
        "notice must never contain token: {}",
        fb.message
    );
    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Loaded(saved.clone()),
        "connection.json must still be kept on disk when server is unreachable"
    );

    // 2. Timeout saved server -> fallback to auto-spawn, notice names saved URL, file kept.
    let (stall_url, stall_task) = stall_server().await;
    let saved_stall = SavedConnection::new(&stall_url, secret).unwrap();
    saved_stall.save_to(&conn_path).unwrap();

    let res_timeout = resolve_startup_with(
        &base_cfg(None, true),
        &store,
        |url, token| async move {
            probe_saved_server_with_timeout(&url, &token, Duration::from_millis(120)).await
        },
        || async { None },
    )
    .await;
    stall_task.abort();

    assert_eq!(res_timeout.target, StartupTarget::AutoSpawn);
    let fb_t = res_timeout.fallback.expect("timeout fallback notice");
    assert!(fb_t.kept, "timeout must keep connection.json");
    assert!(
        fb_t.message.contains(&saved_stall.url)
            && fb_t.message.contains("did not answer in time")
            && fb_t.message.contains("using this computer's server"),
        "unexpected timeout notice: {}",
        fb_t.message
    );
    assert!(!fb_t.message.contains(secret));
    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Loaded(saved_stall)
    );

    // 3. UI receives SavedServerFallback (kept=true) then local Connected:
    //    notice survives, Connect dialog prefills saved address without revealing token.
    let mut st = DesktopState::new_with_demo(None, None, false);
    st.take_backend_event(BackendEvent::SavedServerFallback {
        url: fb.url.clone(),
        message: fb.message.clone(),
        kept: true,
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:8787".into(),
    }));
    assert!(
        st.app
            .notices
            .iter()
            .any(|n| n.level == "warning" && n.message == fb.message),
        "fallback warning notice must remain visible after local server connects"
    );
    st.run_named_action("connect");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Connect));
    assert_eq!(
        st.connect_url_edit.text, fb.url,
        "Connect dialog must prefill the saved remote address, not the local fallback"
    );
    assert!(
        st.connect_token_edit.text.is_empty(),
        "saved token must never be shown in the Connect dialog input"
    );
    assert!(
        !st.connect_token_hint,
        "when saved file is kept, Connect dialog should not demand re-entering the key"
    );
}

#[tokio::test]
async fn remember_401_and_403_clear_saved_file_and_prefill_address_with_key_hint() {
    for status in ["401 Unauthorized", "403 Forbidden"] {
        let dir = TempDir::new("auth-refused");
        let conn_path = dir.connection_path();
        let (srv_url, srv_task) = status_server(status).await;
        let secret = "tk-11";
        let saved = SavedConnection::new(&srv_url, secret).unwrap();
        saved.save_to(&conn_path).unwrap();

        let store = SavedConnectionStore::at_path(conn_path.clone());
        let res = resolve_startup_with(
            &base_cfg(None, true),
            &store,
            |url, token| async move { probe_saved_server(&url, &token).await },
            || async { Some(("http://127.0.0.1:8787".into(), "local-tok".into(), None)) },
        )
        .await;
        srv_task.abort();

        assert_eq!(
            res.target,
            StartupTarget::LocalRunning {
                url: "http://127.0.0.1:8787".into(),
                token: "local-tok".into(),
                access_mode: None,
            }
        );
        assert!(res.saved_connection.is_none());
        let fb = res.fallback.expect("401/403 fallback notice");
        assert!(!fb.kept, "{status} must clear connection.json");
        assert!(
            fb.message.contains(&saved.url)
                && fb.message.contains("refused the saved access key")
                && fb.message.contains("using this computer's server"),
            "unexpected {status} notice: {}",
            fb.message
        );
        assert!(!fb.message.contains(secret));
        assert_eq!(
            SavedConnection::load_from(&conn_path),
            SavedConnectionLoad::Missing,
            "{status} must remove connection.json from disk"
        );

        // UI prefills the address so the user only pastes the new key.
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.take_backend_event(BackendEvent::SavedServerFallback {
            url: fb.url.clone(),
            message: fb.message.clone(),
            kept: false,
        });
        st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
            url: "http://127.0.0.1:8787".into(),
        }));
        st.run_named_action("connect");
        assert_eq!(st.connect_url_edit.text, saved.url);
        assert!(st.connect_token_edit.text.is_empty());
        assert!(
            st.connect_token_hint,
            "after 401/403 cleared the key, Connect dialog must prompt for a new key"
        );
        assert!(st.saved_server_url.is_none());
    }
}

#[tokio::test]
async fn remember_corrupt_file_is_ignored_and_removed_without_crash() {
    let dir = TempDir::new("corrupt-startup");
    let conn_path = dir.connection_path();
    fs::create_dir_all(conn_path.parent().unwrap()).unwrap();
    fs::write(&conn_path, b"{{{corrupt-not-json").unwrap();

    let store = SavedConnectionStore::at_path(conn_path.clone());
    let res = resolve_startup_with(
        &base_cfg(None, true),
        &store,
        |_, _| async { panic!("corrupt file must not trigger saved probe") },
        || async { Some(("http://127.0.0.1:8787".into(), "local-tok".into(), None)) },
    )
    .await;

    assert!(matches!(res.target, StartupTarget::LocalRunning { .. }));
    assert!(res.fallback.is_none());
    assert!(res.saved_connection.is_none());
    assert!(
        !conn_path.exists(),
        "corrupt connection.json must be removed"
    );
}

#[tokio::test]
async fn remember_worker_try_connect_saves_on_success_updates_and_sign_out_clears() {
    let dir = TempDir::new("worker-lifecycle");
    let conn_path = dir.connection_path();
    let (url_a, _seen_a, task_a) = mock_pocket_server("tk-12", false).await;
    let (url_b, _seen_b, task_b) = mock_pocket_server("tk-13", false).await;
    let (reserved, dead_url) = crate::worker::reserve_refused_loopback_url().await;

    let (ev_tx, ev_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
    spawn_backend_worker_with_store(
        base_cfg(Some(dir.0.join("empty-data")), false),
        SavedConnectionStore::at_path(conn_path.clone()),
        "tab-lifecycle".into(),
        dummy_ui_handle(),
        ev_tx,
        cmd_rx,
    );

    // Wait for initial Disconnected (no saved server, no local server, auto_spawn=false).
    recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::Server(ServerEvent::Disconnected { .. }))
    })
    .await
    .expect("initial Disconnected");
    assert!(!conn_path.exists());

    // 1. Failed TryConnect (wrong key -> 401): must NOT save!
    cmd_tx
        .send(BackendCommand::TryConnect {
            url: url_a.clone(),
            token: HiddenToken("wrong-key".into()),
        })
        .unwrap();
    recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::ConnectProbeFailed { .. })
    })
    .await
    .expect("401 ConnectProbeFailed");
    assert!(
        !conn_path.exists(),
        "failed TryConnect (401) must not write connection.json"
    );

    // 2. Failed TryConnect (unreachable): must NOT save!
    cmd_tx
        .send(BackendCommand::TryConnect {
            url: dead_url,
            token: HiddenToken("any-key".into()),
        })
        .unwrap();
    recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::ConnectProbeFailed { .. })
    })
    .await
    .expect("unreachable ConnectProbeFailed");
    drop(reserved);
    assert!(
        !conn_path.exists(),
        "failed TryConnect (unreachable) must not write connection.json"
    );

    // 3. Successful TryConnect to server A -> saves connection.json with mode 0600!
    cmd_tx
        .send(BackendCommand::TryConnect {
            url: format!("{url_a}/"),
            token: HiddenToken("tk-12".into()),
        })
        .unwrap();
    recv_event_matching(
        &ev_rx,
        Duration::from_secs(5),
        |ev| matches!(ev, BackendEvent::SavedServerChanged { url: Some(u) } if u == &url_a),
    )
    .await
    .expect("SavedServerChanged for A");
    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Loaded(SavedConnection::new(&url_a, "tk-12").unwrap())
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&conn_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // 4. Successful TryConnect to server B -> replaces connection.json with server B!
    cmd_tx
        .send(BackendCommand::TryConnect {
            url: url_b.clone(),
            token: HiddenToken("tk-13".into()),
        })
        .unwrap();
    recv_event_matching(
        &ev_rx,
        Duration::from_secs(5),
        |ev| matches!(ev, BackendEvent::SavedServerChanged { url: Some(u) } if u == &url_b),
    )
    .await
    .expect("SavedServerChanged for B");
    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Loaded(SavedConnection::new(&url_b, "tk-13").unwrap())
    );

    // 5. SignOut clears connection.json!
    cmd_tx.send(BackendCommand::SignOut).unwrap();
    recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::SignedOut)
    })
    .await
    .expect("SignedOut");
    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Missing,
        "SignOut must clear connection.json"
    );

    drop(cmd_tx);
    task_a.abort();
    task_b.abort();
}

#[tokio::test]
async fn remember_active_sse_401_clears_saved_connection_on_disk() {
    let dir = TempDir::new("sse-401");
    let conn_path = dir.connection_path();
    // `/api/me` accepts the key at startup, then `/api/events` refuses it with 401.
    let (srv_url, _seen, srv_task) = mock_pocket_server("tk-14", true).await;
    SavedConnection::new(&srv_url, "tk-14")
        .unwrap()
        .save_to(&conn_path)
        .unwrap();

    let (ev_tx, ev_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
    spawn_backend_worker_with_store(
        base_cfg(Some(dir.0.join("empty-data")), false),
        SavedConnectionStore::at_path(conn_path.clone()),
        "tab-sse-401".into(),
        dummy_ui_handle(),
        ev_tx,
        cmd_rx,
    );

    recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::SavedServerChanged { url: None })
    })
    .await
    .expect("SSE 401 must emit SavedServerChanged(None)");

    assert_eq!(
        SavedConnection::load_from(&conn_path),
        SavedConnectionLoad::Missing,
        "SSE 401 must clear connection.json"
    );

    drop(cmd_tx);
    srv_task.abort();
}

#[tokio::test]
async fn remember_forget_saved_server_command_and_connect_dialog_ui() {
    // 1. Worker ForgetSavedServer clears file on disk.
    let dir = TempDir::new("forget-cmd");
    let conn_path = dir.connection_path();
    let (srv_url, _seen, srv_task) = mock_pocket_server("tk-15", false).await;
    SavedConnection::new(&srv_url, "tk-15")
        .unwrap()
        .save_to(&conn_path)
        .unwrap();

    let (ev_tx, ev_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
    spawn_backend_worker_with_store(
        base_cfg(Some(dir.0.join("empty-data")), false),
        SavedConnectionStore::at_path(conn_path.clone()),
        "tab-forget".into(),
        dummy_ui_handle(),
        ev_tx,
        cmd_rx,
    );

    recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::Server(ServerEvent::Connected { .. }))
    })
    .await
    .expect("connected to saved server");
    assert!(conn_path.exists());

    cmd_tx.send(BackendCommand::ForgetSavedServer).unwrap();
    recv_event_matching(&ev_rx, Duration::from_secs(5), |ev| {
        matches!(ev, BackendEvent::SavedServerChanged { url: None })
    })
    .await
    .expect("SavedServerChanged(None)");
    assert!(
        !conn_path.exists(),
        "ForgetSavedServer must remove connection.json"
    );

    drop(cmd_tx);
    srv_task.abort();

    // 2. Connect dialog UI shows Remembered server card + Forget server button, passes a11y and
    //    layout checks at wide and narrow viewports, and dispatches ForgetSavedServer on click.
    for viewport in [(1280.0, 800.0), (390.0, 844.0)] {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.take_backend_event(BackendEvent::SavedServerChanged {
            url: Some("https://my-mac.tail12345.ts.net".into()),
        });
        st.run_named_action("connect");

        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for _ in 0..4 {
            rt.frame(0.1);
        }
        assert!(
            rt.duplicate_keys().is_empty(),
            "Connect dialog with remembered server must have no duplicate keys at {viewport:?}"
        );
        assert_no_horizontal_overflow(
            &rt,
            "connect",
            &format!("Connect dialog with remembered server at {viewport:?}"),
        );
        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref().is_some_and(|k| {
                    k.starts_with("connect-forget") || k.starts_with("connect-saved")
                })
            })
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "Remembered server card must have no a11y issues at {viewport:?}: {a11y_issues:?}"
        );
        let btn = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("connect-forget-saved"))
            .expect("connect-forget-saved button must be rendered");
        assert_eq!(btn.role, "button");
        assert!(btn.focusable);
        assert_eq!(btn.accessible_name.as_deref(), Some("Forget server"));
        assert!(
            btn.target[2] >= 24.0 && btn.target[3] >= 24.0,
            "Forget button target too small: {:?}",
            btn.target
        );

        rt.update(|_, tx| tx.scroll_center_in_instant("connect-scroll", "connect-forget-saved"));
        rt.frame(0.5);
        rt.click("connect-forget-saved");
        for _ in 0..3 {
            rt.frame(0.1);
        }
        assert!(
            rt.state.saved_server_url.is_none(),
            "clicking Forget server must clear saved_server_url"
        );
        let mut sent_forget = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::ForgetSavedServer) {
                sent_forget = true;
            }
        }
        assert!(
            sent_forget,
            "clicking Forget server must send BackendCommand::ForgetSavedServer"
        );
    }
}

#[tokio::test]
async fn remember_token_absent_from_tracing_logs_and_debug_output() {
    use tracing_subscriber::layer::SubscriberExt;

    struct CaptureLayer(Arc<Mutex<Vec<String>>>);

    struct StringVisitor(String);

    impl tracing::field::Visit for StringVisitor {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push_str(&format!(" {}={value:?}", field.name()));
        }

        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            self.0.push_str(&format!(" {}={value}", field.name()));
        }
    }

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CaptureLayer {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut visitor = StringVisitor(String::new());
            event.record(&mut visitor);
            self.0.lock().unwrap().push(visitor.0);
        }
    }

    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let subscriber = tracing_subscriber::registry().with(CaptureLayer(logs.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);

    let secret_ok = "tk-16";
    let secret_401 = "tk-17";
    let secret_corrupt = "tk-18";

    let dir = TempDir::new("log-check");
    let conn_path = dir.connection_path();
    let store = SavedConnectionStore::at_path(conn_path.clone());

    // 1. Saved server success + Debug formatting.
    let saved_ok = store.save("https://ok.ts.net", secret_ok).unwrap();
    let res_ok = resolve_startup_with(
        &base_cfg(None, false),
        &store,
        |_, _| async { Ok(()) },
        || async { None },
    )
    .await;
    let dbg_ok = format!("{saved_ok:?} {res_ok:?}");

    // 2. Saved server unreachable fallback.
    let res_unreach = resolve_startup_with(
        &base_cfg(None, true),
        &store,
        |_, _| async { Err(SavedProbeError::Unreachable) },
        || async { None },
    )
    .await;
    let dbg_unreach = format!("{res_unreach:?}");

    // 3. Saved server 401 clear.
    let _ = store.save("https://denied.ts.net", secret_401).unwrap();
    let res_401 = resolve_startup_with(
        &base_cfg(None, true),
        &store,
        |_, _| async { Err(SavedProbeError::AuthRefused) },
        || async { None },
    )
    .await;
    let dbg_401 = format!("{res_401:?}");

    // 4. Corrupt file containing a secret token.
    fs::create_dir_all(conn_path.parent().unwrap()).unwrap();
    fs::write(
        &conn_path,
        format!("{{\"url\": 999, \"token\": \"{secret_corrupt}\"}}"),
    )
    .unwrap();
    let _res_corrupt = resolve_startup_with(
        &base_cfg(None, false),
        &store,
        |_, _| async { Ok(()) },
        || async { None },
    )
    .await;

    let captured = logs.lock().unwrap().join("\n");
    let all_text = format!("{captured}\n{dbg_ok}\n{dbg_unreach}\n{dbg_401}");
    for secret in [secret_ok, secret_401, secret_corrupt] {
        assert!(
            !all_text.contains(secret),
            "secret token {secret:?} leaked into logs or Debug output:\n{all_text}"
        );
    }
}
