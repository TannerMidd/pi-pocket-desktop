use std::sync::Arc;
use std::time::Duration;

use pp_protocol::{BrowserFramePoll, ConversationId, PocketClient, ServerEvent};
use pp_state::AppAction;
use tokio::sync::watch;
use tracing::warn;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `panels` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::App(AppAction::LoadBrowser(id)) => {
            match client.get_browser_state(id).await {
                Ok(state) => {
                    emit_srv(ServerEvent::BrowserStateLoaded {
                        conversation_id: id,
                        state,
                    });
                    if let Ok(entries) = client.get_browser_console(id).await {
                        emit_srv(ServerEvent::BrowserConsoleLoaded {
                            conversation_id: id,
                            entries,
                        });
                    }
                    if let Ok(servers) = client.get_browser_servers(id).await {
                        emit_srv(ServerEvent::BrowserServersLoaded {
                            conversation_id: id,
                            servers,
                        });
                    }
                }
                Err(err) => {
                    warn!("LoadBrowser failed for {id}: {err}");
                    emit(BackendEvent::BrowserLoadFailed {
                        conv_id: id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::FetchFileImage { conv_id, path } => {
            let key = format!("file:{conv_id}:{path}");
            match client.fetch_session_file_bytes(conv_id, &path).await {
                Ok(bytes) => {
                    emit(BackendEvent::ImageBytesReady { key, bytes });
                }
                Err(err) => {
                    warn!("FetchFileImage failed for {key}: {err}");
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }
        BackendCommand::FetchReplyImage { conv_id, path } => {
            // A reply can have many images, each up to 25 MB: not all in memory at the same time.
            static ROOM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
            let _turn = ROOM.acquire().await;
            let key = crate::app_state::reply_image_key(conv_id, &path);
            match client.fetch_session_file_bytes(conv_id, &path).await {
                Ok(bytes) => emit(BackendEvent::ImageBytesReady { key, bytes }),
                Err(err) => {
                    warn!("The image {key} did not come: {err}");
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }
        BackendCommand::DownloadSessionFile {
            conv_id,
            path,
            dest,
        } => {
            client
                .download_session_file_to_path(conv_id, &path, &dest)
                .await?;
            emit(BackendEvent::FileDownloaded {
                dest,
                server_origin: super::server_origin_of(client.base_url()),
            });
        }
        BackendCommand::RevealSessionPath { conv_id, path } => {
            client.reveal_path(conv_id, &path).await?;
        }
        BackendCommand::SendBrowserInput { conv_id, events } => {
            client.send_browser_input(conv_id, &events).await?;
        }
        other => unreachable!("cmd_panels got a command of another area: {other:?}"),
    }
    Ok(())
}

/// The order numbers of the three connection subscriptions: PiP, peeks, and the subagents board
/// (TR-05).
///
/// Each command runs in its own task, so an "on" can reach the server after a later "off". The
/// server drops a request whose `seq` is not above the last one that it took. The worker loop
/// takes the number here, in the order of the commands, before it starts the task.
#[derive(Debug, Default)]
pub(super) struct SubscriptionSeqs {
    pip: u64,
    peeks: u64,
    subagents: u64,
}

impl SubscriptionSeqs {
    /// The next order number of the kind of `cmd`, or `None` when `cmd` is no subscription.
    pub(super) fn next(&mut self, cmd: &BackendCommand) -> Option<u64> {
        let counter = match cmd {
            BackendCommand::App(AppAction::TogglePip(_)) => &mut self.pip,
            BackendCommand::App(AppAction::SubscribePeeks(_)) => &mut self.peeks,
            BackendCommand::SubscribeSubagents { .. } => &mut self.subagents,
            _ => return None,
        };
        *counter += 1;
        Some(*counter)
    }
}

/// Turns the live subagents board of the open connection on or off, with order number `seq`.
///
/// With no open connection it sends nothing: the next `hello` subscribes again (TR-04).
pub(super) async fn subscribe_subagents(
    client: &PocketClient,
    conn_id: Option<&str>,
    on: bool,
    seq: u64,
) -> Result<(), pp_protocol::ProtocolError> {
    if let Some(connection) = conn_id {
        client.subscribe_subagents(connection, on, seq).await?;
    }
    Ok(())
}

/// Polls live browser JPEG frames for `conv_id` until `sd_rx` turns `true`.
pub(super) fn spawn_browser_frames(
    client: PocketClient,
    conv_id: ConversationId,
    mut sd_rx: watch::Receiver<bool>,
    emit_frames: Arc<dyn Fn(BackendEvent) + Send + Sync>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut seq: u64 = 0;
        let mut backoff_ms: u64 = 400;
        loop {
            if *sd_rx.borrow() {
                break;
            }
            let fetch_res = tokio::select! {
                _ = sd_rx.changed() => break,
                res = client.fetch_browser_frame(conv_id, seq) => res,
            };
            match fetch_res {
                Ok(BrowserFramePoll::Frame(f)) => {
                    seq = f.seq;
                    backoff_ms = 400;
                    emit_frames(BackendEvent::BrowserFrame {
                        conv_id,
                        seq: f.seq,
                        width: f.width,
                        height: f.height,
                        jpeg: f.jpeg,
                    });
                }
                Ok(BrowserFramePoll::NoChange { closed: true }) => {
                    backoff_ms = 400;
                    tokio::select! {
                        _ = sd_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
                    }
                }
                Ok(BrowserFramePoll::NoChange { closed: false }) => {
                    backoff_ms = 400;
                    tokio::select! {
                        _ = sd_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                    }
                }
                Err(_) => {
                    let wait = Duration::from_millis(backoff_ms);
                    backoff_ms = (backoff_ms * 2).min(5000);
                    tokio::select! {
                        _ = sd_rx.changed() => break,
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::worker::{BackendCommand, BackendEvent};

    #[tokio::test]
    async fn b335b_p204_p205_worker_executes_download_and_reveal() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local mock server");
        let addr = listener.local_addr().expect("local addr");
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_srv = seen.clone();

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.expect("read");
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("").to_string();
                seen_srv.lock().unwrap().push(first_line.clone());

                if first_line.starts_with("GET ") {
                    let body = b"saved file payload\n";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    sock.write_all(resp.as_bytes()).await.expect("write hdr");
                    sock.write_all(body).await.expect("write body");
                } else {
                    let body = b"{\"ok\":true}";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    sock.write_all(resp.as_bytes()).await.expect("write hdr");
                    sock.write_all(body).await.expect("write body");
                }
            }
        });

        let client = pp_protocol::PocketClient::new(format!("http://{addr}"), "test-token")
            .expect("client");
        let bg = Arc::new(Mutex::new(HashMap::new()));
        let backend_events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events: Arc<Mutex<Vec<pp_protocol::ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let backend_cb = backend_events.clone();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            backend_cb.lock().unwrap().push(ev);
        });
        let events_cb = events.clone();
        let emit_srv: Arc<dyn Fn(pp_protocol::ServerEvent) + Send + Sync> = Arc::new(move |ev| {
            events_cb.lock().unwrap().push(ev);
        });

        let unique = std::process::id();
        let dest = std::env::temp_dir().join(format!("ppd-b335b-download-{unique}.txt"));
        let _ = std::fs::remove_file(&dest);

        crate::worker::dispatch::execute_command(
            client.clone(),
            None,
            0,
            bg.clone(),
            BackendCommand::DownloadSessionFile {
                conv_id: 7,
                path: "src/hello.txt".into(),
                dest: dest.clone(),
            },
            &emit,
            &emit_srv,
        )
        .await;

        let written = std::fs::read(&dest).expect("downloaded file must exist");
        assert_eq!(written, b"saved file payload\n");
        let _ = std::fs::remove_file(&dest);
        assert!(
            backend_events.lock().unwrap().iter().any(|ev| matches!(
                ev,
                BackendEvent::FileDownloaded {
                    dest: saved,
                    server_origin: Some(_),
                } if saved == &dest
            )),
            "DownloadSessionFile must emit BackendEvent::FileDownloaded with dest and origin"
        );

        crate::worker::dispatch::execute_command(
            client,
            None,
            0,
            bg,
            BackendCommand::RevealSessionPath {
                conv_id: 7,
                path: "src/lib.rs".into(),
            },
            &emit,
            &emit_srv,
        )
        .await;

        server.await.expect("mock server done");
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(
            reqs[0].starts_with("GET ") && reqs[0].contains("c/7/download"),
            "DownloadSessionFile must call download_session_file (the image route refuses text): {:?}",
            reqs[0]
        );
        assert!(
            reqs[1].starts_with("POST ") && reqs[1].contains("c/7/") && reqs[1].contains("reveal"),
            "RevealSessionPath must call reveal_path: {:?}",
            reqs[1]
        );
    }

    #[tokio::test]
    async fn t119_x263_download_streams_and_cleans_partial_on_error() {
        let dir = std::env::temp_dir().join(format!(
            "ppd-t119-x263-panels-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let dest = dir.join("big.bin");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let addr = listener.local_addr().expect("local addr");
        let drop_midstream = Arc::new(tokio::sync::Notify::new());
        let drop_srv = drop_midstream.clone();

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 65536\r\nConnection: close\r\n\r\n";
                sock.write_all(head.as_bytes()).await.expect("write head");
                let first_half = vec![b'A'; 32768];
                sock.write_all(&first_half).await.expect("write first half");
                sock.flush().await.expect("flush first half");
                drop_srv.notified().await;
                drop(sock);
            }
        });

        let client = pp_protocol::PocketClient::new(format!("http://{addr}"), "test-token")
            .expect("client");
        let bg = Arc::new(Mutex::new(HashMap::new()));
        let backend_events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let srv_events: Arc<Mutex<Vec<pp_protocol::ServerEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let backend_cb = backend_events.clone();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            backend_cb.lock().unwrap().push(ev);
        });
        let srv_cb = srv_events.clone();
        let emit_srv: Arc<dyn Fn(pp_protocol::ServerEvent) + Send + Sync> = Arc::new(move |ev| {
            srv_cb.lock().unwrap().push(ev);
        });

        // 1. Mid-stream disconnect: must have streamed to a temp file in `dir`, then cleaned it up.
        let dl_task = tokio::spawn({
            let client = client.clone();
            let bg = bg.clone();
            let dest = dest.clone();
            let emit = emit.clone();
            let emit_srv = emit_srv.clone();
            async move {
                crate::worker::dispatch::execute_command(
                    client,
                    None,
                    0,
                    bg,
                    BackendCommand::DownloadSessionFile {
                        conv_id: 7,
                        path: "exports/big.bin".into(),
                        dest,
                    },
                    &emit,
                    &emit_srv,
                )
                .await;
            }
        });

        // CIFIX-4: the size comes from `fs::metadata`, which opens the file. On Windows,
        // `DirEntry::metadata` gives the size from the directory listing (`FindNextFileW`), and
        // NTFS updates that size only when the writer closes the file: it stays 0 while the
        // download writes. The name is the temp-file pattern of `stream_response_to_file`.
        let is_streaming_temp = |path: &std::path::Path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".pp-download-") && name.ends_with(".part"))
                && std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0)
        };
        let mut saw_temp_file = false;
        for _ in 0..500 {
            if dl_task.is_finished() {
                break;
            }
            let entries: Vec<_> = std::fs::read_dir(&dir)
                .expect("read dir")
                .filter_map(Result::ok)
                .collect();
            if entries.iter().any(|entry| is_streaming_temp(&entry.path())) {
                assert!(
                    !dest.exists(),
                    "final destination must not exist before the stream finishes"
                );
                saw_temp_file = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        drop_midstream.notify_one();
        dl_task.await.expect("download task done");

        let leftover: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir after error")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        assert!(
            saw_temp_file,
            "X-263: DownloadSessionFile must stream chunks to a temp file in the destination folder"
        );
        assert!(
            leftover.is_empty(),
            "X-263: failed download must leave no partial or temp file, found {leftover:?}"
        );
        assert!(
            backend_events.lock().unwrap().is_empty(),
            "failed download must not emit FileDownloaded"
        );
        assert!(
            srv_events
                .lock()
                .unwrap()
                .iter()
                .any(|ev| matches!(ev, pp_protocol::ServerEvent::ActionError(_))),
            "failed download must emit ActionError"
        );

        // 2. Existing destination file must remain intact if a replacement download fails mid-stream.
        std::fs::write(&dest, b"original-content").expect("seed existing dest");
        let dl_task = tokio::spawn({
            let client = client.clone();
            let bg = bg.clone();
            let dest = dest.clone();
            let emit = emit.clone();
            let emit_srv = emit_srv.clone();
            async move {
                crate::worker::dispatch::execute_command(
                    client,
                    None,
                    0,
                    bg,
                    BackendCommand::DownloadSessionFile {
                        conv_id: 7,
                        path: "exports/big.bin".into(),
                        dest,
                    },
                    &emit,
                    &emit_srv,
                )
                .await;
            }
        });
        for _ in 0..150 {
            if dl_task.is_finished() {
                break;
            }
            let has_temp = std::fs::read_dir(&dir)
                .expect("read dir")
                .filter_map(Result::ok)
                .any(|e| e.path() != dest && e.metadata().is_ok_and(|m| m.len() > 0));
            if has_temp {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        drop_midstream.notify_one();
        dl_task.await.expect("second download task done");
        server.await.expect("mock server done");

        assert_eq!(
            std::fs::read(&dest).expect("existing dest preserved"),
            b"original-content"
        );
        let remaining: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        assert_eq!(remaining, vec![dest]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
