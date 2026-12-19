use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pp_protocol::sse::run_sse_loop;
use pp_protocol::{
    DEFAULT_LOCAL_URL, PocketClient, ServerEvent, read_owner_token, read_running_server,
};
use tokio::sync::watch;

/// The seeded throwaway server of `PP_CONTRACT_DATA_DIR` (never the real `~/.pi-pocket`, never the
/// default address).
fn throwaway_client() -> PocketClient {
    let Some(dir) = std::env::var_os("PP_CONTRACT_DATA_DIR") else {
        panic!(
            "PP_CONTRACT_DATA_DIR is not set. Run scripts/contract/live.sh, or point it at the data folder of a \
             seeded throwaway server (a `pi-pocket` data folder that is not your real `~/.pi-pocket`)."
        );
    };
    let dir = std::fs::canonicalize(PathBuf::from(&dir)).expect("PP_CONTRACT_DATA_DIR");
    if let Some(home) = dirs::home_dir() {
        let real =
            std::fs::canonicalize(home.join(".pi-pocket")).unwrap_or(home.join(".pi-pocket"));
        assert!(
            dir != real,
            "refusing the real Pi Pocket data folder {}",
            real.display()
        );
    }
    let running = read_running_server(&dir).expect("no running server in PP_CONTRACT_DATA_DIR");
    let url = running.url.expect("launcher-running.json has no url");
    assert!(
        url.trim_end_matches('/') != DEFAULT_LOCAL_URL.trim_end_matches('/'),
        "refusing the default server address {url}"
    );
    let token = read_owner_token(&dir).expect("owner token");
    PocketClient::new(&url, &token).expect("build PocketClient")
}

/// End-to-end flow against a seeded throwaway Pi Pocket server: REST calls, then the SSE stream
/// switched into a new session. Run with `scripts/contract/live.sh` (it runs this test too), or:
/// `PP_CONTRACT_DATA_DIR=<data folder> cargo test -p pp-protocol --test live_server -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "needs a seeded throwaway server: run scripts/contract/live.sh"]
async fn live_pi_pocket_server_e2e() {
    let client = throwaway_client();

    let info = client.probe_info().await.expect("GET /api/pocket/info");
    assert_eq!(info.name, "pi-pocket");
    println!("GET /api/pocket/info => {info:?}");

    let me = client.me().await.expect("GET /api/me");
    println!(
        "GET /api/me => user={} role={} models={} version={:?}",
        me.user.name,
        me.user.role,
        me.models.len(),
        me.server.pocket_version
    );

    let created_id = client
        .create_session(None, Some("Live Rune E2E"), false)
        .await
        .expect("POST /api/sessions");
    println!("POST /api/sessions => id={created_id}");

    let sessions = client.sessions().await.expect("GET /api/sessions");
    assert!(sessions.iter().any(|s| s.id == created_id));
    println!("GET /api/sessions => {} sessions", sessions.len());

    let files = client
        .list_files(created_id)
        .await
        .expect("GET /api/c/:id/files");
    println!(
        "GET /api/c/{created_id}/files => {} files",
        files.files.len()
    );

    let changes = client
        .get_changes(created_id)
        .await
        .expect("GET /api/c/:id/changes");
    println!(
        "GET /api/c/{created_id}/changes => {} changed files",
        changes.files.len()
    );

    // Stream live SSE events and switch into the newly created session.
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
    assert!(
        *saw_view.lock().unwrap(),
        "expected SSE view event for created session"
    );

    let _ = sd_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(3), sse_task).await;
    println!("LIVE E2E PASSED");
}
