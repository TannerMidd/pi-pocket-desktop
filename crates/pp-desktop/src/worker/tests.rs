use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use pp_protocol::{PocketClient, ServerEvent};
use pp_state::AppAction;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::dispatch::execute_command;
use super::{BackendCommand, BackendEvent};

async fn spawn_mock_404_server() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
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
                let body = if first_line.contains("/ask-someone/") {
                    r#"{"error":"No such source conversation."}"#
                } else if first_line.contains("/antigravity/") {
                    r#"{"error":"Session not found."}"#
                } else if first_line.contains("/browser") {
                    r#"{"error":"The browser is off."}"#
                } else if first_line.contains("/image/") {
                    r#"{"error":"No such image"}"#
                } else {
                    r#"{"error":"Not found"}"#
                };
                let resp = format!(
                    "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn passive_commands_never_emit_action_error_while_user_actions_do() {
    let (base_url, server_task) = spawn_mock_404_server().await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");

    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| {
            events.lock().unwrap().push(ev);
        })
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };

    let bg_map = Arc::new(Mutex::new(HashMap::new()));

    let passive_cmds = vec![
        BackendCommand::LoadAskSomeone { conv_id: 77 },
        BackendCommand::LoadAgyRuns { conv_id: 77 },
        BackendCommand::LoadAgySteps {
            conv_id: 77,
            run_id: "0001".into(),
            since: 0,
            r#gen: String::new(),
            tail: 50,
        },
        BackendCommand::LoadUpdatesStatus,
        BackendCommand::LoadDesignDetail {
            conv_id: 77,
            artifact_id: "hero".into(),
        },
        BackendCommand::FetchEntryImage {
            conv_id: 77,
            entry_id: 1,
            index: 0,
        },
        BackendCommand::FetchFileImage {
            conv_id: 77,
            path: "screen.png".into(),
        },
        BackendCommand::LoadEarlierContext {
            id: 77,
            before: 5,
            rows: Some(20),
        },
        BackendCommand::LoadArtifactContent {
            conv_id: 77,
            artifact_id: "a1".into(),
            version: "1".into(),
        },
        BackendCommand::MarkSeen {
            items: vec![(77, 1000)],
        },
        BackendCommand::LoadDesktopTheme,
        BackendCommand::App(AppAction::LoadBrowser(77)),
        BackendCommand::App(AppAction::LoadFiles(77)),
        BackendCommand::App(AppAction::LoadChanges(77)),
        BackendCommand::App(AppAction::LoadPrompts(77)),
    ];

    for cmd in passive_cmds {
        assert!(cmd.is_passive(), "expected passive: {cmd:?}");
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            bg_map.clone(),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
    }

    let captured = events.lock().unwrap().clone();
    assert!(
        !captured
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "passive commands must never emit ActionError, got: {captured:?}"
    );
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::AskSomeoneFailed { conv_id: 77, error }
            if error == "No such source conversation."
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::AgyRunsStatus {
            conv_id: 77,
            eligible: false,
            runs,
            error: None,
        } if runs.is_empty()
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::ChangesLoadFailed { conv_id: 77, error } if error == "Not found"
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::BrowserLoadFailed { conv_id: 77, error }
            if error == "The browser is off."
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::ImageFetchFailed { key } if key == "entry:77:1:0"
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::ImageFetchFailed { key } if key == "file:77:screen.png"
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::DesignDetailFailed { conv_id: 77, artifact_id, .. }
            if artifact_id == "hero"
    )));
    assert!(
        captured
            .iter()
            .any(|e| matches!(e, BackendEvent::ContextPageFailed { conv_id: 77 }))
    );
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::ArtifactContentFailed { key } if key == "77:a1:1"
    )));

    // Contrast: a user-initiated command failing with 404 MUST emit ActionError.
    events.lock().unwrap().clear();
    let user_cmd = BackendCommand::App(AppAction::Abort(77));
    assert!(!user_cmd.is_passive());
    execute_command(
        client,
        Some("conn-1".into()),
        1,
        bg_map,
        user_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    let user_events = events.lock().unwrap().clone();
    assert!(
        user_events
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "user-initiated command failure must emit ActionError, got: {user_events:?}"
    );

    server_task.abort();
}

// ── T-01: one switch owner (TR-01, TR-09, TR-13) ─────────────────────────────

/// What the mock server saw on `POST /api/switch`: every `(seq, c)` posted, and the ones it
/// accepted. It drops `seq <= last` and still answers 200, as `src/server/app.ts` `switchTo`.
#[derive(Default)]
struct SwitchLog {
    posted: Vec<(u64, Option<u64>)>,
    accepted: Vec<(u64, Option<u64>)>,
}

/// Reads one HTTP/1.1 request (head and `Content-Length` body) from `sock`.
async fn read_request(sock: &mut tokio::net::TcpStream) -> (String, String) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_string();
            let len = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            while buf.len() < end + 4 + len {
                let n = sock.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let body_end = (end + 4 + len).min(buf.len());
            let body = String::from_utf8_lossy(&buf[end + 4..body_end]).to_string();
            return (head, body);
        }
        let n = sock.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            return (String::from_utf8_lossy(&buf).to_string(), String::new());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// A mock server that makes session `new_id` for every create, fork, resend, or continue, and
/// keeps a [`SwitchLog`]. Other routes answer 404.
async fn spawn_mock_switch_server(
    new_id: u64,
) -> (String, Arc<Mutex<SwitchLog>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(SwitchLog::default()));
    let log_srv = log.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let log = log_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("").to_string();
                // Routes are matched without the `/api` part: the contract route scanner
                // (`pp-protocol/tests/contract.rs`) reads every `/api/…` literal as a call.
                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                let route = path.strip_prefix("/api").unwrap_or(path);
                let (status, json) = if route == "/switch" {
                    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let seq = v
                        .get("seq")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0);
                    let c = v.get("c").and_then(serde_json::Value::as_u64);
                    let mut log = log.lock().unwrap();
                    log.posted.push((seq, c));
                    let last = log.accepted.last().map(|(s, _)| *s);
                    if last.is_none_or(|l| seq > l) {
                        log.accepted.push((seq, c));
                    }
                    ("200 OK", r#"{"ok":true}"#.to_string())
                } else if route == "/sessions"
                    || route.ends_with("/continue")
                    || route.ends_with("/fork")
                    || route.ends_with("/resend")
                {
                    ("200 OK", format!(r#"{{"id":{new_id}}}"#))
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#.to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), log, handle)
}

/// Runs the commands that the UI queued as the worker loop does, and feeds the results back
/// into the UI state: the events of each command, then the server's `switched` answer for
/// each switch that it accepted. Only the commands that make or switch sessions go to the
/// server; the other commands (panel loads, marks) are kept in `others`.
struct SwitchRig {
    client: PocketClient,
    /// The worker loop counter: `spawn.rs` grows it for these three commands only.
    switch_seq: u64,
    log: Arc<Mutex<SwitchLog>>,
    echoed: usize,
    others: Vec<BackendCommand>,
}

impl SwitchRig {
    fn grows_switch_seq(cmd: &BackendCommand) -> bool {
        matches!(
            cmd,
            BackendCommand::App(AppAction::SwitchSession(_))
                | BackendCommand::ForkSession { .. }
                | BackendCommand::ResendEntry { .. }
        )
    }

    fn goes_to_server(cmd: &BackendCommand) -> bool {
        matches!(
            cmd,
            BackendCommand::App(
                AppAction::SwitchSession(_)
                    | AppAction::CreateSession { .. }
                    | AppAction::Fork { .. }
                    | AppAction::ContinuePiSession(_)
            ) | BackendCommand::ForkSession { .. }
                | BackendCommand::ResendEntry { .. }
        )
    }

    async fn pump(
        &mut self,
        st: &mut crate::app_state::DesktopState,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        while let Ok(cmd) = rx.try_recv() {
            if !Self::goes_to_server(&cmd) {
                self.others.push(cmd);
                continue;
            }
            if Self::grows_switch_seq(&cmd) {
                self.switch_seq += 1;
            }
            let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
            let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
                let events = events.clone();
                Arc::new(move |ev| events.lock().unwrap().push(ev))
            };
            let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
                let emit = emit.clone();
                Arc::new(move |sev| emit(BackendEvent::Server(sev)))
            };
            execute_command(
                self.client.clone(),
                st.app.connection_id.clone(),
                self.switch_seq,
                Arc::new(Mutex::new(HashMap::new())),
                cmd,
                &emit,
                &emit_srv,
            )
            .await;
            let echoes: Vec<(u64, Option<u64>)> = {
                let log = self.log.lock().unwrap();
                let new = log.accepted[self.echoed..].to_vec();
                self.echoed = log.accepted.len();
                new
            };
            for (seq, conversation_id) in echoes {
                st.apply_backend_event(BackendEvent::Server(ServerEvent::Switched(
                    pp_protocol::types::SwitchedEvent {
                        seq,
                        conversation_id,
                    },
                )));
            }
            let evs = std::mem::take(&mut *events.lock().unwrap());
            for ev in evs {
                assert!(
                    !matches!(ev, BackendEvent::Server(ServerEvent::ActionError(_))),
                    "unexpected error: {ev:?}"
                );
                st.apply_backend_event(ev);
            }
        }
    }
}

async fn switch_rig(
    new_id: u64,
) -> (
    crate::app_state::DesktopState,
    tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    SwitchRig,
    tokio::task::JoinHandle<()>,
) {
    let (base_url, log, server) = spawn_mock_switch_server(new_id).await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = crate::app_state::DesktopState::new_with_demo(Some(tx), None, false);
    st.app.server_url = base_url;
    st.app.connection_id = Some("conn-1".into());
    let rig = SwitchRig {
        client,
        switch_seq: 0,
        log,
        echoed: 0,
        others: Vec::new(),
    };
    (st, rx, rig, server)
}

/// TR-01 (+ST-03): after New session, the next click on a session must reach the server.
#[tokio::test]
async fn t01_tr01_switch_after_create_session_is_not_dropped() {
    const A: u64 = 10;
    const B: u64 = 20;
    const NEW: u64 = 30;
    let (mut st, mut rx, mut rig, server) = switch_rig(NEW).await;

    st.select_session(A);
    rig.pump(&mut st, &mut rx).await;
    st.dispatch(AppAction::CreateSession {
        cwd: "/tmp".into(),
        title: None,
        worktree: false,
    });
    rig.pump(&mut st, &mut rx).await;
    st.select_session(B);
    rig.pump(&mut st, &mut rx).await;

    let log = rig.log.lock().unwrap();
    let seqs: Vec<u64> = log.posted.iter().map(|(s, _)| *s).collect();
    assert!(
        seqs.windows(2).all(|w| w[0] < w[1]),
        "every switch must carry a larger seq than the one before: {:?}",
        log.posted
    );
    assert_eq!(
        log.posted.len(),
        log.accepted.len(),
        "the server dropped a switch: posted {:?}, accepted {:?}",
        log.posted,
        log.accepted
    );
    assert_eq!(log.accepted.last(), Some(&(seqs[seqs.len() - 1], Some(B))));
    assert_eq!(
        log.accepted.iter().map(|(_, c)| *c).collect::<Vec<_>>(),
        vec![Some(A), Some(NEW), Some(B)]
    );
    assert_eq!(st.app.active_session, Some(B));
    drop(log);
    server.abort();
}

/// TR-01: the same for `Fork` and `ContinuePiSession`, which also make a session.
#[tokio::test]
async fn t01_tr01_switch_after_fork_or_continue_is_not_dropped() {
    const A: u64 = 10;
    const B: u64 = 20;
    const NEW: u64 = 30;
    for make in [
        AppAction::Fork {
            id: A,
            entry_id: None,
            worktree: false,
        },
        AppAction::ContinuePiSession("/tmp/pi.jsonl".into()),
    ] {
        let (mut st, mut rx, mut rig, server) = switch_rig(NEW).await;
        st.select_session(A);
        rig.pump(&mut st, &mut rx).await;
        st.dispatch(make.clone());
        rig.pump(&mut st, &mut rx).await;
        assert_eq!(
            st.app.active_session,
            Some(NEW),
            "{make:?} opens the new session"
        );
        st.select_session(B);
        rig.pump(&mut st, &mut rx).await;
        let log = rig.log.lock().unwrap();
        assert_eq!(
            log.accepted.iter().map(|(_, c)| *c).collect::<Vec<_>>(),
            vec![Some(A), Some(NEW), Some(B)],
            "{make:?}: posted {:?}",
            log.posted
        );
        assert_eq!(
            log.posted.len(),
            log.accepted.len(),
            "{make:?}: a switch was dropped"
        );
        drop(log);
        server.abort();
    }
}

/// TR-09 (+ST-15): New session swaps the drafts and loads the panels of the new session.
#[tokio::test]
async fn t01_tr09_create_session_swaps_draft_and_loads_panels() {
    const A: u64 = 10;
    const NEW: u64 = 30;
    let (mut st, mut rx, mut rig, server) = switch_rig(NEW).await;

    st.select_session(A);
    rig.pump(&mut st, &mut rx).await;
    st.composer_edit.replace_text("draft A");
    rig.others.clear();

    st.dispatch(AppAction::CreateSession {
        cwd: "/tmp".into(),
        title: None,
        worktree: false,
    });
    rig.pump(&mut st, &mut rx).await;

    assert_eq!(st.app.active_session, Some(NEW));
    assert_eq!(
        st.composer_edit.text, "",
        "the new session has its own (empty) draft"
    );
    assert_eq!(st.app.drafts.get(&A).map(String::as_str), Some("draft A"));
    let queued = |f: fn(&AppAction) -> bool| {
        rig.others
            .iter()
            .any(|c| matches!(c, BackendCommand::App(a) if f(a)))
    };
    assert!(
        queued(|a| matches!(a, AppAction::LoadChanges(NEW))),
        "LoadChanges(NEW) must be queued, got {:?}",
        rig.others
    );
    assert!(
        queued(|a| matches!(a, AppAction::LoadFiles(NEW))),
        "LoadFiles(NEW) must be queued, got {:?}",
        rig.others
    );
    assert!(
        queued(|a| matches!(a, AppAction::LoadPrompts(NEW))),
        "LoadPrompts(NEW) must be queued, got {:?}",
        rig.others
    );

    st.select_session(A);
    rig.pump(&mut st, &mut rx).await;
    assert_eq!(st.composer_edit.text, "draft A", "A keeps its draft");
    server.abort();
}

/// TR-13: one fork (or resend) makes exactly one `/api/switch` call, and keeps its notice.
#[tokio::test]
async fn t01_tr13_fork_and_resend_switch_once() {
    const A: u64 = 10;
    const NEW: u64 = 30;
    for make in [
        BackendCommand::ForkSession {
            id: A,
            entry_id: Some(3),
            worktree: false,
        },
        BackendCommand::ResendEntry {
            id: A,
            entry_id: 3,
            text: Some("again".into()),
            model: None,
            worktree: false,
        },
    ] {
        let (mut st, mut rx, mut rig, server) = switch_rig(NEW).await;
        st.app.active_session = Some(A);
        let is_fork = matches!(make, BackendCommand::ForkSession { .. });
        st.send_command(make);
        rig.pump(&mut st, &mut rx).await;
        let log = rig.log.lock().unwrap();
        assert_eq!(
            log.posted.iter().map(|(_, c)| *c).collect::<Vec<_>>(),
            vec![Some(NEW)],
            "exactly one switch, to the new session: {:?}",
            log.posted
        );
        drop(log);
        assert_eq!(st.app.active_session, Some(NEW));
        if is_fork {
            assert!(
                st.app
                    .notices
                    .iter()
                    .any(|n| n.message == "Opened the new session. The original is unchanged."),
                "the fork notice stays"
            );
        }
        server.abort();
    }
}

// ── B1-07a: send safety (P-121, P-129) ───────────────────────────────────────

/// A mock server that keeps the JSON body of every `POST …/submit` and answers `status`.
async fn spawn_mock_submit_server(
    status: &'static str,
) -> (
    String,
    Arc<Mutex<Vec<serde_json::Value>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let bodies_srv = bodies.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let bodies = bodies_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("").to_string();
                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                let json = if path.ends_with("/submit") {
                    bodies
                        .lock()
                        .unwrap()
                        .push(serde_json::from_str(&body).unwrap_or_default());
                    if status.starts_with("200") {
                        r#"{"submissionId":1,"requestId":"r"}"#
                    } else {
                        r#"{"error":"The server is busy."}"#
                    }
                } else {
                    r#"{"error":"Not found"}"#
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), bodies, handle)
}

/// Runs every command in `rx` as the worker does; returns the events it emitted.
async fn b107a_run_queued(
    client: &PocketClient,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
) -> Vec<BackendEvent> {
    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| events.lock().unwrap().push(ev))
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };
    while let Ok(cmd) = rx.try_recv() {
        if !matches!(
            cmd,
            BackendCommand::App(AppAction::Submit { .. })
                | BackendCommand::SubmitWithAttachments { .. }
        ) {
            continue;
        }
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
    }
    events.lock().unwrap().clone()
}

fn b107a_composer(
    text: &str,
) -> (
    crate::app_state::DesktopState,
    tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = crate::app_state::DesktopState::new_with_demo(Some(tx), None, false);
    st.app.connection = pp_state::ConnectionStatus::Connected {
        url: "http://127.0.0.1:1".into(),
    };
    st.app.connection_id = Some("conn-1".into());
    st.select_session(2);
    st.composer_edit.replace_text(text);
    (st, rx)
}

