use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use pp_state::{AppAction, ConnectionStatus, InspectorTab};
use rune::Runtime;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedReceiver;

use super::{press_link, run_app, t100_drain_cmds, t100_reply_state_with_cmds};
use crate::app_state::DesktopState;
use crate::text_flow::check::rect_of;
use crate::worker::{BackendCommand, BackendEvent, dispatch::execute_command};

const REMOTE: &str = "https://linux.example.test";
const LOCAL: &str = "http://127.0.0.1:8787";

fn click(
    server: &str,
    message: &str,
    link: &str,
    path: &str,
) -> (Runtime<DesktopState>, UnboundedReceiver<BackendCommand>) {
    let (mut st, rx) = t100_reply_state_with_cmds(message);
    st.app.server_url = server.into();
    st.app.connection = ConnectionStatus::Connected { url: server.into() };
    let room = st.app.rooms.get_mut(&101).unwrap();
    room.agent.cwd = "/srv/project".into();
    room.header.cwd = room.agent.cwd.clone();
    room.selected_file_view = None;
    room.selected_file_path = None;
    room.files.clear();
    room.artifacts.clear();
    let mut rt = run_app(st, (1280.0, 800.0));
    press_link(&mut rt, link);
    rt.frame(2.0);
    assert_eq!(rt.state.app.inspector, InspectorTab::Files);
    assert_eq!(
        rt.state.app.rooms[&101].selected_file_path.as_deref(),
        Some(path)
    );
    assert!(rt.take_url_requests().is_empty());
    (rt, rx)
}

fn next_request(rx: &mut UnboundedReceiver<BackendCommand>) -> BackendCommand {
    t100_drain_cmds(rx)
        .into_iter()
        .find(|cmd| {
            matches!(
                cmd,
                BackendCommand::App(AppAction::ViewFile { id: 101, .. })
            )
        })
        .expect("file click must ask the connected server for the session file")
}

// The connection is mocked on loopback. Use the real worker and protocol client, not a local file.
#[tokio::main(flavor = "current_thread")]
async fn answer(cmd: BackendCommand, path: &str, status: &str, body: &str) -> BackendEvent {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let client = PocketClient::new(&url, "test-token").unwrap();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let request = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        stream.write_all(response.as_bytes()).await.unwrap();
        line
    });
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| tx.send(ev).unwrap());
    let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit = emit.clone();
        Arc::new(move |sev| emit(BackendEvent::Server(sev)))
    };
    execute_command(client, None, 0, Default::default(), cmd, &emit, &emit_srv).await;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("path", path)
        .finish();
    assert_eq!(
        request.await.unwrap(),
        format!("GET /api/c/101/view?{query} HTTP/1.1\r\n")
    );
    rx.try_recv().expect("worker file result")
}

fn deliver(rt: &mut Runtime<DesktopState>, ev: BackendEvent) {
    rt.update(|st, _| st.apply_backend_event(ev));
    for step in 5..9 {
        rt.frame(f64::from(step) * 0.5);
    }
}

#[test]
fn file_links_render_the_server_text_and_target_line() {
    for (server, md, link, path) in [
        (
            REMOTE,
            "[source](./src/lib.rs:2)",
            "./src/lib.rs:2",
            "./src/lib.rs",
        ),
        (
            REMOTE,
            "`/srv/project/src/lib.rs:2-3`",
            "pocket-file:/srv/project/src/lib.rs:2-3",
            "/srv/project/src/lib.rs",
        ),
        (
            LOCAL,
            "Read src/lib.rs:2.",
            "pocket-file:src/lib.rs:2",
            "src/lib.rs",
        ),
    ] {
        let (mut rt, mut rx) = click(server, md, link, path);
        let mut files: Vec<_> = (0..100).map(|i| format!("module-{i}.rs")).collect();
        files.push("src/lib.rs".into());
        deliver(
            &mut rt,
            BackendEvent::Server(ServerEvent::FilesLoaded {
                conversation_id: 101,
                files,
            }),
        );
        let ev = answer(
            next_request(&mut rx),
            path,
            "200 OK",
            r#"{"path":"/srv/project/src/lib.rs","display":"src/lib.rs","kind":"text","size":18,"text":"first\nserver text\n"}"#,
        );
        deliver(&mut rt, ev);
        let scroll = rect_of(&rt, "file-viewer-scroll");
        let source = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some("server text"))
            .expect("server text in preview");
        assert!(
            source.rect[1] >= scroll[1] && source.rect[1] + source.rect[3] <= scroll[1] + scroll[3],
            "source {:?} not visible in {scroll:?}",
            source.rect
        );
        let room = &rt.state.app.rooms[&101];
        assert_eq!(room.selected_file_line, Some(2));
        assert_eq!(room.selected_file_path.as_deref(), Some("src/lib.rs"));
        assert!(rt.find("files-file-src/lib.rs").is_some());
    }
}

#[test]
fn file_links_show_loading_then_a_server_error_in_the_inspector() {
    let (mut rt, mut rx) = click(
        REMOTE,
        "`missing.rs`",
        "pocket-file:missing.rs",
        "missing.rs",
    );
    let loading = rt.find("file-viewer-loading").is_some();
    let ev = answer(
        next_request(&mut rx),
        "missing.rs",
        "404 Not Found",
        r#"{"error":"missing.rs is not there."}"#,
    );
    deliver(&mut rt, ev);
    assert!(
        rt.elements().iter().any(|e| !e.exiting
            && e.key.as_deref() == Some("file-viewer-error")
            && e.text
                .as_deref()
                .is_some_and(|msg| msg.contains("missing.rs is not there."))),
        "missing file left a blank inspector"
    );
    assert!(loading, "no feedback while the server reads the file");
    press_link(&mut rt, "file-viewer-retry");
    assert!(rt.find("file-viewer-loading").is_some());
    let retry = answer(
        next_request(&mut rx),
        "missing.rs",
        "200 OK",
        r#"{"path":"/srv/project/missing.rs","display":"missing.rs","kind":"text","size":5,"text":"found"}"#,
    );
    deliver(&mut rt, retry);
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("found"))
    );
    assert!(rt.find("file-viewer-error").is_none());
}

#[test]
fn file_links_ignore_late_answers_after_another_click() {
    let (mut rt, mut rx) = click(
        REMOTE,
        "`one.rs` or `two.rs`",
        "pocket-file:one.rs",
        "one.rs",
    );
    let first = next_request(&mut rx);
    press_link(&mut rt, "pocket-file:two.rs");
    let second = next_request(&mut rx);
    let stale = answer(first, "one.rs", "404 Not Found", r#"{"error":"old error"}"#);
    deliver(&mut rt, stale);
    assert!(rt.find("file-viewer-loading").is_some());
    assert!(rt.find("file-viewer-error").is_none());
    let new = answer(
        second,
        "two.rs",
        "200 OK",
        r#"{"path":"/srv/project/two.rs","display":"two.rs","kind":"text","size":3,"text":"new"}"#,
    );
    deliver(&mut rt, new);
    assert_eq!(
        rt.state.app.rooms[&101].selected_file_path.as_deref(),
        Some("two.rs")
    );
}
