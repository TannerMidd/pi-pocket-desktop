use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pp_protocol::discovery::{discover_local_server, spawn_local_desktop_server};
use pp_protocol::sse::run_sse_loop;
use pp_protocol::{PocketClient, ServerEvent};
use tokio::sync::watch;

/// Real end-to-end integration test against `/mnt/games/Development/pi-pocket` (Node + Pi Durable).
/// Run with: `cargo test -p pp-protocol --test live_server -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_pi_pocket_server_e2e() {
    let repo_dir = PathBuf::from("/mnt/games/Development/pi-pocket");
    assert!(
        repo_dir.join("bin/pi-pocket.js").exists(),
        "expected Pi Pocket repo at {}",
        repo_dir.display()
    );

    let data_dir = PathBuf::from(format!("/tmp/pp-live-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    std::fs::create_dir_all(&data_dir).expect("create temp data dir");

    let port = 18791u16;
    let mut child = spawn_local_desktop_server(&repo_dir, Some(&data_dir), Some(port))
        .expect("spawn pi-pocket --desktop");

    // Wait for server boot & config.json discovery
    let mut discovered = None;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Some(d) = discover_local_server(Some(&data_dir))
            && let Ok(c) = PocketClient::new(&d.url, &d.token)
            && c.probe_info().await.is_ok()
        {
            discovered = Some(d);
            break;
        }
    }

    let found = discovered.expect("timed out waiting for live Pi Pocket server");
    println!("Discovered live server: {} (pid={:?})", found.url, found.pid);

    let client = PocketClient::new(&found.url, &found.token).expect("build PocketClient");

    let info = client.probe_info().await.expect("GET /api/pocket/info");
    assert_eq!(info.name, "pi-pocket");
    println!("GET /api/pocket/info => {:?}", info);

    let me = client.me().await.expect("GET /api/me");
    println!(
        "GET /api/me => user={} role={} models={} version={:?}",
        me.user.name,
        me.user.role,
        me.models.len(),
        me.server.pocket_version
    );

    let created_id = client
        .create_session(Some("/mnt/games/Development/pi-pocket-rune"), Some("Live Rune E2E"), false)
        .await
        .expect("POST /api/sessions");
    println!("POST /api/sessions => id={created_id}");

    let sessions = client.sessions().await.expect("GET /api/sessions");
    assert!(sessions.iter().any(|s| s.id == created_id));
    println!("GET /api/sessions => {} sessions", sessions.len());

    let files = client.list_files(created_id).await.expect("GET /api/c/:id/files");
    println!("GET /api/c/{created_id}/files => {} files", files.files.len());

    let changes = client.get_changes(created_id).await.expect("GET /api/c/:id/changes");
    println!("GET /api/c/{created_id}/changes => {} changed files", changes.files.len());

    // Stream live SSE events and switch into the newly created session
    let (sd_tx, sd_rx) = watch::channel(false);
    let conn_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let saw_sessions = Arc::new(Mutex::new(false));
    let saw_view = Arc::new(Mutex::new(false));

    let sse_client = client.clone();
    let conn_id_cb = conn_id.clone();
    let saw_sessions_cb = saw_sessions.clone();
    let saw_view_cb = saw_view.clone();

    let sse_task = tokio::spawn(async move {
        run_sse_loop(
            sse_client,
            "rust-live-e2e".to_string(),
            None,
            sd_rx,
            move |ev| match ev {
                ServerEvent::Hello(h) => {
                    println!("SSE hello => connection={}", h.connection);
                    *conn_id_cb.lock().unwrap() = Some(h.connection);
                }
                ServerEvent::Sessions(list) => {
                    println!("SSE sessions => count={}", list.len());
                    *saw_sessions_cb.lock().unwrap() = true;
                }
                ServerEvent::View(v) => {
                    println!(
                        "SSE view => conv={} title={:?} entries={} full={}",
                        v.conversation.id,
                        v.conversation.title,
                        v.entries.len(),
                        v.full
                    );
                    if v.conversation.id == created_id {
                        *saw_view_cb.lock().unwrap() = true;
                    }
                }
                _ => {}
            },
        )
        .await;
    });

    // Wait for hello connection ID
    let mut cid = None;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Some(c) = conn_id.lock().unwrap().clone() {
            cid = Some(c);
            break;
        }
    }
    let cid = cid.expect("did not receive SSE hello");

    client
        .switch_conversation(&cid, Some(created_id), 1)
        .await
        .expect("POST /api/switch");

    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if *saw_view.lock().unwrap() {
            break;
        }
    }

    assert!(*saw_sessions.lock().unwrap(), "expected SSE sessions event");
    assert!(*saw_view.lock().unwrap(), "expected SSE view event for created session");

    // Clean teardown
    let _ = sd_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(3), sse_task).await;
    let _ = child.kill().await;
    let _ = std::fs::remove_dir_all(&data_dir);
    println!("LIVE E2E PASSED 100%!");
}