/// P-129: with "Send @files along" on, `inlineFiles: true` reaches the submit route.
#[tokio::test]
async fn b107a_p129_inline_files_reach_submit_when_on() {
    let (base_url, bodies, server_task) = spawn_mock_submit_server("200 OK").await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");

    let (mut st, mut rx) = b107a_composer("look at @src/a.rs");
    st.composer_inline_files = true;
    st.submit_composer();
    b107a_run_queued(&client, &mut rx).await;

    let (mut off, mut rx_off) = b107a_composer("look at @src/a.rs");
    off.composer_inline_files = false;
    off.submit_composer();
    b107a_run_queued(&client, &mut rx_off).await;

    let bodies = bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert_eq!(bodies[0]["text"], "look at @src/a.rs");
    assert_eq!(bodies[0]["inlineFiles"], true, "{}", bodies[0]);
    assert!(
        bodies[0]["requestId"]
            .as_str()
            .is_some_and(|r| !r.is_empty())
    );
    assert!(bodies[1].get("inlineFiles").is_none(), "{}", bodies[1]);
    server_task.abort();
}

/// P-121: through the worker, a refused send gives the text back and shows one notice (no
/// second `ActionError` banner); an accepted send ends its sending record.
#[tokio::test]
async fn b107a_p121_worker_failure_gives_text_back_once() {
    let (base_url, _bodies, server_task) =
        spawn_mock_submit_server("503 Service Unavailable").await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    let (mut st, mut rx) = b107a_composer("hello");
    st.submit_composer();
    assert_eq!(st.composer_edit.text, "");
    let events = b107a_run_queued(&client, &mut rx).await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "{events:?}"
    );
    let notices_before = st.app.notices.len();
    for ev in events {
        st.apply_backend_event(ev);
    }
    assert_eq!(st.composer_edit.text, "hello");
    assert_eq!(st.app.notices.len(), notices_before + 1);
    assert!(
        st.app
            .notices
            .last()
            .unwrap()
            .message
            .contains("The server is busy."),
        "{}",
        st.app.notices.last().unwrap().message
    );
    server_task.abort();

    let (base_url, _bodies, server_task) = spawn_mock_submit_server("200 OK").await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    st.submit_composer();
    assert!(st.is_sending(2));
    for ev in b107a_run_queued(&client, &mut rx).await {
        st.apply_backend_event(ev);
    }
    assert!(!st.is_sending(2));
    assert_eq!(st.composer_edit.text, "");
    server_task.abort();
}

// ── T-02: a switch on a closed connection (TR-02) ────────────────────────────

/// TR-02: `POST /api/switch` that answers 409 "This connection is not open" (the stream dropped
/// or the server started again) is no error for the person: a new connection names the session.
#[tokio::test]
async fn t02_tr02_switch_409_emits_no_action_error() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let posted = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = posted.clone();
    let server = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let (head, body) = read_request(&mut sock).await;
            seen.lock()
                .unwrap()
                .push(format!("{} {body}", head.lines().next().unwrap_or("")));
            let json = r#"{"error":"This connection is not open"}"#;
            let resp = format!(
                "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                json.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| events.lock().unwrap().push(ev))
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };

    execute_command(
        client,
        Some("conn-closed".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::App(AppAction::SwitchSession(Some(9))),
        &emit,
        &emit_srv,
    )
    .await;
    server.abort();

    assert_eq!(posted.lock().unwrap().len(), 1, "the switch is posted once");
    let captured = events.lock().unwrap().clone();
    assert!(
        !captured
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "a 409 switch must not raise an error banner: {captured:?}"
    );
}

// ── B1-08a (P-196): StopTask routes by task kind and reloads the Running board ─

async fn spawn_mock_stop_task_server() -> (
    String,
    Arc<Mutex<Vec<(String, String)>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_srv = seen.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen = seen_srv.clone();
            tokio::spawn(async move {
                let (head, _body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("");
                let route = path.strip_prefix("/api").unwrap_or(path).to_string();
                seen.lock().unwrap().push((method.clone(), route.clone()));

                let (status, json) = if method == "GET" && route == "/running/board" {
                    (
                        "200 OK",
                        r#"{"now":1760000000000,"sessions":[],"schedules":[]}"#,
                    )
                } else if method == "POST"
                    && (route.ends_with("/stop") || route.ends_with("/abort"))
                {
                    ("200 OK", r#"{"ok":true}"#)
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#)
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen, handle)
}

#[tokio::test]
async fn b108a_p196_stop_task_routes_by_kind_and_reloads_board() {
    let (base_url, seen, server_task) = spawn_mock_stop_task_server().await;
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

    let cases = [
        ("pocket.shell", 11u64, "/c/42/shell/11/stop"),
        ("pocket.background", 12u64, "/c/42/background/12/stop"),
        (
            "pocket.extension-command",
            13u64,
            "/c/42/extension-commands/13/stop",
        ),
        ("pi.tool", 14u64, "/c/42/abort"),
    ];

    let bg_map = Arc::new(Mutex::new(HashMap::new()));

    for (kind, task_id, expected_route) in cases {
        seen.lock().unwrap().clear();
        events.lock().unwrap().clear();

        let cmd = BackendCommand::StopTask {
            conv_id: 42,
            kind: kind.to_string(),
            task_id,
        };
        assert!(!cmd.is_passive(), "StopTask must be user-initiated");

        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            bg_map.clone(),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;

        let reqs = seen.lock().unwrap().clone();
        assert_eq!(
            reqs,
            vec![
                ("POST".to_string(), expected_route.to_string()),
                ("GET".to_string(), "/running/board".to_string()),
            ],
            "kind `{kind}` must stop via `{expected_route}` then reload the running board"
        );

        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                BackendEvent::Server(ServerEvent::RunningBoardLoaded(b))
                    if b.now == 1_760_000_000_000
            )),
            "kind `{kind}` must emit RunningBoardLoaded after stopping, got: {evs:?}"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "unexpected ActionError for `{kind}`: {evs:?}"
        );
    }

    server_task.abort();
}

// ── B2-19d: `!` shell stop command (P-088) ──────────────────────────────────

#[tokio::test]
async fn b219d_p088_stop_shell_posts_stop_route() {
    let (base_url, seen, server_task) = spawn_mock_stop_task_server().await;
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

    let cmd = BackendCommand::StopShell {
        conv_id: 42,
        task_id: 99,
    };
    assert!(!cmd.is_passive(), "StopShell must be user-initiated");

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        cmd,
        &emit,
        &emit_srv,
    )
    .await;

    let reqs = seen.lock().unwrap().clone();
    assert_eq!(
        reqs,
        vec![
            ("POST".to_string(), "/c/42/shell/99/stop".to_string()),
            ("GET".to_string(), "/running/board".to_string()),
        ],
        "StopShell must post the shell stop route and refresh the running board"
    );

    let evs = events.lock().unwrap().clone();
    assert!(
        evs.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::RunningBoardLoaded(b))
                if b.now == 1_760_000_000_000
        )),
        "StopShell must emit RunningBoardLoaded after stopping, got: {evs:?}"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "unexpected ActionError for StopShell: {evs:?}"
    );

    server_task.abort();

    // Error path: a 404 from the stop route must emit ActionError (not passive).
    let (err_url, err_task) = spawn_mock_404_server().await;
    let err_client = PocketClient::new(&err_url, "test-token").expect("client");
    events.lock().unwrap().clear();
    execute_command(
        err_client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::StopShell {
            conv_id: 42,
            task_id: 99,
        },
        &emit,
        &emit_srv,
    )
    .await;
    let err_evs = events.lock().unwrap().clone();
    assert!(
        err_evs
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "failed StopShell must emit ActionError, got: {err_evs:?}"
    );
    err_task.abort();
}

// ── T-08: user commands of one conversation run in order (TR-06) ─────────────

/// A mock server that holds the FIRST `POST …/submit` for 200 ms. It writes a line to its log
/// when it takes a request in: `submit:<text>` after the hold, `files:<path>` at once.
async fn t08_spawn_mock_order_server()
-> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let log_srv = log.clone();
    let held_once = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let log = log_srv.clone();
            let held_once = held_once.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("").to_string();
                let path = first_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                let json = if path.ends_with("/submit") {
                    if !held_once.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let text = v
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    log.lock().unwrap().push(format!("submit:{text}"));
                    r#"{"submissionId":1,"requestId":"r"}"#
                } else if path.ends_with("/files") {
                    log.lock().unwrap().push(format!("files:{path}"));
                    r#"{"files":[]}"#
                } else {
                    r#"{"error":"Not found"}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), log, handle)
}

/// Sends `cmd` as the worker loop does: into its ordered queue (`spawn::lane_of`).
fn t08_run(queues: &mut super::spawn::OrderedQueues, client: &PocketClient, cmd: BackendCommand) {
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(|_| {});
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(|_| {});
    let client = client.clone();
    let lane = super::spawn::lane_of(&cmd);
    queues.run(lane, async move {
        execute_command(
            client,
            Some("conn-1".into()),
            1,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
    });
}

fn t08_submit(id: u64, text: &str) -> BackendCommand {
    BackendCommand::App(AppAction::Submit {
        id,
        text: text.into(),
        mode: pp_state::SendMode::FollowUp,
    })
}

async fn t08_wait_for(log: &Arc<Mutex<Vec<String>>>, count: usize) -> Vec<String> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let now = log.lock().unwrap().clone();
        if now.len() >= count {
            return now;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the server got only {now:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// TR-06: two sends of one conversation reach the server in the order the person sent them,
/// also when the server is slow with the first one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_tr06_two_sends_of_one_conversation_keep_their_order() {
    let (base_url, log, server) = t08_spawn_mock_order_server().await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    let mut queues = super::spawn::OrderedQueues::default();

    t08_run(&mut queues, &client, t08_submit(1, "A"));
    t08_run(&mut queues, &client, t08_submit(1, "B"));

    let log = t08_wait_for(&log, 2).await;
    assert_eq!(log, vec!["submit:A".to_string(), "submit:B".to_string()]);
    drop(queues);
    server.abort();
}

/// TR-06: sends of two conversations do not wait for each other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_tr06_sends_of_two_conversations_do_not_wait() {
    let (base_url, log, server) = t08_spawn_mock_order_server().await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    let mut queues = super::spawn::OrderedQueues::default();

    t08_run(&mut queues, &client, t08_submit(1, "A"));
    // The first send must be at the server (held) before the second one starts.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    t08_run(&mut queues, &client, t08_submit(2, "B"));

    let log = t08_wait_for(&log, 2).await;
    assert_eq!(log, vec!["submit:B".to_string(), "submit:A".to_string()]);
    assert_eq!(queues.open_queues(), 2);
    drop(queues);
    server.abort();
}

/// TR-06: a load of the same conversation does not wait for a slow send.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_tr06_a_load_is_not_blocked_by_a_slow_send() {
    let (base_url, log, server) = t08_spawn_mock_order_server().await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    let mut queues = super::spawn::OrderedQueues::default();

    let load = BackendCommand::App(AppAction::LoadFiles(1));
    assert_eq!(super::spawn::lane_of(&load), None);
    t08_run(&mut queues, &client, t08_submit(1, "A"));
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    t08_run(&mut queues, &client, load);

    let log = t08_wait_for(&log, 2).await;
    assert!(log[0].starts_with("files:"), "{log:?}");
    assert_eq!(log[1], "submit:A");
    drop(queues);
    server.abort();
}

/// TR-06: a stop after a send of the same conversation goes to the same queue, so it can not
/// pass the send; a command with no conversation goes to the global queue.
#[test]
fn t08_tr06_send_then_stop_share_one_queue() {
    use super::spawn::Lane;
    assert_eq!(
        super::spawn::lane_of(&t08_submit(3, "A")),
        super::spawn::lane_of(&BackendCommand::App(AppAction::Abort(3)))
    );
    assert_eq!(
        super::spawn::lane_of(&BackendCommand::App(AppAction::UpdateSession {
            id: 3,
            title: Some("x".into()),
            archived: None,
        })),
        Some(Lane::Conversation(3))
    );
    assert_eq!(
        super::spawn::lane_of(&BackendCommand::App(AppAction::CreateSession {
            cwd: "/tmp".into(),
            title: None,
            worktree: false,
        })),
        Some(Lane::Global)
    );
}

// ── B1-07d: edit queued & edit held (P-144, P-145) ───────────────────────────

/// Mock server that records `(method, route_without_api, body)` for queue/held edit routes and
/// answers with the given JSON draft body.
async fn spawn_mock_queue_edit_server(
    draft_json: &'static str,
) -> (
    String,
    Arc<Mutex<Vec<(String, String, serde_json::Value)>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_srv = seen.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen = seen_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("");
                let route = path.strip_prefix("/api").unwrap_or(path).to_string();
                let json_body: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                seen.lock()
                    .unwrap()
                    .push((method, route.clone(), json_body));
                let (status, resp_body) =
                    if route.ends_with("/edit-queued") || route.ends_with("/held") {
                        ("200 OK", draft_json)
                    } else {
                        ("404 Not Found", r#"{"error":"Not found"}"#)
                    };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen, handle)
}

/// P-144: `EditQueued` posts `{ submissionId }` to `/api/c/:id/edit-queued` and puts the returned
/// text (and attachments) back into the composer above any existing draft.
#[tokio::test]
async fn b107d_p144_edit_queued_posts_and_restores_into_composer() {
    const DRAFT: &str = r#"{"text":"revised queued prompt","attachments":[{"path":"/u/log.txt","name":"log.txt","mime":"text/plain","size":42}]}"#;
    let (base_url, seen, server_task) = spawn_mock_queue_edit_server(DRAFT).await;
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

    let cmd = BackendCommand::EditQueued {
        conv_id: 2,
        submission_id: 17,
    };
    assert!(!cmd.is_passive(), "EditQueued must be user-initiated");

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        cmd,
        &emit,
        &emit_srv,
    )
    .await;

    let reqs = seen.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    assert_eq!(reqs[0].0, "POST");
    assert_eq!(reqs[0].1, "/c/2/edit-queued");
    assert_eq!(reqs[0].2, serde_json::json!({ "submissionId": 17 }));

    let mut st = crate::app_state::DesktopState::new_with_demo(None, None, false);
    st.select_session(2);
    st.composer_edit.replace_text("typed meanwhile");
    st.app.set_active_draft("typed meanwhile".into());

    let evs = events.lock().unwrap().clone();
    assert!(
        !evs.iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "unexpected ActionError: {evs:?}"
    );
    for ev in evs {
        st.apply_backend_event(ev);
    }

    assert_eq!(
        st.composer_edit.text,
        "revised queued prompt\n\ntyped meanwhile"
    );
    assert_eq!(st.pending_attachments.of(2).len(), 1);
    assert_eq!(st.pending_attachments.of(2)[0].filename, "log.txt");

    server_task.abort();
}

/// P-145: `EditHeld` posts `{ action: "edit", key }` to `/api/c/:id/held` and puts the returned
/// text back into the composer.
#[tokio::test]
async fn b107d_p145_edit_held_posts_and_restores_into_composer() {
    const DRAFT: &str = r#"{"text":"held message text","attachments":[]}"#;
    let (base_url, seen, server_task) = spawn_mock_queue_edit_server(DRAFT).await;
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

    let cmd = BackendCommand::EditHeld {
        conv_id: 2,
        key: "held-42".into(),
    };
    assert!(!cmd.is_passive(), "EditHeld must be user-initiated");

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        cmd,
        &emit,
        &emit_srv,
    )
    .await;

    let reqs = seen.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    assert_eq!(reqs[0].0, "POST");
    assert_eq!(reqs[0].1, "/c/2/held");
    assert_eq!(
        reqs[0].2,
        serde_json::json!({ "action": "edit", "key": "held-42" })
    );

    let mut st = crate::app_state::DesktopState::new_with_demo(None, None, false);
    st.select_session(2);
    for ev in events.lock().unwrap().clone() {
        st.apply_backend_event(ev);
    }
    assert_eq!(st.composer_edit.text, "held message text");

    server_task.abort();
}

// ── T-18: a connect to another server drops the old server's late answers (ST-14, TR-12) ──

/// A mock server that answers `GET …/files` and `POST …/submit` after `delay_ms`, and counts
/// the requests it answered.
async fn t18_spawn_mock_server(
    delay_ms: u64,
) -> (String, Arc<AtomicU64>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let answered = Arc::new(AtomicU64::new(0));
    let answered_srv = answered.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let answered = answered_srv.clone();
            tokio::spawn(async move {
                let (head, _body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("").to_string();
                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                let json = if path.ends_with("/files") {
                    r#"{"files":[]}"#
                } else if path.ends_with("/submit") {
                    r#"{"submissionId":1,"requestId":"r"}"#
                } else {
                    r#"{"error":"Not found"}"#
                };
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
                answered.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            });
        }
    });
    (format!("http://{addr}"), answered, handle)
}

