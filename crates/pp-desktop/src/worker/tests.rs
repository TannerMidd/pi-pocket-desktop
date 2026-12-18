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

    let sub_seq = Arc::new(AtomicU64::new(0));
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
            "tab-1".into(),
            1,
            sub_seq.clone(),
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
    assert!(captured.iter().any(|e| matches!(
        e,
        BackendEvent::ContextPageFailed { conv_id: 77 }
    )));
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
        "tab-1".into(),
        1,
        sub_seq,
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