/// Runs `cmd` as the worker loop does: in its ordered queue, with the emits of the current
/// connection (`spawn::ConnectionScope`).
fn t18_run(
    scope: &super::spawn::ConnectionScope,
    queues: &mut super::spawn::OrderedQueues,
    client: &PocketClient,
    cmd: BackendCommand,
) {
    let emit = scope.emit.clone();
    let emit_srv = scope.emit_server.clone();
    let client = client.clone();
    let lane = super::spawn::lane_of(&cmd);
    queues.run(lane, async move {
        execute_command(
            client,
            Some("conn-1".into()),
            1,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
    });
}

/// ST-14 (+TR-12): a slow `LoadFiles` and a queued send on server A; the person connects to
/// server B; then A answers. No answer of A reaches the window; B's answers do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t18_st14_late_answers_of_the_old_server_are_dropped() {
    let (url_a, answered_a, server_a) = t18_spawn_mock_server(300).await;
    let (url_b, _answered_b, server_b) = t18_spawn_mock_server(0).await;
    let client_a = PocketClient::new(&url_a, "tok-a").expect("client a");
    let client_b = PocketClient::new(&url_b, "tok-b").expect("client b");

    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let base: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| events.lock().unwrap().push(ev))
    };
    let mut scope = super::spawn::ConnectionScope::new(
        base,
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let mut queues = super::spawn::OrderedQueues::default();

    assert!(
        !scope.begin(&url_a),
        "the first connection changes no server"
    );
    t18_run(
        &scope,
        &mut queues,
        &client_a,
        BackendCommand::App(AppAction::LoadFiles(5)),
    );
    // A send of conversation 5 waits in its queue behind a slow one (T-08).
    for text in ["first", "second"] {
        t18_run(
            &scope,
            &mut queues,
            &client_a,
            BackendCommand::SubmitWithAttachments {
                id: 5,
                text: text.into(),
                mode: pp_state::SendMode::FollowUp,
                attachments: Vec::new(),
                request_id: format!("req-{text}"),
                inline_files: false,
            },
        );
    }

    // Connect to B, as the worker loop does in `connect_to!`.
    assert!(scope.begin(&url_b), "B is another server");
    assert!(!scope.begin(&format!("{url_b}/")), "the same server again");
    queues = super::spawn::OrderedQueues::default();
    t18_run(
        &scope,
        &mut queues,
        &client_b,
        BackendCommand::App(AppAction::LoadFiles(6)),
    );

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while answered_a.load(std::sync::atomic::Ordering::SeqCst) < 3 {
        assert!(tokio::time::Instant::now() < deadline, "server A answers");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let evs = events.lock().unwrap().clone();
    assert!(
        evs.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::FilesLoaded {
                conversation_id: 6,
                ..
            })
        )),
        "B's answer arrives: {evs:?}"
    );
    assert!(
        !evs.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::FilesLoaded {
                conversation_id: 5,
                ..
            }) | BackendEvent::SubmitAccepted { .. }
                | BackendEvent::SubmitFailed { .. }
        )),
        "an answer of A reached the window: {evs:?}"
    );

    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = crate::app_state::DesktopState::new_with_demo(Some(tx), None, false);
    for ev in evs {
        st.take_backend_event(ev);
    }
    assert!(
        !st.app.rooms.contains_key(&5),
        "no FilesLoaded of A in the state"
    );
    drop(queues);
    server_a.abort();
    server_b.abort();
}

/// The subscription posts that a mock server got: `(route, connection, seq, on or ids)`, in
/// the order of arrival. It answers each with 200.
type SubscriptionLog = Arc<Mutex<Vec<(String, String, u64, serde_json::Value)>>>;

async fn spawn_mock_subscription_server() -> (String, SubscriptionLog, tokio::task::JoinHandle<()>)
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let log: SubscriptionLog = Arc::new(Mutex::new(Vec::new()));
    let log_srv = log.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let log = log_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("").to_string();
                // Without the `/api` part: see `spawn_mock_switch_server`.
                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                let route = path.strip_prefix("/api").unwrap_or(path).to_string();
                let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let connection = v["connection"].as_str().unwrap_or("").to_string();
                let seq = v["seq"].as_u64().unwrap_or(0);
                let what = v
                    .get("on")
                    .or_else(|| v.get("ids"))
                    .cloned()
                    .unwrap_or_default();
                log.lock().unwrap().push((route, connection, seq, what));
                let json = r#"{"pip":null}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), log, handle)
}

/// Runs `cmds` as the worker loop does: the order number is taken in command order
/// (`spawn/mod.rs`); the requests then run in `run_order`, as parallel tasks can.
async fn run_subscriptions(
    client: &PocketClient,
    conn_id: Option<&str>,
    cmds: Vec<BackendCommand>,
    run_order: &[usize],
) {
    let mut seqs = super::cmd_panels::SubscriptionSeqs::default();
    let switch_seq = 0;
    let numbered: Vec<(u64, BackendCommand)> = cmds
        .into_iter()
        .map(|cmd| (seqs.next(&cmd).unwrap_or(switch_seq), cmd))
        .collect();
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(|_| {});
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(|_| {});
    for &i in run_order {
        let (seq, cmd) = numbered[i].clone();
        execute_command(
            client.clone(),
            conn_id.map(str::to_string),
            seq,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
    }
}

/// TR-05: two `TogglePip` commands carry strictly growing `seq` values, also when the later
/// one reaches the server first; the server keeps the newer "off".
#[tokio::test]
async fn t19_tr05_toggle_pip_seq_grows_in_command_order() {
    let (base_url, log, server) = spawn_mock_subscription_server().await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    run_subscriptions(
        &client,
        Some("conn-1"),
        vec![
            BackendCommand::App(AppAction::TogglePip(true)),
            BackendCommand::App(AppAction::TogglePip(false)),
        ],
        &[1, 0],
    )
    .await;
    let posts = log.lock().unwrap().clone();
    assert_eq!(posts.len(), 2, "{posts:?}");
    assert!(
        posts
            .iter()
            .all(|(route, conn, ..)| route == "/pip" && conn == "conn-1")
    );
    let on_seq = posts
        .iter()
        .find(|p| p.3 == serde_json::json!(true))
        .unwrap()
        .2;
    let off_seq = posts
        .iter()
        .find(|p| p.3 == serde_json::json!(false))
        .unwrap()
        .2;
    assert!(on_seq >= 1 && off_seq > on_seq, "{posts:?}");
    // The server drops a `seq` that is not above the last one it took (`app.ts` `setPip`).
    let mut last = 0;
    let mut state = None;
    for (_, _, seq, on) in &posts {
        if *seq > last {
            last = *seq;
            state = Some(on.clone());
        }
    }
    assert_eq!(state, Some(serde_json::json!(false)), "the newer off wins");
    server.abort();
}

/// TR-05: each subscription kind has its own counter, and other commands take none.
#[tokio::test]
async fn t19_tr05_each_subscription_kind_counts_alone() {
    let (base_url, log, server) = spawn_mock_subscription_server().await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    run_subscriptions(
        &client,
        Some("conn-1"),
        vec![
            BackendCommand::SubscribeSubagents { on: true },
            BackendCommand::App(AppAction::SubscribePeeks(vec![4, 5])),
            BackendCommand::SubscribeSubagents { on: false },
            BackendCommand::App(AppAction::SubscribePeeks(Vec::new())),
            BackendCommand::App(AppAction::TogglePip(true)),
        ],
        &[0, 1, 2, 3, 4],
    )
    .await;
    let posts: Vec<(String, u64)> = log
        .lock()
        .unwrap()
        .iter()
        .map(|(route, _, seq, _)| (route.clone(), *seq))
        .collect();
    assert_eq!(
        posts,
        vec![
            ("/subagents".to_string(), 1),
            ("/peeks".to_string(), 1),
            ("/subagents".to_string(), 2),
            ("/peeks".to_string(), 2),
            ("/pip".to_string(), 1),
        ]
    );
    let mut seqs = super::cmd_panels::SubscriptionSeqs::default();
    assert_eq!(seqs.next(&BackendCommand::LoadSubagentsBoard), None);
    assert_eq!(
        seqs.next(&BackendCommand::App(AppAction::SwitchSession(Some(3)))),
        None
    );
    server.abort();
}

/// TR-04: with no open connection, no subscription goes out (no tab-id fallback); the next
/// `hello` sends it.
#[tokio::test]
async fn t19_tr04_no_connection_sends_no_subscription() {
    let (base_url, log, server) = spawn_mock_subscription_server().await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    run_subscriptions(
        &client,
        None,
        vec![
            BackendCommand::SubscribeSubagents { on: true },
            BackendCommand::App(AppAction::SubscribePeeks(vec![4])),
            BackendCommand::App(AppAction::TogglePip(true)),
        ],
        &[0, 1, 2],
    )
    .await;
    assert!(log.lock().unwrap().is_empty(), "{:?}", log.lock().unwrap());
    server.abort();
}

// ── T-09: readable user-facing errors (TR-17) ────────────────────────────────

/// The sockets that hold a [`reserve_refused_loopback_port`] port. Drop it to free the port.
pub(crate) struct RefusedPort {
    _client: tokio::net::TcpStream,
    _server: tokio::net::TcpStream,
    _listener: tokio::net::TcpListener,
}

/// Ports below the ephemeral range of Linux (32768-60999), macOS and Windows (49152-65535): the
/// system never gives one of them to a `bind("127.0.0.1:0")`, which is how every test gets a port.
pub(crate) const REFUSED_PORTS: std::ops::Range<u16> = 20_000..32_000;

/// X-212 / X-234, CIFIX-2, CIFIX-3: a loopback port that refuses connections on every system, and
/// that no parallel test can get while the returned value lives.
///
/// - Refused: a client socket, bound to the port without `SO_REUSEADDR` and connected to a
///   local listener, holds it, and nothing listens on it, so a connect gets a reset
///   (`ECONNREFUSED`, `WSAECONNREFUSED`). A bound socket that does not listen is refused on Linux
///   only: macOS drops the SYN (CI run 3).
/// - Reserved: a bind without `SO_REUSEADDR` fails with `AddrInUse` on every system. A bind with
///   `SO_REUSEADDR` (tokio and std listeners on Unix) passes over a connected socket on macOS
///   (BSD `in_pcbbind`, CI run 4), so the port is taken from [`REFUSED_PORTS`], where no
///   OS-assigned port is.
pub(crate) async fn reserve_refused_loopback_port() -> (RefusedPort, std::net::SocketAddr) {
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let span = u32::from(REFUSED_PORTS.end - REFUSED_PORTS.start);
    let seed = std::process::id().wrapping_mul(2_654_435_761)
        ^ std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
    for _ in 0..512 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let offset = seed.wrapping_add(n.wrapping_mul(7_919)) % span;
        let port = REFUSED_PORTS.start + u16::try_from(offset).unwrap();
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        // In use, in a reserved range (Windows), or in TIME_WAIT: try the next port.
        if socket
            .bind(std::net::SocketAddr::from(([127, 0, 0, 1], port)))
            .is_err()
        {
            continue;
        }
        let (client, accepted) = tokio::join!(
            socket.connect(listener.local_addr().unwrap()),
            listener.accept()
        );
        let client = client.unwrap();
        let addr = client.local_addr().unwrap();
        let reserved = RefusedPort {
            _client: client,
            _server: accepted.unwrap().0,
            _listener: listener,
        };
        return (reserved, addr);
    }
    panic!("no free loopback port in {REFUSED_PORTS:?}");
}

/// X-234: returns a reserved refused loopback port together with its `http://` URL. Keep the
/// value alive while exercising refused-connection paths so no parallel test can claim the port.
pub(crate) async fn reserve_refused_loopback_url() -> (RefusedPort, String) {
    let (reserved, addr) = reserve_refused_loopback_port().await;
    (reserved, format!("http://{addr}"))
}

#[tokio::test]
async fn t09_tr17_user_facing_error_maps_api_and_http_connect_errors() {
    use super::user_facing_error;
    use pp_protocol::ProtocolError;

    assert_eq!(
        user_facing_error(&ProtocolError::Api {
            status: 409,
            message: "  Already running  ".into(),
        }),
        "Already running"
    );
    assert_eq!(
        user_facing_error(&ProtocolError::Api {
            status: 500,
            message: "   ".into(),
        }),
        "Request failed (HTTP 500)"
    );
    assert_eq!(
        user_facing_error(&ProtocolError::Api {
            status: 401,
            message: String::new(),
        }),
        "The server refused this key"
    );
    assert_eq!(
        user_facing_error(&ProtocolError::Api {
            status: 403,
            message: String::new(),
        }),
        "The server refused this key"
    );

    let (reserved, unreachable) = reserve_refused_loopback_url().await;
    let client = PocketClient::new(&unreachable, "test-token").unwrap();
    let err = client.abort(77).await.expect_err("closed port must fail");
    drop(reserved);
    assert!(
        matches!(err, ProtocolError::Http(ref e) if e.is_connect()),
        "expected HTTP connect error, got {err:?}"
    );
    assert_eq!(user_facing_error(&err), "Cannot reach the server");
}

#[tokio::test]
async fn t09_tr17_execute_command_emits_readable_action_error() {
    let (base_url, server_task) = spawn_mock_404_server().await;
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

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::App(AppAction::Abort(77)),
        &emit,
        &emit_srv,
    )
    .await;
    server_task.abort();

    let api_errs: Vec<String> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            BackendEvent::Server(ServerEvent::ActionError(msg)) => Some(msg.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        api_errs,
        vec!["Not found".to_string()],
        "execute_command must emit the server error message, not raw HTTP status text"
    );

    // Connect error must emit "Cannot reach the server", not raw reqwest URL text.
    events.lock().unwrap().clear();
    let (reserved, unreachable) = reserve_refused_loopback_url().await;
    let dead_client = PocketClient::new(&unreachable, "test-token").expect("client");
    execute_command(
        dead_client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::App(AppAction::Abort(77)),
        &emit,
        &emit_srv,
    )
    .await;
    drop(reserved);

    let net_errs: Vec<String> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            BackendEvent::Server(ServerEvent::ActionError(msg)) => Some(msg.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(net_errs, vec!["Cannot reach the server".to_string()]);
}

async fn spawn_mock_limit_retry_server(
    response_body: &'static str,
) -> (
    String,
    Arc<Mutex<Vec<(String, String)>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_srv = seen.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen_req = seen_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                seen_req.lock().unwrap().push((method, path));
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_body.len(),
                    response_body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen, handle)
}

/// P-087 / P-243: `RetryLimit` posts `POST /api/c/:id/limit/retry`, clears the in-flight guard,
/// and shows `"Already trying: wait a moment."` when the gate replies `{ ok: false }`.
#[tokio::test]
async fn b219b_p087_retry_limit_posts_limit_retry_endpoint() {
    let (base_url, seen, server_task) = spawn_mock_limit_retry_server(r#"{"ok":true}"#).await;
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

    let cmd = BackendCommand::RetryLimit { conv_id: 42 };
    assert!(!cmd.is_passive(), "RetryLimit must be user-initiated");

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        cmd,
        &emit,
        &emit_srv,
    )
    .await;

    let expected_path = format!("/{}/c/42/limit/retry", "api");
    let reqs = seen.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    assert_eq!(reqs[0].0, "POST");
    assert_eq!(reqs[0].1, expected_path);

    let mut st = crate::app_state::DesktopState::new_with_demo(None, None, false);
    st.live_retry_inflight.insert(42);
    for ev in events.lock().unwrap().clone() {
        st.apply_backend_event(ev);
    }
    assert!(!st.live_retry_inflight.contains(&42));
    assert!(
        st.app.notices.is_empty(),
        "ok:true should not push a notice: {:?}",
        st.app.notices
    );
    server_task.abort();

    // When the gate replies `{ ok: false }`, inform the user matching web/transcript-live.js:376-378.
    let (base_url2, seen2, server_task2) = spawn_mock_limit_retry_server(r#"{"ok":false}"#).await;
    let client2 = PocketClient::new(&base_url2, "test-token").expect("client");
    let events2: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit2: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events2.clone();
        Arc::new(move |ev| events.lock().unwrap().push(ev))
    };
    let emit_srv2: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit2.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };

    execute_command(
        client2,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::RetryLimit { conv_id: 42 },
        &emit2,
        &emit_srv2,
    )
    .await;

    assert_eq!(
        seen2.lock().unwrap().as_slice(),
        &[("POST".to_string(), expected_path)]
    );
    st.live_retry_inflight.insert(42);
    for ev in events2.lock().unwrap().clone() {
        st.apply_backend_event(ev);
    }
    assert!(!st.live_retry_inflight.contains(&42));
    assert!(
        st.app
            .notices
            .iter()
            .any(|n| n.message == "Already trying: wait a moment."),
        "expected info notice when ok:false, got {:?}",
        st.app.notices
    );
    server_task2.abort();
}

/// ST-08: `Resync` runs in the worker loop (`spawn/mod.rs`, `connect::resync`). It is passive (no
/// error for the person), takes no ordered queue (T-08), and the dispatcher does nothing with it:
/// no request, no event.
#[tokio::test]
async fn t13_st08_resync_is_a_passive_worker_loop_command() {
    let cmd = BackendCommand::Resync;
    assert!(cmd.is_passive());
    assert_eq!(super::spawn::lane_of(&cmd), None);

    let (base_url, server_task) = spawn_mock_404_server().await;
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
    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        cmd,
        &emit,
        &emit_srv,
    )
    .await;
    server_task.abort();
    assert!(events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn b112d_p162_refresh_models_worker_emits_notice() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let Ok((mut sock, _)) = listener.accept().await else {
            return;
        };
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf).await;
        let body = r#"{"added":2,"removed":1,"total":18,"offline":false,"errors":[]}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        let _ = sock.shutdown().await;
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
    let events: Arc<Mutex<Vec<ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(|_| {});
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| {
            events.lock().unwrap().push(ev);
        })
    };

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::App(AppAction::RefreshModels),
        &emit,
        &emit_srv,
    )
    .await;
    server.abort();

    let notices: Vec<(String, String)> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            ServerEvent::Notice(n) => Some((n.level.clone(), n.message.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        notices,
        vec![(
            "info".to_string(),
            "Models refreshed: 2 added, 1 removed. 18 models available.".to_string(),
        )],
        "P-162: RefreshModels must emit a Notice with the web result summary"
    );
}

#[test]
fn b112d_p162_model_refresh_notice_text() {
    use pp_protocol::types::{ModelRefreshError, ModelRefreshResult};

    let no_change = super::actions::model_refresh_notice(&ModelRefreshResult {
        added: 0,
        removed: 0,
        total: 12,
        offline: false,
        errors: Vec::new(),
    });
    assert_eq!(no_change.level, "info");
    assert_eq!(no_change.message, "No model changes. 12 models available.");

    let changed = super::actions::model_refresh_notice(&ModelRefreshResult {
        added: 3,
        removed: 1,
        total: 14,
        offline: false,
        errors: Vec::new(),
    });
    assert_eq!(changed.level, "info");
    assert_eq!(
        changed.message,
        "Models refreshed: 3 added, 1 removed. 14 models available."
    );

    let offline = super::actions::model_refresh_notice(&ModelRefreshResult {
        added: 0,
        removed: 0,
        total: 5,
        offline: true,
        errors: Vec::new(),
    });
    assert_eq!(offline.level, "info");
    assert_eq!(
        offline.message,
        "Offline: reloaded cached models and configuration. No model changes. 5 models available."
    );

    let with_errors = super::actions::model_refresh_notice(&ModelRefreshResult {
        added: 1,
        removed: 0,
        total: 10,
        offline: false,
        errors: vec![ModelRefreshError {
            provider: "openrouter".into(),
            message: "timed out".into(),
        }],
    });
    assert_eq!(with_errors.level, "error");
    assert_eq!(
        with_errors.message,
        "Models refreshed: 1 added, 0 removed. 10 models available. Some providers could not refresh. See Providers for details."
    );
}

// ── T-43: `!` RunShell keeps its task and shows the pending row at once (P-088) ─────────────

/// A mock server: `POST /c/101/shell` answers task 77; the Running board lists session 101 without
/// that task yet (a board read before the task shows).
async fn t43_spawn_mock_shell_server() -> (
    String,
    Arc<Mutex<Vec<(String, String)>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_srv = seen.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen = seen_srv.clone();
            tokio::spawn(async move {
                let (head, _body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("");
                let route = path.strip_prefix("/api").unwrap_or(path).to_string();
                seen.lock().unwrap().push((method.clone(), route.clone()));
                let (status, json) = if method == "POST" && route == "/c/101/shell" {
                    ("200 OK", r#"{"taskId":77}"#)
                } else if method == "GET" && route == "/running/board" {
                    (
                        "200 OK",
                        r#"{"now":1760000000000,"sessions":[{"id":101,"title":"Demo","busy":false,"tasks":[]}],"schedules":[]}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen, handle)
}

#[tokio::test]
async fn t43_p088_run_shell_reloads_board_and_shows_pending_row_with_stop() {
    let (base_url, seen, server_task) = t43_spawn_mock_shell_server().await;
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

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::App(AppAction::RunShell {
            id: 101,
            command: "cargo check".into(),
            context: true,
        }),
        &emit,
        &emit_srv,
    )
    .await;
    server_task.abort();

    assert_eq!(
        seen.lock().unwrap().clone(),
        vec![
            ("POST".to_string(), "/c/101/shell".to_string()),
            ("GET".to_string(), "/running/board".to_string()),
        ],
        "P-088: RunShell must reload the Running board after it starts the command"
    );
    let evs = events.lock().unwrap().clone();
    let board = evs
        .iter()
        .find_map(|e| match e {
            BackendEvent::Server(ServerEvent::RunningBoardLoaded(b)) => Some(b.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("P-088: RunShell must emit RunningBoardLoaded, got {evs:?}"));
    let tasks: Vec<_> = board
        .sessions
        .iter()
        .filter(|s| s.id == 101)
        .flat_map(|s| s.tasks.iter())
        .filter(|t| t.id == 77)
        .collect();
    assert_eq!(
        tasks.len(),
        1,
        "P-088: the started task is tracked once: {board:?}"
    );
    assert_eq!(tasks[0].kind, "pocket.shell");

    // The real window draws the pending `!` row with Stop from that event.
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = crate::app_state::DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.inspector = pp_state::InspectorTab::None;
    for ev in evs {
        st.apply_backend_event(ev);
    }
    let mut rt = rune::Runtime::new(
        st,
        crate::ui::render_root,
        (1280.0, 900.0),
        rune::Env::new(true, 1.0),
    );
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    let has = |key: &str| {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    };
    assert!(
        has("primary-sh-pend-77-stop"),
        "P-088: the pending `!` row with Stop must show at once"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Running cargo check…"))
    );
}

// ── CONN-FIX: command errors that a person sees use the T-09 words (SC-02) ───────────────

#[tokio::test]
async fn connfix_sc02_failed_send_gives_readable_error_without_url() {
    let (reserved, unreachable) = reserve_refused_loopback_url().await;
    let dead_client = PocketClient::new(&unreachable, "test-token").expect("client");
    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| events.lock().unwrap().push(ev))
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };
    execute_command(
        dead_client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::SubmitWithAttachments {
            id: 77,
            text: "hello".into(),
            mode: pp_state::SendMode::Steer,
            attachments: Vec::new(),
            request_id: "r-1".into(),
            inline_files: false,
        },
        &emit,
        &emit_srv,
    )
    .await;
    drop(reserved);
    let errors: Vec<String> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            BackendEvent::SubmitFailed { error, .. } => Some(error.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(errors, vec!["Cannot reach the server".to_string()]);
}

// ── T-50: Stop jobs reads the list itself (X-102); readable composer errors (X-108) ──

/// A mock server for a worker with three background jobs (two live, one done). It logs every
/// `(method, route)` without the `/api` part.
async fn t50_spawn_mock_jobs_server() -> (
    String,
    Arc<Mutex<Vec<(String, String)>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_srv = seen.clone();
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen_srv.clone();
            tokio::spawn(async move {
                let (head, _body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("");
                let route = path.strip_prefix("/api").unwrap_or(path).to_string();
                seen.lock().unwrap().push((method.clone(), route.clone()));
                let (status, json) = if method == "GET" && route == "/c/42/background" {
                    (
                        "200 OK",
                        r#"{"tasks":[{"id":"000031","taskId":31,"command":"vite dev","status":"running"},{"id":"000032","taskId":32,"command":"cargo build","status":"starting"},{"id":"000033","taskId":33,"command":"echo done","status":"done"}]}"#,
                    )
                } else if method == "GET" && route == "/running/board" {
                    (
                        "200 OK",
                        r#"{"now":1760000000000,"sessions":[],"schedules":[]}"#,
                    )
                } else if method == "POST" && route.ends_with("/stop") {
                    ("200 OK", r#"{"ok":true}"#)
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen, handle)
}

/// X-102: `StopWorkerBackgroundJobs` loads the job list and posts one stop for each running or
/// starting job, then shows one notice with the count.
#[tokio::test]
async fn t50_x102_stop_worker_jobs_loads_the_list_and_stops_each_live_job() {
    let (base_url, seen, server_task) = t50_spawn_mock_jobs_server().await;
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

    let cmd = BackendCommand::StopWorkerBackgroundJobs { conv_id: 42 };
    assert!(!cmd.is_passive(), "Stop jobs is a user command");
    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        cmd,
        &emit,
        &emit_srv,
    )
    .await;
    server_task.abort();

    let reqs = seen.lock().unwrap().clone();
    assert_eq!(
        reqs.first(),
        Some(&("GET".to_string(), "/c/42/background".to_string()))
    );
    let stops: Vec<&str> = reqs
        .iter()
        .filter(|(m, r)| m == "POST" && r.ends_with("/stop"))
        .map(|(_, r)| r.as_str())
        .collect();
    assert_eq!(
        stops,
        vec!["/c/42/background/31/stop", "/c/42/background/32/stop"],
        "two live jobs, two stops: {reqs:?}"
    );

    let evs = events.lock().unwrap().clone();
    let notices: Vec<&str> = evs
        .iter()
        .filter_map(|e| match e {
            BackendEvent::Server(ServerEvent::Notice(n)) => Some(n.message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(notices, vec!["Stopped 2 background jobs."], "{evs:?}");
    assert!(
        !evs.iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "{evs:?}"
    );
    assert!(
        evs.iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::RunningBoardLoaded(_)))),
        "the Running board reloads after the stops: {evs:?}"
    );
}

/// X-108: a refused send (HTTP 500) shows the server's words, not the raw
/// `API error (HTTP 500)` text; a refused upload too.
#[tokio::test]
async fn t50_x108_composer_errors_are_readable() {
    let (base_url, _bodies, server_task) =
        spawn_mock_submit_server("500 Internal Server Error").await;
    let client = PocketClient::new(&base_url, "test-token").expect("client");
    let (mut st, mut rx) = b107a_composer("hello");
    st.submit_composer();
    let events = b107a_run_queued(&client, &mut rx).await;
    let error = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::SubmitFailed { error, .. } => Some(error.clone()),
            _ => None,
        })
        .expect("a SubmitFailed event");
    assert_eq!(error, "The server is busy.");
    for ev in events {
        st.apply_backend_event(ev);
    }
    let notice = st.app.notices.last().expect("a notice").message.clone();
    assert!(notice.contains("The server is busy."), "{notice}");
    assert!(
        !notice.contains("HTTP") && !notice.contains("API error"),
        "the notice must not show raw error text: {notice}"
    );

    let path = std::env::temp_dir().join(format!("t50-x108-{}.txt", std::process::id()));
    std::fs::write(&path, b"note").expect("write a scratch file");
    let uploaded: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let uploaded = uploaded.clone();
        Arc::new(move |ev| uploaded.lock().unwrap().push(ev))
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };
    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::UploadAttachment {
            conv_id: 2,
            local_id: 1,
            path: path.clone(),
        },
        &emit,
        &emit_srv,
    )
    .await;
    let _ = std::fs::remove_file(&path);
    server_task.abort();
    let upload_error = uploaded
        .lock()
        .unwrap()
        .iter()
        .find_map(|e| match e {
            BackendEvent::AttachmentUploaded { result: Err(e), .. } => Some(e.clone()),
            _ => None,
        })
        .expect("a failed AttachmentUploaded event");
    assert!(
        !upload_error.contains("HTTP") && !upload_error.contains("API error"),
        "the upload error must not show raw error text: {upload_error}"
    );
}

#[tokio::test]
async fn b224a_p049_send_typing_posts_and_swallows_errors() {
    use pp_protocol::types::TypingPlace;
    use std::sync::atomic::{AtomicBool, Ordering};

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback typing mock");
    let addr = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<(String, String, serde_json::Value)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let fail_next = Arc::new(AtomicBool::new(false));
    let seen_srv = seen.clone();
    let fail_srv = fail_next.clone();
    let server_task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen = seen_srv.clone();
            let fail = fail_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("").to_string();
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let raw_path = parts.next().unwrap_or("");
                let route = raw_path
                    .strip_prefix("/api")
                    .unwrap_or(raw_path)
                    .to_string();
                let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                seen.lock().unwrap().push((method, route, parsed));
                let (status, resp_body) = if fail.load(Ordering::SeqCst) {
                    ("500 Internal Server Error", r#"{"error":"boom"}"#)
                } else {
                    ("200 OK", r#"{"ok":true}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").unwrap();
    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_ev = events.clone();
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> =
        Arc::new(move |ev| events_ev.lock().unwrap().push(ev));
    let events_srv = events.clone();
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> =
        Arc::new(move |ev| events_srv.lock().unwrap().push(BackendEvent::Server(ev)));
    let bg_map: Arc<Mutex<HashMap<(u64, u64), String>>> = Arc::new(Mutex::new(HashMap::new()));

    let cmd_start = BackendCommand::SendTyping {
        id: 42,
        place: Some(TypingPlace::Pi),
    };
    assert!(cmd_start.is_passive(), "SendTyping must be passive");
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        cmd_start,
        &emit,
        &emit_srv,
    )
    .await;

    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        BackendCommand::SendTyping {
            id: 42,
            place: None,
        },
        &emit,
        &emit_srv,
    )
    .await;

    // Server error must be silent (no ActionError banner).
    fail_next.store(true, Ordering::SeqCst);
    execute_command(
        client,
        Some("conn-1".into()),
        3,
        bg_map,
        BackendCommand::SendTyping {
            id: 42,
            place: Some(TypingPlace::Chat),
        },
        &emit,
        &emit_srv,
    )
    .await;

    server_task.abort();

    assert_eq!(
        seen.lock().unwrap().clone(),
        vec![
            (
                "POST".to_string(),
                "/c/42/typing".to_string(),
                serde_json::json!({"where": "pi"}),
            ),
            (
                "POST".to_string(),
                "/c/42/typing".to_string(),
                serde_json::json!({"where": null}),
            ),
            (
                "POST".to_string(),
                "/c/42/typing".to_string(),
                serde_json::json!({"where": "chat"}),
            ),
        ],
        "P-049: SendTyping must POST conversation typing with place"
    );
    assert!(
        events.lock().unwrap().is_empty(),
        "P-049: SendTyping errors must be silent and emit no events"
    );
}

#[tokio::test]
async fn t28_x22_download_artifact_requests_version_url_saves_unique_file_and_emits_notice() {
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_srv = seen.clone();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock artifact download server");
    let addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen_srv = seen_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let target = parts.next().unwrap_or("").to_string();
                seen_srv.lock().unwrap().push((method, target.clone()));

                let (status, content_type, body): (&str, &str, &[u8]) =
                    if target.contains("/artifacts/my%20chart/download") {
                        ("200 OK", "text/html; charset=utf-8", b"<h1>Chart v3</h1>")
                    } else if target.contains("/artifacts/bundle/download") {
                        ("200 OK", "application/zip", b"PK\x03\x04fake-zip-bytes")
                    } else {
                        (
                            "404 Not Found",
                            "application/json",
                            br#"{"error":"Artifact not found"}"#,
                        )
                    };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(body).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let base_url = format!("http://{addr}");
    let client = PocketClient::new(&base_url, "test-token").expect("client");

    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| {
            events.lock().unwrap().push(ev);
        })
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };
    let bg_map = Arc::new(Mutex::new(HashMap::new()));

    let tmp_dir = std::env::temp_dir().join(format!(
        "ppd-t28-download-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));

    // 1. First download of `my chart` at version 3 -> `my-chart-v3.html`.
    let cmd = BackendCommand::DownloadArtifact {
        conv_id: 42,
        artifact_id: "my chart".into(),
        artifact_type: "html".into(),
        version: Some(3),
        dest_dir: Some(tmp_dir.clone()),
    };
    assert!(!cmd.is_passive(), "DownloadArtifact must be user-initiated");
    execute_command(
        client.clone(),
        Some("conn-t28".into()),
        1,
        bg_map.clone(),
        cmd.clone(),
        &emit,
        &emit_srv,
    )
    .await;

    // 2. Second download of the same artifact/version -> unique file `my-chart-v3-2.html`.
    execute_command(
        client.clone(),
        Some("conn-t28".into()),
        2,
        bg_map.clone(),
        cmd,
        &emit,
        &emit_srv,
    )
    .await;

    // 3. Bundled ZIP artifact at version 2 -> `bundle-v2.zip`.
    execute_command(
        client.clone(),
        Some("conn-t28".into()),
        3,
        bg_map.clone(),
        BackendCommand::DownloadArtifact {
            conv_id: 42,
            artifact_id: "bundle".into(),
            artifact_type: "html".into(),
            version: Some(2),
            dest_dir: Some(tmp_dir.clone()),
        },
        &emit,
        &emit_srv,
    )
    .await;

    // 4. Missing artifact -> ActionError notice (user-initiated command).
    execute_command(
        client.clone(),
        Some("conn-t28".into()),
        4,
        bg_map,
        BackendCommand::DownloadArtifact {
            conv_id: 42,
            artifact_id: "missing".into(),
            artifact_type: "html".into(),
            version: Some(1),
            dest_dir: Some(tmp_dir.clone()),
        },
        &emit,
        &emit_srv,
    )
    .await;

    server_task.abort();

    let api_prefix = format!("{}{}", "/", "api");
    assert_eq!(
        seen.lock().unwrap().clone(),
        vec![
            (
                "GET".to_string(),
                format!("{api_prefix}/c/42/artifacts/my%20chart/download?version=3")
            ),
            (
                "GET".to_string(),
                format!("{api_prefix}/c/42/artifacts/my%20chart/download?version=3")
            ),
            (
                "GET".to_string(),
                format!("{api_prefix}/c/42/artifacts/bundle/download?version=2")
            ),
            (
                "GET".to_string(),
                format!("{api_prefix}/c/42/artifacts/missing/download?version=1")
            ),
        ],
        "X-22: download command must call artifacts download route with ?version="
    );

    let first_path = tmp_dir.join("my-chart-v3.html");
    let second_path = tmp_dir.join("my-chart-v3-2.html");
    let zip_path = tmp_dir.join("bundle-v2.zip");
    assert_eq!(
        std::fs::read(&first_path).expect("first file written"),
        b"<h1>Chart v3</h1>"
    );
    assert_eq!(
        std::fs::read(&second_path).expect("second unique file written"),
        b"<h1>Chart v3</h1>"
    );
    assert_eq!(
        std::fs::read(&zip_path).expect("zip file written"),
        b"PK\x03\x04fake-zip-bytes"
    );

    let evs = events.lock().unwrap().clone();
    let downloads: Vec<std::path::PathBuf> = evs
        .iter()
        .filter_map(|e| match e {
            BackendEvent::FileDownloaded {
                dest,
                server_origin: Some(_),
            } => Some(dest.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        downloads,
        vec![first_path, second_path, zip_path],
        "X-22 / X-249: each successful artifact download must emit FileDownloaded with saved path and origin: {evs:?}"
    );

    let errors: Vec<String> = evs
        .iter()
        .filter_map(|e| match e {
            BackendEvent::Server(ServerEvent::ActionError(msg)) => Some(msg.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        errors,
        vec!["Artifact not found".to_string()],
        "X-22: 404 download must emit user-facing ActionError"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn t40_x117_refresh_models_emits_backend_event_with_provider_errors() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let Ok((mut sock, _)) = listener.accept().await else {
            return;
        };
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf).await;
        let body = r#"{"added":1,"removed":0,"total":14,"offline":false,"errors":[{"provider":"anthropic","message":"401 Unauthorized"}]}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        let _ = sock.shutdown().await;
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
    let backend_events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let backend_events = backend_events.clone();
        Arc::new(move |ev| {
            backend_events.lock().unwrap().push(ev);
        })
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(|_| {});

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::App(AppAction::RefreshModels),
        &emit,
        &emit_srv,
    )
    .await;
    server.abort();

    let refreshed: Vec<pp_protocol::types::ModelRefreshResult> = backend_events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            BackendEvent::ModelsRefreshed(res) => Some(res.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        refreshed.len(),
        1,
        "X-117: RefreshModels must emit BackendEvent::ModelsRefreshed"
    );
    assert_eq!(refreshed[0].errors.len(), 1);
    assert_eq!(refreshed[0].errors[0].provider, "anthropic");
    assert_eq!(refreshed[0].errors[0].message, "401 Unauthorized");
}

#[tokio::test]
async fn b111b_p026_remove_worktree_posts_payload_and_409_uncommitted_leads_to_remove_anyway() {
    let seen_bodies: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_bodies_srv = seen_bodies.clone();
    let req_count = Arc::new(AtomicU64::new(0));
    let req_count_srv = req_count.clone();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen_bodies = seen_bodies_srv.clone();
            let req_count = req_count_srv.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let raw = String::from_utf8_lossy(&buf[..n]);
                let first_line = raw.lines().next().unwrap_or("");
                let body_str = raw.split("\r\n\r\n").nth(1).unwrap_or("");
                if first_line.starts_with("POST ") && first_line.contains("/c/42/worktree") {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_str) {
                        seen_bodies.lock().unwrap().push(val);
                    }
                    let idx = req_count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let (status, resp_body) = match idx {
                        0 => (
                            "409 Conflict",
                            r#"{"error":"The worktree has uncommitted changes."}"#,
                        ),
                        1 => ("200 OK", r#"{"ok":true}"#),
                        _ => (
                            "409 Conflict",
                            r#"{"error":"Pi is working in this session."}"#,
                        ),
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else {
                    let resp =
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) RemoveWorktree { force: false } -> posts {remove: true, force: false}; 409 uncommitted changes -> WorktreeRemoveDirty
    let cmd_soft = BackendCommand::App(AppAction::RemoveWorktree {
        id: 42,
        force: false,
    });
    assert!(!cmd_soft.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        cmd_soft,
        &emit,
        &emit_srv,
    )
    .await;

    let mut st = crate::app_state::DesktopState::new_with_demo(None, None, false);
    st.app.active_session = Some(42);
    let mut room = pp_state::RoomState::default();
    room.header.id = 42;
    room.header.worktree = Some(pp_protocol::types::SessionWorktree {
        path: Some("/wt/42".into()),
        branch: "feat/wt".into(),
        source: "/repo".into(),
    });
    st.app.rooms.insert(42, room);
    st.open_overlay(crate::app_state::Overlay::Worktree);
    st.worktree_remove_busy = Some((42, "feat/wt".into()));

    let evs_after_soft: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs_after_soft
            .iter()
            .any(|e| matches!(e, BackendEvent::WorktreeRemoveDirty { conv_id: 42 })),
        "409 uncommitted changes must emit WorktreeRemoveDirty, got {evs_after_soft:?}"
    );
    assert!(
        !evs_after_soft
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "409 uncommitted changes must not emit global ActionError: {evs_after_soft:?}"
    );
    for ev in evs_after_soft {
        st.apply_backend_event(ev);
    }
    assert_eq!(
        st.worktree_remove_dirty,
        Some(42),
        "409 uncommitted changes must enter the Remove anyway state"
    );
    assert_eq!(st.worktree_remove_busy, None);

    // 2) RemoveWorktree { force: true } -> posts {remove: true, force: true}; 200 -> WorktreeRemoved
    st.worktree_remove_busy = Some((42, "feat/wt".into()));
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        BackendCommand::App(AppAction::RemoveWorktree {
            id: 42,
            force: true,
        }),
        &emit,
        &emit_srv,
    )
    .await;

    let evs_after_force: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs_after_force
            .iter()
            .any(|e| matches!(e, BackendEvent::WorktreeRemoved { conv_id: 42 })),
        "force remove 200 must emit WorktreeRemoved, got {evs_after_force:?}"
    );
    for ev in evs_after_force {
        st.apply_backend_event(ev);
    }
    assert_eq!(st.overlay, None, "successful remove must close the sheet");
    assert_eq!(st.worktree_remove_dirty, None);
    assert_eq!(
        st.app.notices.last().map(|n| n.message.as_str()),
        Some("Removed the worktree. The branch feat/wt stays.")
    );

    // 3) Other 409 refusal (not uncommitted changes) -> WorktreeRemoveFailed + ActionError
    st.worktree_remove_busy = Some((42, "feat/wt".into()));
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        3,
        bg_map,
        BackendCommand::App(AppAction::RemoveWorktree {
            id: 42,
            force: false,
        }),
        &emit,
        &emit_srv,
    )
    .await;

    let evs_after_other: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs_after_other
            .iter()
            .any(|e| matches!(e, BackendEvent::WorktreeRemoveFailed { conv_id: 42 })),
        "other refusal must emit WorktreeRemoveFailed, got {evs_after_other:?}"
    );
    assert!(
        evs_after_other.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::ActionError(msg)) if msg == "Pi is working in this session."
        )),
        "other refusal must surface the server error message: {evs_after_other:?}"
    );
    for ev in evs_after_other {
        st.apply_backend_event(ev);
    }
    assert_eq!(st.worktree_remove_busy, None);
    assert_eq!(st.worktree_remove_dirty, None);

    let bodies = seen_bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 3);
    assert_eq!(
        bodies[0],
        serde_json::json!({ "remove": true, "force": false })
    );
    assert_eq!(
        bodies[1],
        serde_json::json!({ "remove": true, "force": true })
    );
    assert_eq!(
        bodies[2],
        serde_json::json!({ "remove": true, "force": false })
    );

    server.abort();
}

#[tokio::test]
async fn t36_x56_revert_change_worker_emits_completion_notice_with_is_new() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let revert_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let revert_paths_srv = revert_paths.clone();
    let fail_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fail_next_srv = fail_next.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let revert_paths = revert_paths_srv.clone();
            let fail_next = fail_next_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body_text = req.split("\r\n\r\n").nth(1).unwrap_or("");

                let (status, resp_body) = if first_line.contains("/changes/revert") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body_text)
                        && let Some(p) = v.get("path").and_then(|s| s.as_str())
                    {
                        revert_paths.lock().unwrap().push(p.to_string());
                    }
                    if fail_next.swap(false, std::sync::atomic::Ordering::SeqCst) {
                        (
                            "500 Internal Server Error",
                            r#"{"error":"git checkout failed"}"#,
                        )
                    } else {
                        ("200 OK", r#"{"ok":true}"#)
                    }
                } else if first_line.contains("/changes") {
                    (
                        "200 OK",
                        r#"{"repo":{"root":"/tmp/demo","branch":"main","head":"abc"},"files":[],"more":0,"piOnly":[]}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#)
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) Modified file (is_new: false) -> "<path> is as the last commit has it." + ChangesLoaded
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        BackendCommand::App(AppAction::RevertChange {
            id: 7,
            path: "src/app.rs".into(),
            is_new: false,
        }),
        &emit,
        &emit_srv,
    )
    .await;
    let evs1: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::Notice(n))
                if n.level == "info" && n.message == "src/app.rs is as the last commit has it."
        )),
        "reverted modified file must emit web completion notice: {evs1:?}"
    );
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::ChangesLoaded {
                conversation_id: 7,
                ..
            })
        )),
        "revert must reload changes: {evs1:?}"
    );

    // 2) New file (is_new: true) -> "Deleted <path>." + ChangesLoaded
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        BackendCommand::App(AppAction::RevertChange {
            id: 7,
            path: "src/new.rs".into(),
            is_new: true,
        }),
        &emit,
        &emit_srv,
    )
    .await;
    let evs2: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::Notice(n))
                if n.level == "info" && n.message == "Deleted src/new.rs."
        )),
        "deleted new file must emit web completion notice: {evs2:?}"
    );

    // 3) Server failure -> ActionError only, NO completion notice
    fail_next.store(true, std::sync::atomic::Ordering::SeqCst);
    execute_command(
        client,
        Some("conn-1".into()),
        3,
        bg_map,
        BackendCommand::App(AppAction::RevertChange {
            id: 7,
            path: "src/fail.rs".into(),
            is_new: false,
        }),
        &emit,
        &emit_srv,
    )
    .await;
    let evs3: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        !evs3
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::Notice(_)))),
        "failed revert must NOT emit a completion notice: {evs3:?}"
    );
    assert!(
        evs3.iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "failed revert must emit ActionError: {evs3:?}"
    );

    assert_eq!(
        *revert_paths.lock().unwrap(),
        vec!["src/app.rs", "src/new.rs", "src/fail.rs"]
    );
    server.abort();
}

#[tokio::test]
async fn t59_x138_load_worktree_preview_emits_requested_cwd() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let _ = read_request(&mut sock).await;
            // Real server response shape: omits top-level `cwd` and `path`.
            let body = r#"{"ok":true,"status":"ready","branch":"main"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| events.lock().unwrap().push(ev))
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };

    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::LoadWorktreePreview {
            conv_id: None,
            cwd: Some("/proj/first".into()),
        },
        &emit,
        &emit_srv,
    )
    .await;

    let captured = events.lock().unwrap().clone();
    assert!(
        captured.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: Some(cwd),
                preview,
            }) if cwd == "/proj/first" && preview.ok && preview.status == "ready"
        )),
        "LoadWorktreePreview must echo requested cwd on WorktreePreviewLoaded, got {captured:?}"
    );

    server.abort();
}

#[tokio::test]
async fn t59_x140_history_and_full_entry_errors_emit_quiet_failure_events() {
    let (base_url, server_task) = spawn_mock_404_server().await;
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

    for cmd in [
        BackendCommand::LoadEarlierHistory {
            id: 77,
            before: Some(10),
            around: None,
            until: None,
        },
        BackendCommand::LoadFullEntry {
            id: 77,
            entry_id: 20,
        },
    ] {
        assert!(cmd.is_passive());
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            bg_map.clone(),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
    }

    let captured = events.lock().unwrap().clone();
    assert!(
        !captured
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "history and full-entry load failures must stay quiet, got {captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|e| matches!(e, BackendEvent::HistoryPageFailed { conv_id: 77 })),
        "LoadEarlierHistory error must emit HistoryPageFailed, got {captured:?}"
    );
    assert!(
        captured.iter().any(|e| matches!(
            e,
            BackendEvent::FullEntryFailed {
                conv_id: 77,
                entry_id: 20
            }
        )),
        "LoadFullEntry error must emit FullEntryFailed, got {captured:?}"
    );

    server_task.abort();
}

#[tokio::test]
async fn b111a_p050_load_trust_and_set_trust_posts_choice_and_updates_room_state() {
    let seen_requests: Arc<Mutex<Vec<(String, String, serde_json::Value)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let seen_srv = seen_requests.clone();
    let post_count = Arc::new(AtomicU64::new(0));
    let post_count_srv = post_count.clone();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen = seen_srv.clone();
            let post_count = post_count_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let json_body: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                let route = path.strip_prefix("/api").unwrap_or(&path).to_string();
                seen.lock()
                    .unwrap()
                    .push((method.clone(), route.clone(), json_body));

                let (status, resp_body) = if method == "GET" && route == "/c/42/trust" {
                    (
                        "200 OK",
                        r#"{"folder":"/home/owner/work/app","parent":"/home/owner/work","saved":null,"defaultProjectTrust":"ask","trusted":false,"folders":["/home/owner/work/app/.agents/skills"],"skills":[{"name":"deploy","description":"Ship it"}],"ownSkills":[],"settings":true,"ask":true}"#,
                    )
                } else if method == "POST" && route == "/c/42/trust" {
                    let idx = post_count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    match idx {
                        0 => (
                            "200 OK",
                            r#"{"folder":"/home/owner/work/app","parent":"/home/owner/work","saved":{"path":"/home/owner/work/app","trusted":true},"defaultProjectTrust":"ask","trusted":true,"folders":["/home/owner/work/app/.agents/skills"],"skills":[{"name":"deploy","description":"Ship it"}],"ownSkills":[],"settings":true,"ask":false}"#,
                        ),
                        1 => (
                            "200 OK",
                            r#"{"folder":"/home/owner/work/app","parent":"/home/owner/work","saved":{"path":"/home/owner/work","trusted":true},"defaultProjectTrust":"ask","trusted":true,"folders":["/home/owner/work/app/.agents/skills"],"skills":[{"name":"deploy","description":"Ship it"}],"ownSkills":[],"settings":false,"ask":false}"#,
                        ),
                        2 => (
                            "200 OK",
                            r#"{"folder":"/home/owner/work/app","parent":"/home/owner/work","saved":{"path":"/home/owner/work/app","trusted":false},"defaultProjectTrust":"ask","trusted":false,"folders":["/home/owner/work/app/.agents/skills"],"skills":[{"name":"deploy","description":"Ship it"}],"ownSkills":[],"settings":true,"ask":false}"#,
                        ),
                        _ => (
                            "409 Conflict",
                            r#"{"error":"Pi's trust store (~/.pi/agent/trust.json) cannot be read, so no answer can be saved. Mend or delete it first."}"#,
                        ),
                    }
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#)
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    let mut st = crate::app_state::DesktopState::new_with_demo(None, None, false);
    st.app.user.role = "owner".into();
    st.app.server_meta.home = Some("/home/owner".into());
    st.app.active_session = Some(42);
    let mut room = pp_state::RoomState::default();
    room.header.id = 42;
    room.header.cwd = "/home/owner/work/app".into();
    room.agent.cwd = "/home/owner/work/app".into();
    st.app.rooms.insert(42, room);

    // 1. LoadTrust is passive, calls GET /api/c/42/trust, and populates room.project_trust.
    let load_cmd = BackendCommand::LoadTrust { id: 42 };
    assert!(load_cmd.is_passive(), "LoadTrust must be passive");
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        load_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    for ev in events.lock().unwrap().drain(..) {
        st.apply_backend_event(ev);
    }
    let loaded = st.app.rooms[&42]
        .project_trust
        .as_ref()
        .expect("room.project_trust populated after LoadTrust");
    assert_eq!(loaded.0, "/home/owner/work/app");
    assert!(loaded.1.ask && !loaded.1.trusted && loaded.1.settings);

    // 2. SetTrust(Trust) is non-passive, posts { choice: "trust" }, updates room, closes sheet, shows notice.
    st.open_overlay(crate::app_state::Overlay::Trust);
    st.trust_saving = Some(42);
    let trust_cmd = BackendCommand::SetTrust {
        id: 42,
        choice: pp_protocol::types::TrustChoice::Trust,
    };
    assert!(!trust_cmd.is_passive(), "SetTrust must be user-initiated");
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        trust_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    for ev in events.lock().unwrap().drain(..) {
        st.apply_backend_event(ev);
    }
    assert_eq!(st.overlay, None, "saving trust must close the Trust sheet");
    assert_eq!(st.trust_saving, None);
    assert!(st.app.rooms[&42].project_trust.as_ref().unwrap().1.trusted);
    let notice = st.app.notices.last().expect("trust notice");
    assert!(
        notice.message.contains("Trusted this project.")
            && notice.message.contains("deploy")
            && notice.message.contains("later new sessions"),
        "unexpected trust notice: {}",
        notice.message
    );

    // 3. SetTrust(TrustParent) posts { choice: "trust-parent" } and mentions the shortened parent folder.
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        3,
        bg_map.clone(),
        BackendCommand::SetTrust {
            id: 42,
            choice: pp_protocol::types::TrustChoice::TrustParent,
        },
        &emit,
        &emit_srv,
    )
    .await;
    for ev in events.lock().unwrap().drain(..) {
        st.apply_backend_event(ev);
    }
    let parent_notice = st.app.notices.last().expect("trust-parent notice");
    assert!(
        parent_notice
            .message
            .contains("Trusted ~/work and the folders in it."),
        "unexpected trust-parent notice: {}",
        parent_notice.message
    );

    // 4. SetTrust(Distrust) posts { choice: "distrust" } and shows the distrust notice.
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        4,
        bg_map.clone(),
        BackendCommand::SetTrust {
            id: 42,
            choice: pp_protocol::types::TrustChoice::Distrust,
        },
        &emit,
        &emit_srv,
    )
    .await;
    for ev in events.lock().unwrap().drain(..) {
        st.apply_backend_event(ev);
    }
    assert!(!st.app.rooms[&42].project_trust.as_ref().unwrap().1.trusted);
    assert_eq!(
        st.app.notices.last().map(|n| n.message.as_str()),
        Some(
            "Not trusted: project model defaults and its own skills stay off. /trust changes that."
        )
    );

    // 5. 409 error on SetTrust clears trust_saving and emits user-facing ActionError.
    st.trust_saving = Some(42);
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        5,
        bg_map,
        BackendCommand::SetTrust {
            id: 42,
            choice: pp_protocol::types::TrustChoice::Trust,
        },
        &emit,
        &emit_srv,
    )
    .await;
    let err_evs: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        err_evs
            .iter()
            .any(|e| matches!(e, BackendEvent::TrustUpdateFailed { conv_id: 42 })),
        "expected TrustUpdateFailed, got {err_evs:?}"
    );
    assert!(
        err_evs.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::ActionError(msg))
                if msg.contains("trust.json")
        )),
        "expected user-facing ActionError, got {err_evs:?}"
    );
    for ev in err_evs {
        st.apply_backend_event(ev);
    }
    assert_eq!(st.trust_saving, None);

    let reqs = seen_requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 5, "{reqs:?}");
    assert_eq!(reqs[0].0, "GET");
    assert_eq!(reqs[0].1, "/c/42/trust");
    assert_eq!(
        reqs[1],
        (
            "POST".into(),
            "/c/42/trust".into(),
            serde_json::json!({ "choice": "trust" })
        )
    );
    assert_eq!(
        reqs[2],
        (
            "POST".into(),
            "/c/42/trust".into(),
            serde_json::json!({ "choice": "trust-parent" })
        )
    );
    assert_eq!(
        reqs[3],
        (
            "POST".into(),
            "/c/42/trust".into(),
            serde_json::json!({ "choice": "distrust" })
        )
    );
    assert_eq!(
        reqs[4],
        (
            "POST".into(),
            "/c/42/trust".into(),
            serde_json::json!({ "choice": "trust" })
        )
    );

    server.abort();
}

// ── T-51 (X-119): a started `!` command keeps its pending row without the Running board ────

/// A mock server: `POST /c/101/shell` answers task 88; the Running board does not list session
/// 101 (`board_ok`), or the board read fails (404).
async fn t51_spawn_shell_server(board_ok: bool) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let (head, _body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("");
                let route = path.strip_prefix("/api").unwrap_or(path).to_string();
                let (status, json) = if method == "POST" && route == "/c/101/shell" {
                    ("200 OK", r#"{"taskId":88}"#)
                } else if board_ok && method == "GET" && route == "/running/board" {
                    (
                        "200 OK",
                        r#"{"now":1760000000000,"sessions":[],"schedules":[]}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), handle)
}

async fn t51_run_shell_events(board_ok: bool) -> Vec<BackendEvent> {
    let (base_url, server_task) = t51_spawn_shell_server(board_ok).await;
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
    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::App(AppAction::RunShell {
            id: 101,
            command: "cargo check".into(),
            context: true,
        }),
        &emit,
        &emit_srv,
    )
    .await;
    server_task.abort();
    events.lock().unwrap().clone()
}

fn t51_shell_window(evs: Vec<BackendEvent>) -> rune::Runtime<crate::app_state::DesktopState> {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = crate::app_state::DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.inspector = pp_state::InspectorTab::None;
    st.app.running_board = None;
    st.now_secs = 10.0;
    for ev in evs {
        st.apply_backend_event(ev);
    }
    let mut rt = rune::Runtime::new(
        st,
        crate::ui::render_root,
        (1280.0, 900.0),
        rune::Env::new(true, 1.0),
    );
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    rt
}

fn t51_has(rt: &rune::Runtime<crate::app_state::DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

#[tokio::test]
async fn t51_x119_pending_shell_row_shows_when_the_board_does_not_list_the_session() {
    let evs = t51_run_shell_events(true).await;
    let mut rt = t51_shell_window(evs);
    assert!(
        t51_has(&rt, "primary-sh-pend-88-stop"),
        "X-119: the started `!` command must show its pending row with Stop at once"
    );

    // The finished entry of the task ends the pending row.
    rt.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).expect("room 101");
        room.entries.insert(
            9_001,
            pp_protocol::types::ClientEntry::Shell {
                id: 9_001,
                command: "cargo check".into(),
                output: "Finished".into(),
                status: "done".into(),
                code: Some(0),
                truncated: Some(false),
                by: None,
                name: None,
                task_id: Some(88),
                context: None,
            },
        );
        room.order.push(9_001);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    for step in 0..4 {
        rt.frame(3.0 + step as f64 * 0.5);
    }
    assert!(
        !t51_has(&rt, "primary-sh-pend-88"),
        "X-119: the pending row ends when the finished `!` entry comes"
    );
}

#[tokio::test]
async fn t51_x119_pending_shell_row_shows_when_the_board_read_fails_and_expires() {
    let evs = t51_run_shell_events(false).await;
    let mut rt = t51_shell_window(evs);
    assert!(
        t51_has(&rt, "primary-sh-pend-88-stop"),
        "X-119: a failed board read must not hide the started `!` command"
    );

    // Past the server's limit for a command (11 minutes, web `PENDING_MS`), the row goes.
    rt.update(|st, _| st.now_secs = 10.0 + 11.0 * 60.0 + 1.0);
    for step in 0..4 {
        rt.frame(700.0 + step as f64 * 0.5);
    }
    assert!(
        !t51_has(&rt, "primary-sh-pend-88"),
        "X-119: a pending `!` row expires after 11 minutes"
    );
}

// ── B2-12b: Custom providers discover, create with models, edit PUT ──────────

#[tokio::test]
async fn b212b_p169_p170_p171_custom_providers_discover_create_and_edit() {
    use pp_protocol::types::{CustomModelInput, CustomProviderInput};

    let recorded: Arc<Mutex<Vec<(String, String, serde_json::Value)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let fail_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let recorded_srv = recorded.clone();
    let fail_srv = fail_next.clone();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let recorded = recorded_srv.clone();
            let fail_next = fail_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let parsed: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                recorded
                    .lock()
                    .unwrap()
                    .push((method.clone(), path.clone(), parsed.clone()));

                let should_fail = fail_next.swap(false, std::sync::atomic::Ordering::SeqCst);
                let (status, json) = if should_fail {
                    (
                        "400 Bad Request",
                        r#"{"error":"Endpoint refused the API key."}"#.to_string(),
                    )
                } else if method == "POST" && path.ends_with("/custom-providers/discover") {
                    (
                        "200 OK",
                        r#"{"models":[{"id":"qwen2.5-coder","contextWindow":32768},{"id":"llama3.3"},{"id":"deepseek-r1","contextWindow":65536}]}"#
                            .to_string(),
                    )
                } else if method == "POST" && path.ends_with("/custom-providers") {
                    (
                        "200 OK",
                        r#"{"id":"local-lab","name":"Local Lab","baseUrl":"http://gpu:8000/v1","key":"stored","models":[{"id":"deepseek-r1","contextWindow":65536},{"id":"qwen2.5-coder","contextWindow":32768}]}"#
                            .to_string(),
                    )
                } else if method == "PUT" && path.contains("/custom-providers/local-lab") {
                    (
                        "200 OK",
                        r#"{"id":"local-lab","name":"Local Lab 2","baseUrl":"http://gpu:8000/v1","key":"stored","models":[{"id":"llama3.3"}]}"#
                            .to_string(),
                    )
                } else if method == "GET" && path.ends_with("/custom-providers") {
                    (
                        "200 OK",
                        r#"[{"id":"local-lab","name":"Local Lab 2","baseUrl":"http://gpu:8000/v1","key":"stored","models":[{"id":"llama3.3"}]}]"#
                            .to_string(),
                    )
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#.to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) P-170: Discover returns 3 models in order.
    let discover_cmd = BackendCommand::DiscoverCustomModels {
        base_url: "http://gpu:8000/v1".into(),
        api_key: Some("sk-test".into()),
        saved_id: None,
    };
    assert!(!discover_cmd.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        discover_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    let evs1: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::CustomModelsDiscovered { models }
                if models.len() == 3
                    && models[0].id == "qwen2.5-coder"
                    && models[0].context_window == Some(32768)
                    && models[1].id == "llama3.3"
                    && models[1].context_window.is_none()
                    && models[2].id == "deepseek-r1"
                    && models[2].context_window == Some(65536)
        )),
        "P-170: discover must emit 3 models in order, got {evs1:?}"
    );

    // 2) P-169: Create sends the 2 chosen models in exact chosen order.
    let create_cmd = BackendCommand::CreateCustomProvider {
        input: CustomProviderInput {
            name: Some("Local Lab".into()),
            base_url: Some("http://gpu:8000/v1".into()),
            api_key: Some("sk-test".into()),
            no_key: false,
            models: Some(vec![
                CustomModelInput {
                    id: "deepseek-r1".into(),
                    context_window: Some(Some(65536)),
                    ..CustomModelInput::default()
                },
                CustomModelInput {
                    id: "qwen2.5-coder".into(),
                    context_window: Some(Some(32768)),
                    ..CustomModelInput::default()
                },
            ]),
        },
    };
    assert!(!create_cmd.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        create_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    let evs2: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs2.iter()
            .any(|e| matches!(e, BackendEvent::CustomProviderSaved { id } if id == "local-lab")),
        "P-169: create must emit CustomProviderSaved, got {evs2:?}"
    );
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::CustomProvidersLoaded(_))
        )),
        "P-169: create must reload custom providers, got {evs2:?}"
    );
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::Notice(n))
                if n.level == "info" && n.message == "Local Lab: 2 models saved." && n.link.is_none()
        )),
        "P-169: create must emit saved notice, got {evs2:?}"
    );

    // 3) P-171: Edit sends PUT /custom-providers/:id.
    let edit_cmd = BackendCommand::UpdateCustomProvider {
        id: "local-lab".into(),
        input: CustomProviderInput {
            name: Some("Local Lab 2".into()),
            base_url: Some("http://gpu:8000/v1".into()),
            api_key: None,
            no_key: false,
            models: Some(vec![CustomModelInput {
                id: "llama3.3".into(),
                ..CustomModelInput::default()
            }]),
        },
    };
    assert!(!edit_cmd.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        3,
        bg_map.clone(),
        edit_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    let evs3: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs3.iter()
            .any(|e| matches!(e, BackendEvent::CustomProviderSaved { id } if id == "local-lab")),
        "P-171: edit must emit CustomProviderSaved, got {evs3:?}"
    );

    // 4) Errors go through user_facing_error (not raw ProtocolError).
    fail_next.store(true, std::sync::atomic::Ordering::SeqCst);
    execute_command(
        client,
        Some("conn-1".into()),
        4,
        bg_map,
        BackendCommand::DiscoverCustomModels {
            base_url: "http://gpu:8000/v1".into(),
            api_key: Some("bad-key".into()),
            saved_id: None,
        },
        &emit,
        &emit_srv,
    )
    .await;
    let evs4: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs4.iter().any(|e| matches!(
            e,
            BackendEvent::CustomModelsDiscoverFailed { error }
                if error == "Endpoint refused the API key."
        )),
        "discover error must use user_facing_error, got {evs4:?}"
    );

    // Verify exact wire requests and chosen model ordering.
    let calls = recorded.lock().unwrap().clone();
    let discover_call = calls
        .iter()
        .find(|(m, p, _)| m == "POST" && p.ends_with("/custom-providers/discover"))
        .expect("discover POST call");
    assert_eq!(discover_call.2["baseUrl"], "http://gpu:8000/v1");
    assert_eq!(discover_call.2["apiKey"], "sk-test");

    let create_call = calls
        .iter()
        .find(|(m, p, _)| m == "POST" && p.ends_with("/custom-providers"))
        .expect("create POST call");
    let sent_models = create_call.2["models"]
        .as_array()
        .expect("create body must include models array");
    let sent_ids: Vec<&str> = sent_models
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(
        sent_ids,
        vec!["deepseek-r1", "qwen2.5-coder"],
        "P-169: create must send the 2 chosen models in exact chosen order"
    );

    let put_call = calls
        .iter()
        .find(|(m, p, _)| m == "PUT" && p.contains("/custom-providers/local-lab"))
        .expect("edit PUT call");
    assert_eq!(put_call.2["name"], "Local Lab 2");
    assert!(
        put_call.2.get("apiKey").is_none(),
        "P-171: empty key on edit omits apiKey to keep saved key"
    );
    let put_ids: Vec<&str> = put_call.2["models"]
        .as_array()
        .expect("PUT models")
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(put_ids, vec!["llama3.3"]);

    server.abort();
}

/// P-130 & P-132 (B2-23a): `SetGoal`, `ClearGoal`, `WatchPr`, and `UnwatchPr` call the real
/// conversation goal/watch endpoints, emit notices/acceptance events, and turn server errors into
/// `SlashCommandFailed` via `user_facing_error` so the composer restores the text.
#[tokio::test]
async fn b223a_p130_p132_goal_and_watch_worker_roundtrip() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().unwrap();

    let recorded: Arc<Mutex<Vec<(String, String, serde_json::Value)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let fail_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let recorded_srv = recorded.clone();
    let fail_srv = fail_next.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let recorded = recorded_srv.clone();
            let fail_next = fail_srv.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let parsed: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                recorded
                    .lock()
                    .unwrap()
                    .push((method.clone(), path.clone(), parsed.clone()));

                let should_fail = fail_next.swap(false, std::sync::atomic::Ordering::SeqCst);
                let (status, json) = if should_fail {
                    (
                        "409 Conflict",
                        r#"{"error":"Triggers are turned off in Extensions."}"#.to_string(),
                    )
                } else if method == "POST" && path.ends_with("/c/9/goal") {
                    ("200 OK", r#"{"ok":true}"#.to_string())
                } else if method == "POST" && path.ends_with("/c/9/watch") {
                    if parsed.get("stop") == Some(&serde_json::Value::Bool(true)) {
                        ("200 OK", r#"{"ok":true}"#.to_string())
                    } else if parsed.get("pr") == Some(&serde_json::Value::String("12".into())) {
                        ("200 OK", r#"{"number":12}"#.to_string())
                    } else {
                        ("200 OK", r#"{"number":77}"#.to_string())
                    }
                } else {
                    ("404 Not Found", r#"{"error":"Not found"}"#.to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) SetGoal
    let set_goal = BackendCommand::SetGoal {
        id: 9,
        command: "npm test".into(),
        request_id: Some("req-g1".into()),
    };
    assert!(!set_goal.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        set_goal,
        &emit,
        &emit_srv,
    )
    .await;
    let evs1: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::SlashCommandAccepted {
                conv_id: 9,
                request_id,
            } if request_id == "req-g1"
        )),
        "SetGoal must emit SlashCommandAccepted, got {evs1:?}"
    );
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::Notice(n))
                if n.level == "info"
                    && n.message.contains("npm test")
                    && n.link.is_none()
        )),
        "SetGoal must emit info notice, got {evs1:?}"
    );

    // 2) ClearGoal
    let clear_goal = BackendCommand::ClearGoal { id: 9 };
    assert!(!clear_goal.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        clear_goal,
        &emit,
        &emit_srv,
    )
    .await;
    let evs2: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        !evs2
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "ClearGoal must succeed without ActionError, got {evs2:?}"
    );

    // 3) WatchPr with explicit PR number
    let watch_12 = BackendCommand::WatchPr {
        id: 9,
        pr: Some("12".into()),
        request_id: Some("req-w1".into()),
    };
    assert!(!watch_12.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        3,
        bg_map.clone(),
        watch_12,
        &emit,
        &emit_srv,
    )
    .await;
    let evs3: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs3.iter().any(|e| matches!(
            e,
            BackendEvent::SlashCommandAccepted {
                conv_id: 9,
                request_id,
            } if request_id == "req-w1"
        )),
        "WatchPr must emit SlashCommandAccepted, got {evs3:?}"
    );
    assert!(
        evs3.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::Notice(n))
                if n.level == "info" && n.message.contains("PR #12") && n.link.is_none()
        )),
        "WatchPr must emit PR #12 notice, got {evs3:?}"
    );

    // 4) WatchPr from menu (no explicit PR, no composer request_id)
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        4,
        bg_map.clone(),
        BackendCommand::WatchPr {
            id: 9,
            pr: None,
            request_id: None,
        },
        &emit,
        &emit_srv,
    )
    .await;
    let evs4: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs4.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::Notice(n))
                if n.level == "info" && n.message.contains("PR #77") && n.link.is_none()
        )),
        "WatchPr(None) must emit PR #77 notice, got {evs4:?}"
    );

    // 5) UnwatchPr
    let unwatch = BackendCommand::UnwatchPr { id: 9 };
    assert!(!unwatch.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        5,
        bg_map.clone(),
        unwatch,
        &emit,
        &emit_srv,
    )
    .await;
    let evs5: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        !evs5
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "UnwatchPr must succeed without ActionError, got {evs5:?}"
    );

    // 6) Failure on composer slash command emits SlashCommandFailed (no duplicate ActionError)
    fail_next.store(true, std::sync::atomic::Ordering::SeqCst);
    execute_command(
        client,
        Some("conn-1".into()),
        6,
        bg_map,
        BackendCommand::WatchPr {
            id: 9,
            pr: Some("12".into()),
            request_id: Some("req-w2".into()),
        },
        &emit,
        &emit_srv,
    )
    .await;
    let evs6: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs6.iter().any(|e| matches!(
            e,
            BackendEvent::SlashCommandFailed {
                conv_id: 9,
                request_id,
                error,
            } if request_id == "req-w2" && error == "Triggers are turned off in Extensions."
        )),
        "WatchPr failure must emit SlashCommandFailed with user_facing_error, got {evs6:?}"
    );
    assert!(
        !evs6
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "composer SlashCommandFailed must not also push ActionError, got {evs6:?}"
    );

    // Verify wire bodies
    let calls = recorded.lock().unwrap().clone();
    assert_eq!(calls.len(), 6);
    assert!(calls[0].0 == "POST" && calls[0].1.ends_with("/c/9/goal"));
    assert_eq!(calls[0].2["command"], "npm test");
    assert!(calls[1].0 == "POST" && calls[1].1.ends_with("/c/9/goal"));
    assert_eq!(calls[1].2["clear"], true);
    assert!(calls[2].0 == "POST" && calls[2].1.ends_with("/c/9/watch"));
    assert_eq!(calls[2].2["pr"], "12");
    assert!(calls[3].0 == "POST" && calls[3].1.ends_with("/c/9/watch"));
    assert!(calls[3].2.get("pr").is_none() && calls[3].2.get("stop").is_none());
    assert!(calls[4].0 == "POST" && calls[4].1.ends_with("/c/9/watch"));
    assert_eq!(calls[4].2["stop"], true);

    server.abort();
}

/// X-134: every person-visible worker command error path goes through `user_facing_error` and
/// never leaks `http://` or raw `reqwest` text (`error sending request`).
#[tokio::test]
async fn t58_x134_worker_error_paths_omit_url_and_raw_reqwest_text() {
    use super::user_facing_error;
    use pp_protocol::ProtocolError;

    // InvalidUrl and HTML proxy Api errors must never expose raw URLs or HTML tags.
    let invalid_url_msg = user_facing_error(&ProtocolError::InvalidUrl(
        "http://127.0.0.2:9/bad: invalid port".into(),
    ));
    assert!(
        !invalid_url_msg.contains("http://") && !invalid_url_msg.contains("127.0.0.2"),
        "X-134: InvalidUrl leaked URL: {invalid_url_msg:?}"
    );

    let html_api_msg = user_facing_error(&ProtocolError::Api {
        status: 502,
        message: "<html><body>502 Bad Gateway</body></html>".into(),
    });
    assert!(
        !html_api_msg.contains("<html"),
        "X-134: HTML proxy body leaked tags: {html_api_msg:?}"
    );

    let (reserved, unreachable) = reserve_refused_loopback_url().await;
    let client = PocketClient::new(&unreachable, "test-token").expect("client");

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

    let commands: Vec<(&str, BackendCommand)> = vec![
        (
            "LoadAskSomeone",
            BackendCommand::LoadAskSomeone { conv_id: 7 },
        ),
        (
            "LoadBrowser",
            BackendCommand::App(AppAction::LoadBrowser(7)),
        ),
        (
            "LoadDesignArtifacts",
            BackendCommand::LoadDesignArtifacts { conv_id: 7 },
        ),
        (
            "LoadDesignDetail",
            BackendCommand::LoadDesignDetail {
                conv_id: 7,
                artifact_id: "card-1".into(),
            },
        ),
        (
            "RenderDesignPreview",
            BackendCommand::RenderDesignPreview {
                conv_id: 7,
                artifact_id: "card-1".into(),
                version: Some(1),
                viewport: "desktop".into(),
                tweaks: None,
                slide: None,
                cache_key: "design:7:card-1:1:desktop".into(),
            },
        ),
        (
            "LoadDesignSystem",
            BackendCommand::LoadDesignSystem {
                conv_id: 7,
                revision: None,
            },
        ),
        (
            "RunDesignCheck",
            BackendCommand::RunDesignCheck {
                conv_id: 7,
                artifact_id: "card-1".into(),
                version: Some(1),
                viewport: "desktop".into(),
                color_scheme: None,
            },
        ),
        ("LoadAgyRuns", BackendCommand::LoadAgyRuns { conv_id: 7 }),
        ("LoadUpdatesStatus", BackendCommand::LoadUpdatesStatus),
        ("CheckUpdates", BackendCommand::CheckUpdates),
        (
            "ApplyUpdates",
            BackendCommand::ApplyUpdates {
                confirm_warning: true,
                allow_busy: true,
            },
        ),
        ("LoadTrust", BackendCommand::LoadTrust { id: 7 }),
        (
            "SubmitWithAttachments",
            BackendCommand::SubmitWithAttachments {
                id: 7,
                text: "hello".into(),
                mode: pp_state::SendMode::Steer,
                attachments: Vec::new(),
                request_id: "req-1".into(),
                inline_files: false,
            },
        ),
        (
            "DiscoverCustomModels",
            BackendCommand::DiscoverCustomModels {
                base_url: "http://gpu:8000/v1".into(),
                api_key: None,
                saved_id: None,
            },
        ),
        (
            "OpenInWebApp",
            BackendCommand::OpenInWebApp {
                target: "/".into(),
                owner: true,
            },
        ),
    ];

    for (name, cmd) in commands {
        events.lock().unwrap().clear();
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            bg_map.clone(),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
        let emitted: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
        let error_texts: Vec<String> = emitted
            .iter()
            .filter_map(|ev| match ev {
                BackendEvent::AskSomeoneFailed { error, .. }
                | BackendEvent::BrowserLoadFailed { error, .. }
                | BackendEvent::DesignArtifactsFailed { error, .. }
                | BackendEvent::DesignDetailFailed { error, .. }
                | BackendEvent::DesignPreviewFailed { error, .. }
                | BackendEvent::DesignSystemFailed { error, .. }
                | BackendEvent::DesignCheckFailed { error, .. }
                | BackendEvent::UpdatesStatusFailed { error }
                | BackendEvent::UpdatesCheckFailed { error }
                | BackendEvent::UpdatesApplyFailed { error, .. }
                | BackendEvent::TrustLoadFailed { error, .. }
                | BackendEvent::SubmitFailed { error, .. }
                | BackendEvent::CustomModelsDiscoverFailed { error }
                | BackendEvent::CustomProviderSaveFailed { error }
                | BackendEvent::ScheduleSaveFailed { error, .. }
                | BackendEvent::ModelsRefreshFailed(error) => Some(error.clone()),
                BackendEvent::AgyRunsStatus {
                    error: Some(error), ..
                } => Some(error.clone()),
                BackendEvent::Server(ServerEvent::ActionError(error)) => Some(error.clone()),
                BackendEvent::Server(ServerEvent::Notice(n)) if n.level == "error" => {
                    Some(n.message.clone())
                }
                _ => None,
            })
            .collect();
        assert!(
            !error_texts.is_empty(),
            "X-134: {name} on unreachable server must emit a readable error, got {emitted:?}"
        );
        for msg in &error_texts {
            let lower = msg.to_ascii_lowercase();
            assert!(
                !lower.contains("http://")
                    && !lower.contains("error sending request")
                    && !lower.contains("for url"),
                "X-134: {name} leaked raw transport text: {msg:?}"
            );
        }
    }
    drop(reserved);
}

#[tokio::test]
async fn b227a_p173_edit_memory_posts_new_text_and_handles_errors() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::spawn::{Lane, lane_of};

    let cmd_check = BackendCommand::EditMemory {
        conv_id: 12,
        lesson_id: "les 1".into(),
        text: "Use cargo nextest".into(),
        pending_all: false,
    };
    assert!(!cmd_check.is_passive(), "EditMemory must be user-initiated");
    assert_eq!(
        lane_of(&cmd_check),
        Some(Lane::Conversation(12)),
        "EditMemory must run in its conversation lane"
    );

    let recorded: Arc<Mutex<Vec<(String, String, serde_json::Value)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let fail_next = Arc::new(AtomicBool::new(false));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().unwrap();

    let rec_srv = recorded.clone();
    let fail_srv = fail_next.clone();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let rec = rec_srv.clone();
            let fail = fail_srv.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut content_len: usize = 0;
                let mut header_end: Option<usize> = None;
                loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&chunk[..n]);
                    if header_end.is_none()
                        && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let hdr = String::from_utf8_lossy(&raw[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && raw.len() >= end + content_len
                    {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&raw);
                let first_line = text.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let body_str = header_end
                    .and_then(|e| std::str::from_utf8(&raw[e..raw.len().min(e + content_len)]).ok())
                    .unwrap_or("");
                let body_json: serde_json::Value =
                    serde_json::from_str(body_str).unwrap_or(serde_json::Value::Null);
                rec.lock()
                    .unwrap()
                    .push((method.clone(), path.clone(), body_json.clone()));

                let (status, resp_body) =
                    if method == "POST" && path.ends_with("/c/12/memory/les%201") {
                        if fail.swap(false, Ordering::SeqCst) {
                            (
                            "409 Conflict",
                            r#"{"error":"This lesson changed since you looked: check it again."}"#
                                .to_string(),
                        )
                        } else {
                            let new_text = body_json["text"].as_str().unwrap_or("");
                            (
                                "200 OK",
                                serde_json::json!({
                                    "id": "les 1",
                                    "text": new_text,
                                    "scope": "project",
                                    "byPi": false,
                                    "byName": "Owner",
                                    "pending": false
                                })
                                .to_string(),
                            )
                        }
                    } else if method == "GET" && path.ends_with("/c/12/memory") {
                        (
                            "200 OK",
                            serde_json::json!({
                                "project": { "name": "pi-pocket" },
                                "owner": true,
                                "canWrite": true,
                                "limits": {
                                    "project": 40,
                                    "everywhere": 30,
                                    "session": 20,
                                    "text": 300
                                },
                                "lessons": [{
                                    "id": "les 1",
                                    "text": "Use cargo nextest",
                                    "scope": "project",
                                    "byPi": false,
                                    "byName": "Owner",
                                    "pending": false
                                }]
                            })
                            .to_string(),
                        )
                    } else {
                        ("404 Not Found", r#"{"error":"Not found"}"#.to_string())
                    };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) Successful edit POSTs the new text, emits MemoryEdited, and refreshes MemoryLoaded.
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        cmd_check,
        &emit,
        &emit_srv,
    )
    .await;

    let evs1: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::MemoryEdited { conv_id: 12, lesson }
                if lesson.id == "les 1" && lesson.text == "Use cargo nextest"
        )),
        "P-173: edit must emit MemoryEdited with the updated lesson, got {evs1:?}"
    );
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::MemoryLoaded {
                conversation_id: 12,
                view,
            }) if view.project.as_ref().map(|p| p.name.as_str()) == Some("pi-pocket")
                && view.limits.as_ref().and_then(|l| l.project) == Some(40)
                && view.limits.as_ref().and_then(|l| l.everywhere) == Some(30)
                && view.limits.as_ref().and_then(|l| l.session) == Some(20)
                && view.limits.as_ref().and_then(|l| l.text) == Some(300)
        )),
        "P-173 / X-11: refresh after edit must emit MemoryLoaded with project and per-scope limits, got {evs1:?}"
    );

    let calls = recorded.lock().unwrap().clone();
    let post_call = calls
        .iter()
        .find(|(m, p, _)| m == "POST" && p.ends_with("/c/12/memory/les%201"))
        .expect("POST edit_memory call");
    assert_eq!(
        post_call.2,
        serde_json::json!({ "text": "Use cargo nextest" })
    );

    // 2) Server refusal emits user-facing MemoryEditFailed and ActionError.
    fail_next.store(true, Ordering::SeqCst);
    execute_command(
        client,
        Some("conn-1".into()),
        2,
        bg_map,
        BackendCommand::EditMemory {
            conv_id: 12,
            lesson_id: "les 1".into(),
            text: "Stale text".into(),
            pending_all: false,
        },
        &emit,
        &emit_srv,
    )
    .await;

    let evs2: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::MemoryEditFailed {
                conv_id: 12,
                lesson_id,
                error,
            } if lesson_id == "les 1"
                && error == "This lesson changed since you looked: check it again."
        )),
        "P-173: edit failure must emit MemoryEditFailed with user_facing_error, got {evs2:?}"
    );
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::ActionError(msg))
                if msg == "This lesson changed since you looked: check it again."
        )),
        "P-173: edit failure must emit user-facing ActionError, got {evs2:?}"
    );

    server.abort();
}

#[tokio::test]
async fn b212e_p172_set_person_budget_save_clear_and_error() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let recorded: Arc<Mutex<Vec<(String, String, serde_json::Value)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let fail_next = Arc::new(AtomicBool::new(false));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock spend server");
    let addr = listener.local_addr().unwrap();

    let rec_srv = recorded.clone();
    let fail_srv = fail_next.clone();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let rec = rec_srv.clone();
            let fail = fail_srv.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let header = String::from_utf8_lossy(&raw[..pos]);
                        let content_len: usize = header
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        if raw.len() >= pos + 4 + content_len {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&raw);
                let (head, body_str) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let first = head.lines().next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let parsed: serde_json::Value =
                    serde_json::from_str(body_str.trim()).unwrap_or(serde_json::Value::Null);
                rec.lock().unwrap().push((method, path, parsed.clone()));

                let (status, resp_body) = if fail.swap(false, Ordering::SeqCst) {
                    (
                        "400 Bad Request",
                        r#"{"error":"The owner has no spend limit"}"#.to_string(),
                    )
                } else {
                    let budget_json = parsed
                        .get("budget")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    let person_budget_field = if budget_json.is_null() {
                        String::new()
                    } else {
                        format!(r#","budget":{budget_json}"#)
                    };
                    (
                        "200 OK",
                        format!(
                            r#"{{"total":0.77,"sessions":[{{"id":1,"title":"Lead","spent":0.59,"budget":5.0}},{{"id":2,"title":"Linked","spent":0.0}}],"teams":[{{"lead":1,"spent":0.59,"members":[{{"id":1,"title":"Lead","spent":0.59}},{{"id":2,"title":"Linked","spent":0.0}}]}}],"people":[{{"id":"u-alex","name":"Alex Rivera","spent":0.12{person_budget_field}}}]}}"#
                        ),
                    )
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) Save posts { person, budget } and updates SpendSummary (including teams)
    let save_cmd = BackendCommand::SetPersonBudget {
        person: "u-alex".into(),
        budget: Some(15.5),
    };
    assert!(!save_cmd.is_passive());
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        save_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    let evs1: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::SpendLoaded(summary))
                if summary.teams.len() == 1
                    && summary.teams[0].lead == 1
                    && summary.teams[0].members.len() == 2
                    && summary.people.len() == 1
                    && summary.people[0].budget == Some(15.5)
        )),
        "Save must emit SpendLoaded with updated person budget and decoded teams, got {evs1:?}"
    );
    assert!(
        evs1.iter()
            .any(|e| matches!(e, BackendEvent::SpendBudgetSaved)),
        "Save must emit SpendBudgetSaved, got {evs1:?}"
    );

    // 2) Clear posts { person, budget: null }
    let clear_cmd = BackendCommand::SetPersonBudget {
        person: "u-alex".into(),
        budget: None,
    };
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        clear_cmd,
        &emit,
        &emit_srv,
    )
    .await;
    let evs2: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::SpendLoaded(summary))
                if summary.people.len() == 1 && summary.people[0].budget.is_none()
        )),
        "Clear must emit SpendLoaded with person budget cleared, got {evs2:?}"
    );
    assert!(
        evs2.iter()
            .any(|e| matches!(e, BackendEvent::SpendBudgetSaved)),
        "Clear must emit SpendBudgetSaved, got {evs2:?}"
    );

    // 3) Error goes through user_facing_error
    fail_next.store(true, Ordering::SeqCst);
    execute_command(
        client,
        Some("conn-1".into()),
        3,
        bg_map,
        BackendCommand::SetPersonBudget {
            person: "u-owner".into(),
            budget: Some(10.0),
        },
        &emit,
        &emit_srv,
    )
    .await;
    let evs3: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs3.iter().any(|e| matches!(
            e,
            BackendEvent::SpendBudgetFailed { error } if error == "The owner has no spend limit"
        )),
        "Error must emit SpendBudgetFailed via user_facing_error, got {evs3:?}"
    );
    assert!(
        evs3.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::ActionError(msg))
                if msg == "The owner has no spend limit"
        )),
        "Error must emit ActionError via user_facing_error, got {evs3:?}"
    );

    let calls = recorded.lock().unwrap().clone();
    assert_eq!(calls.len(), 3);
    assert!(calls[0].0 == "POST" && calls[0].1.ends_with("/spend"));
    assert_eq!(calls[0].2["person"], "u-alex");
    assert_eq!(calls[0].2["budget"], 15.5);
    assert!(calls[1].0 == "POST" && calls[1].1.ends_with("/spend"));
    assert_eq!(calls[1].2["person"], "u-alex");
    assert!(calls[1].2["budget"].is_null());
    assert!(calls[2].0 == "POST" && calls[2].1.ends_with("/spend"));
    assert_eq!(calls[2].2["person"], "u-owner");

    server.abort();
}

// ── T-38: worker and demo cleanup (X-64, X-198) ──────────────────────────────

/// X-64: `ForkSession` and `ResendEntry` do not post `/api/switch` and must not bump
/// the worker loop's `switch_seq` counter; only real `SwitchSession` commands bump it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t38_x64_fork_does_not_bump_switch_seq() {
    use tokio::sync::Notify;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock worker server");
    let addr = listener.local_addr().unwrap();
    let posted = Arc::new(Mutex::new(Vec::<(u64, Option<u64>)>::new()));
    let switch_notify = Arc::new(Notify::new());
    let posted_srv = posted.clone();
    let notify_srv = switch_notify.clone();

    let server = tokio::spawn(async move {
        let mut sse_hold = Vec::new();
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let posted_srv = posted_srv.clone();
            let notify_srv = notify_srv.clone();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break 0;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            if header_end == 0 {
                continue;
            }
            let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let first_line = head.lines().next().unwrap_or("");
            let path = first_line.split_whitespace().nth(1).unwrap_or("");
            let route = path.split('?').next().unwrap_or("");

            if route.ends_with("/events") {
                let sse = concat!(
                    "HTTP/1.1 200 OK\r\n",
                    "Content-Type: text/event-stream\r\n",
                    "Cache-Control: no-cache\r\n",
                    "Connection: keep-alive\r\n\r\n",
                    "event: hello\n",
                    "data: {\"connection\":\"conn-t38\",\"user\":{\"id\":\"u1\",\"name\":\"Owner\",\"role\":\"owner\"},\"users\":[],\"models\":[],\"guard\":{},\"server\":{\"version\":\"1.0.0\",\"build\":\"t38\"}}\n\n"
                );
                let _ = stream.write_all(sse.as_bytes()).await;
                let _ = stream.flush().await;
                sse_hold.push(stream);
                continue;
            }

            let content_len: usize = head
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_len {
                let n = stream.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            let body = String::from_utf8_lossy(&buf[header_end..]);

            let resp_body = if route.ends_with("/switch") {
                let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let seq = v.get("seq").and_then(|n| n.as_u64()).unwrap_or(0);
                let conv = v.get("c").and_then(|n| n.as_u64());
                posted_srv.lock().unwrap().push((seq, conv));
                notify_srv.notify_waiters();
                "{}"
            } else if route.ends_with("/c/10/fork") {
                r#"{"id":30}"#
            } else if route.ends_with("/c/30/resend") {
                r#"{"id":31}"#
            } else {
                "{}"
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });

    let ui = rune::App::new(rune::AppSpec::without_init(
        "t38",
        (100.0, 100.0),
        crate::ui::render_root,
    ))
    .handle();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();

    super::spawn_backend_worker(
        super::LaunchConfig {
            url: Some(format!("http://{addr}")),
            token: Some("test-token".into()),
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: None,
        },
        "tab-t38".into(),
        ui,
        ev_tx,
        cmd_rx,
    );

    let wait_event = |pred: fn(&BackendEvent) -> bool, label: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for {label}");
            let ev = ev_rx
                .recv_timeout(rem)
                .unwrap_or_else(|e| panic!("channel closed waiting for {label}: {e}"));
            if pred(&ev) {
                return;
            }
        }
    };

    let wait_switches = |want: usize| {
        let posted = posted.clone();
        let notify = switch_notify.clone();
        async move {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                loop {
                    let notified = notify.notified();
                    if posted.lock().unwrap().len() >= want {
                        return;
                    }
                    notified.await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {want} /api/switch posts"));
        }
    };

    wait_event(
        |ev| matches!(ev, BackendEvent::Server(ServerEvent::Hello(_))),
        "Hello",
    );

    cmd_tx
        .send(BackendCommand::App(AppAction::SwitchSession(Some(10))))
        .unwrap();
    wait_switches(1).await;

    cmd_tx
        .send(BackendCommand::ForkSession {
            id: 10,
            entry_id: Some(3),
            worktree: false,
        })
        .unwrap();
    wait_event(
        |ev| matches!(ev, BackendEvent::SwitchedToNewSession(30)),
        "SwitchedToNewSession(30)",
    );

    cmd_tx
        .send(BackendCommand::App(AppAction::SwitchSession(Some(30))))
        .unwrap();
    wait_switches(2).await;

    cmd_tx
        .send(BackendCommand::ResendEntry {
            id: 30,
            entry_id: 5,
            text: Some("again".into()),
            model: None,
            worktree: false,
        })
        .unwrap();
    wait_event(
        |ev| matches!(ev, BackendEvent::SwitchedToNewSession(31)),
        "SwitchedToNewSession(31)",
    );

    cmd_tx
        .send(BackendCommand::App(AppAction::SwitchSession(Some(31))))
        .unwrap();
    wait_switches(3).await;

    let got = posted.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![(1, Some(10)), (2, Some(30)), (3, Some(31))],
        "X-64: ForkSession and ResendEntry must not bump switch_seq"
    );

    drop(cmd_tx);
    server.abort();
}

/// X-198: a server id refused by SEC-10 (`build_url` empty / `.` / `..` path segment) has its
/// own user-facing message instead of "Invalid server address".
#[tokio::test]
async fn t38_x198_refused_id_has_own_message() {
    use super::user_facing_error;

    const EXPECTED: &str = "This item has a name that the app cannot use.";

    let client = PocketClient::new("http://127.0.0.1:9", "tok").unwrap();

    let refused_errs = [
        client
            .respond_approval_with_values("a/../../restart", true, None)
            .await
            .unwrap_err(),
        client.gallery_uninstall("..").await.unwrap_err(),
        client.gallery_uninstall(".").await.unwrap_err(),
        client.gallery_uninstall("").await.unwrap_err(),
    ];

    for err in &refused_errs {
        assert!(
            matches!(err, pp_protocol::ProtocolError::InvalidPathSegment(_)),
            "X-198: expected InvalidPathSegment, got {err:?}"
        );
        let msg = user_facing_error(err);
        assert_eq!(msg, EXPECTED, "X-198: wrong user message for {err:?}");
        assert_ne!(msg, pp_state::INVALID_SERVER_ADDRESS);
    }

    // Genuine bad server URLs keep "Invalid server address".
    let bad_url_err = PocketClient::new("ftp://example.com", "tok").unwrap_err();
    assert_eq!(
        user_facing_error(&bad_url_err),
        pp_state::INVALID_SERVER_ADDRESS
    );

    // End-to-end through `execute_command`: ActionError shows the dedicated message.
    let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
        let events = events.clone();
        Arc::new(move |ev| events.lock().unwrap().push(ev))
    };
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };
    execute_command(
        client,
        Some("conn-1".into()),
        1,
        Arc::new(Mutex::new(HashMap::new())),
        BackendCommand::RespondApprovalWithValues {
            id: "a/../../restart".into(),
            allow: true,
            values: None,
        },
        &emit,
        &emit_srv,
    )
    .await;

    let evs = events.lock().unwrap();
    assert!(
        evs.iter().any(|ev| matches!(
            ev,
            BackendEvent::Server(ServerEvent::ActionError(msg)) if msg == EXPECTED
        )),
        "X-198: ActionError must show dedicated message, got {evs:?}"
    );
}

#[tokio::test]
async fn t103_x234_refused_loopback_port_blocks_parallel_reuse() {
    use pp_protocol::ProtocolError;

    let (reserved, url) = reserve_refused_loopback_url().await;
    let addr: std::net::SocketAddr = url
        .strip_prefix("http://")
        .expect("http:// loopback url")
        .parse()
        .expect("loopback socket address");
    // The guard of the reservation, as strong as each system allows (CIFIX-3).
    assert!(
        REFUSED_PORTS.contains(&addr.port()),
        "X-234: the reserved port must lie outside every ephemeral range"
    );
    let plain = tokio::net::TcpSocket::new_v4().unwrap();
    assert_eq!(
        plain
            .bind(addr)
            .expect_err("X-234: reserved refused port must not be reusable by parallel tests")
            .kind(),
        std::io::ErrorKind::AddrInUse,
    );
    // A listener sets `SO_REUSEADDR` on Unix (not on Windows). macOS lets it bind over a connected
    // socket; Linux and Windows do not.
    if !cfg!(target_os = "macos") {
        assert_eq!(
            tokio::net::TcpListener::bind(addr)
                .await
                .expect_err("X-234: reserved refused port must not be reusable by a listener")
                .kind(),
            std::io::ErrorKind::AddrInUse,
        );
    }

    let client = PocketClient::new(&url, "test-token").expect("client");
    let err = client
        .abort(77)
        .await
        .expect_err("reserved non-listening loopback port must refuse connections");
    assert!(
        matches!(err, ProtocolError::Http(ref e) if e.is_connect()),
        "expected HTTP connect error, got {err:?}"
    );
    drop(reserved);
}

#[tokio::test]
async fn subscription_usage_worker_load_refresh_and_error_events() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let fail_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fail_srv = fail_next.clone();

    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let fail = fail_srv.load(std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if fail {
                    ("503 Service Unavailable", r#"{"error":"upstream down"}"#)
                } else if first_line.starts_with("GET /api/usage ") {
                    (
                        "200 OK",
                        r#"{"at":1797500000000,"providers":[{"id":"anthropic","name":"Anthropic","kind":"subscription","status":"no-data","refreshable":true,"windows":[]}]}"#,
                    )
                } else if first_line.starts_with("POST /api/usage/refresh ") {
                    (
                        "200 OK",
                        r#"{"at":1797500002000,"providers":[{"id":"anthropic","name":"Anthropic","kind":"subscription","status":"reported","asOf":1797500002000,"refreshable":true,"windows":[{"id":"5h","tag":"5h","label":"5-hour window","left":59,"resetAt":1797518000000,"state":"ok"}]}],"refreshed":["anthropic"],"cooldownMs":30000,"failed":[]}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"error":"not found"}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) LoadUsage emits UsageSnapshotLoaded + UsageLoaded
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        BackendCommand::App(AppAction::LoadUsage),
        &emit,
        &emit_srv,
    )
    .await;
    let evs1: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(snap))
                if snap.providers.len() == 1 && snap.providers[0].refreshable == Some(true)
        )),
        "LoadUsage must emit UsageSnapshotLoaded, got {evs1:?}"
    );
    assert!(
        evs1.iter().any(|e| matches!(e, BackendEvent::UsageLoaded)),
        "LoadUsage must emit UsageLoaded, got {evs1:?}"
    );

    // 2) RefreshUsage(None) emits UsageSnapshotLoaded + UsageRefreshed with cooldownMs
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        BackendCommand::App(AppAction::RefreshUsage(None)),
        &emit,
        &emit_srv,
    )
    .await;
    let evs2: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(snap))
                if snap.providers[0].windows.len() == 1
        )),
        "RefreshUsage must emit UsageSnapshotLoaded, got {evs2:?}"
    );
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::UsageRefreshed(res)
                if res.refreshed == vec!["anthropic"] && res.cooldown_ms == 30_000 && res.failed.is_empty()
        )),
        "RefreshUsage must emit UsageRefreshed with outcome fields, got {evs2:?}"
    );

    // 3) RefreshUsage HTTP failure emits UsageRefreshFailed
    fail_next.store(true, std::sync::atomic::Ordering::SeqCst);
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        3,
        bg_map.clone(),
        BackendCommand::App(AppAction::RefreshUsage(None)),
        &emit,
        &emit_srv,
    )
    .await;
    let evs3: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs3.iter()
            .any(|e| matches!(e, BackendEvent::UsageRefreshFailed { .. })),
        "Failed RefreshUsage must emit UsageRefreshFailed, got {evs3:?}"
    );

    let _ = server.await;
}

#[tokio::test]
async fn pocket_models_worker_local_classifier_and_hush_roundtrip() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let fail_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fail_srv = fail_next.clone();

    let server = tokio::spawn(async move {
        for _ in 0..6 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let fail = fail_srv.load(std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if fail {
                    (
                        "503 Service Unavailable",
                        r#"{"error":"Pulse Nano download temporarily unavailable."}"#,
                    )
                } else if first_line.starts_with("GET /api/classifier/local ") {
                    (
                        "200 OK",
                        r#"{"spec":"local/pulse-nano","available":false,"runtimeAvailable":true,"state":"missing","detail":"Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand)."}"#,
                    )
                } else if first_line.starts_with("POST /api/classifier/local/setup ") {
                    (
                        "200 OK",
                        r#"{"spec":"local/pulse-nano","available":false,"runtimeAvailable":true,"state":"downloading","detail":"Downloading backbone.int8.onnx (118.4 MB, 1/5)…"}"#,
                    )
                } else if first_line.starts_with("DELETE /api/classifier/local ") {
                    (
                        "200 OK",
                        r#"{"spec":"local/pulse-nano","available":false,"runtimeAvailable":true,"state":"missing","detail":"Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand)."}"#,
                    )
                } else if first_line.starts_with("POST /api/x/hush/setup ") {
                    (
                        "200 OK",
                        r#"{"state":"installing","detail":"Downloading the model: 31 of 74 MB…","model":"moonshine-base-int8","sizeMb":74,"latestVersion":"0.3.1","tier":"lite","tiers":[]}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"error":"not found"}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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

    // 1) LoadLocalClassifier -> LocalClassifierLoaded (missing)
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        1,
        bg_map.clone(),
        BackendCommand::LoadLocalClassifier,
        &emit,
        &emit_srv,
    )
    .await;
    let evs1: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs1.iter().any(|e| matches!(
            e,
            BackendEvent::LocalClassifierLoaded(s)
                if s.spec == "local/pulse-nano" && s.state == "missing" && s.runtime_available
        )),
        "LoadLocalClassifier must emit LocalClassifierLoaded, got {evs1:?}"
    );

    // 2) SetupLocalClassifier -> LocalClassifierLoaded (downloading with server step detail)
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        2,
        bg_map.clone(),
        BackendCommand::SetupLocalClassifier,
        &emit,
        &emit_srv,
    )
    .await;
    let evs2: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            BackendEvent::LocalClassifierLoaded(s)
                if s.state == "downloading" && s.detail.contains("backbone.int8.onnx")
        )),
        "SetupLocalClassifier must emit LocalClassifierLoaded downloading, got {evs2:?}"
    );

    // 3) RemoveLocalClassifier -> LocalClassifierLoaded (missing)
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        3,
        bg_map.clone(),
        BackendCommand::RemoveLocalClassifier,
        &emit,
        &emit_srv,
    )
    .await;
    let evs3: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs3.iter().any(|e| matches!(
            e,
            BackendEvent::LocalClassifierLoaded(s) if s.state == "missing"
        )),
        "RemoveLocalClassifier must emit LocalClassifierLoaded missing, got {evs3:?}"
    );

    // 4) HushSetup -> HushStatusLoaded with real "31 of 74 MB" progress detail
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        4,
        bg_map.clone(),
        BackendCommand::HushSetup,
        &emit,
        &emit_srv,
    )
    .await;
    let evs4: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs4.iter().any(|e| matches!(
            e,
            BackendEvent::HushStatusLoaded(s)
                if s.model.state == "installing" && s.model.detail.contains("31 of 74 MB")
        )),
        "HushSetup must emit HushStatusLoaded installing, got {evs4:?}"
    );

    // 5) Passive LoadLocalClassifier failure emits LocalClassifierFailed without ActionError
    fail_next.store(true, std::sync::atomic::Ordering::SeqCst);
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        5,
        bg_map.clone(),
        BackendCommand::LoadLocalClassifier,
        &emit,
        &emit_srv,
    )
    .await;
    let evs5: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs5.iter().any(|e| matches!(
            e,
            BackendEvent::LocalClassifierFailed { error }
                if error.contains("Pulse Nano download temporarily unavailable.")
                    && !error.contains("http://")
        )),
        "Failed LoadLocalClassifier must emit readable LocalClassifierFailed, got {evs5:?}"
    );
    assert!(
        !evs5
            .iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "Passive LoadLocalClassifier must not emit ActionError toast, got {evs5:?}"
    );

    // 6) Active SetupLocalClassifier failure emits LocalClassifierFailed + ActionError
    execute_command(
        client.clone(),
        Some("conn-1".into()),
        6,
        bg_map.clone(),
        BackendCommand::SetupLocalClassifier,
        &emit,
        &emit_srv,
    )
    .await;
    let evs6: Vec<BackendEvent> = events.lock().unwrap().drain(..).collect();
    assert!(
        evs6.iter()
            .any(|e| matches!(e, BackendEvent::LocalClassifierFailed { .. })),
        "Failed SetupLocalClassifier must emit LocalClassifierFailed, got {evs6:?}"
    );
    assert!(
        evs6.iter()
            .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
        "Active SetupLocalClassifier failure must also emit ActionError, got {evs6:?}"
    );

    let _ = server.await;
}
