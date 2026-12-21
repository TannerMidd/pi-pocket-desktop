use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{Duration, timeout},
};

const ID: &str = "0123456789abcdef";

async fn accept(listener: &TcpListener, route: &str) -> (TcpStream, Value) {
    let (mut conn, _) = listener.accept().await.unwrap();
    let mut bytes = Vec::new();
    loop {
        let mut buf = [0; 4096];
        let n = conn.read(&mut buf).await.unwrap();
        assert!(n > 0);
        bytes.extend(&buf[..n]);
        let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = std::str::from_utf8(&bytes[..pos]).unwrap();
        assert!(
            head.starts_with(route),
            "expected {route}, got {}",
            head.lines().next().unwrap()
        );
        assert!(head.to_ascii_lowercase().contains("x-pocket: 1"));
        let len = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .map_or(0, |(_, v)| v.trim().parse::<usize>().unwrap());
        if bytes.len() >= pos + 4 + len {
            let body = serde_json::from_slice(&bytes[pos + 4..pos + 4 + len]).unwrap_or_default();
            return (conn, body);
        }
    }
}

async fn reply(mut socket: TcpStream, status: &str, value: Value) {
    let body = value.to_string();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.unwrap();
}

fn frame(seq: u64, rev: &str) -> Value {
    json!({"revision":rev,"seq":seq,"renderKey":"rnd:1","scroll":{"x":0,"y":0},
        "frame":{"mime":"image/png","encoding":"base64","bytes":68,
        "width":1,"height":1,"cssWidth":1,"cssHeight":1,
        "data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII="}})
}

async fn server(listener: TcpListener, stale: bool) {
    let base = TEST_SESSIONS;
    let (conn, body) = accept(&listener, &format!("POST {base} ")).await;
    assert_eq!(body["capabilities"], "edit");
    let mut first = frame(0, "art:1");
    first["sessionId"] = json!(ID);
    first["capabilities"] = json!("edit");
    first["artifact"] = json!({"id":"card","version":1});
    reply(conn, "200 OK", first).await;
    let (mut stream, _) = accept(&listener, &format!("GET {base}/{ID}/events?since=0 ")).await;
    let event = json!({"type":"follow-up","text":"Inspect this","seq":1,"revision":"art:1","renderKey":"rnd:1","sessionId":ID,"at":100});
    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nid: 1\nevent: follow-up\ndata: {event}\n\n").as_bytes()).await.unwrap();
    let commands = format!("POST {base}/{ID}/commands ");
    let (conn, body) = accept(&listener, &commands).await;
    assert_eq!(body["type"], "input");
    assert_eq!(body["events"][0]["kind"], "click");
    assert_eq!(body["expectedRevision"], "art:1");
    reply(conn, "200 OK", frame(2, "art:1:r1")).await;
    if stale {
        let (conn, body) = accept(&listener, &commands).await;
        assert_eq!(body["type"], "edit-text");
        assert_eq!(body["expectedRevision"], "art:1:r1");
        reply(conn, "409 Conflict", json!({"error":"stale revision"})).await;
    }
    let (conn, _) = accept(&listener, &format!("DELETE {base}/{ID} ")).await;
    reply(conn, "200 OK", json!({"closed":true})).await;
}

#[tokio::test]
async fn live_bridges_follow_up_advances_revision_and_deletes_on_drop_or_stale_command() {
    for stale in [false, true] {
        timeout(Duration::from_secs(6), exercise_session(stale))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_quick_switch_drains_creates_and_cancels_in_flight_commands_before_reuse() {
    timeout(Duration::from_secs(6), exercise_switch())
        .await
        .unwrap();
}

async fn exercise_switch() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = PocketClient::new(
        format!("http://{}", listener.local_addr().unwrap()),
        "test-token",
    )
    .unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let emit: Notify = Arc::new(move |event| {
        if let BackendEvent::DesignLive { serial, update, .. } = event {
            tx.send((serial, *update)).unwrap();
        }
    });
    let base = TEST_SESSIONS;
    let gate = LiveGate::default();
    let launch = |serial, present| {
        let (owner, lease) = gate.lease();
        let request = DesignRenderRequest {
            id: Some("card".into()),
            version: Some(1),
            ..Default::default()
        };
        tokio::spawn(start(
            client.clone(),
            emit.clone(),
            12,
            serial,
            request,
            present,
            lease,
        ));
        owner
    };
    let mut first = frame(0, "art:1");
    first["sessionId"] = json!(ID);
    first["capabilities"] = json!("edit");
    first["artifact"] = json!({"id":"card","version":1});
    let owner = launch(1, false);
    let (pending, _) = accept(&listener, &format!("POST {base} ")).await;
    drop(owner);
    let present = launch(2, true);
    reply(pending, "200 OK", first.clone()).await;
    let (delete, _) = accept(&listener, &format!("DELETE {base}/{ID} ")).await;
    assert!(gate.0.try_lock().is_err());
    reply(delete, "200 OK", json!({"closed":true})).await;
    let (create, request) = accept(&listener, &format!("POST {base} ")).await;
    assert_eq!(request["capabilities"], "present");
    first["capabilities"] = json!("present");
    reply(create, "200 OK", first).await;
    let (mut stream, _) = accept(&listener, &format!("GET {base}/{ID}/events?since=0 ")).await;
    stream
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
    assert!(matches!(
        rx.recv().await,
        Some((1, DesignLiveUpdate::Closed(None)))
    ));
    let Some((
        2,
        DesignLiveUpdate::Frame {
            input: Some(input), ..
        },
    )) = rx.recv().await
    else {
        panic!("missing Present frame")
    };
    input
        .send((3, json!({"type":"slide","index":2})))
        .await
        .unwrap();
    let (_unanswered, _) = accept(&listener, &format!("POST {base}/{ID}/commands ")).await;
    drop(present);
    let (delete, _) = accept(&listener, &format!("DELETE {base}/{ID} ")).await;
    reply(delete, "200 OK", json!({"closed":true})).await;
    assert!(matches!(
        rx.recv().await,
        Some((2, DesignLiveUpdate::Closed(None)))
    ));
    assert!(gate.0.lock().await.is_none());
}

async fn exercise_session(stale: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = PocketClient::new(
        format!("http://{}", listener.local_addr().unwrap()),
        "test-token",
    )
    .unwrap();
    let task = tokio::spawn(server(listener, stale));
    let request = DesignRenderRequest {
        id: Some("card".into()),
        version: Some(1),
        ..Default::default()
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let emit: Notify = Arc::new(move |event| {
        if let BackendEvent::DesignLive {
            conv_id: 12,
            serial: 22,
            update,
        } = event
        {
            tx.send(*update).unwrap();
        }
    });
    let (_owner, lease) = LiveGate::default().lease();
    start(client, emit, 12, 22, request, false, lease).await;
    let DesignLiveUpdate::Frame {
        input: Some(input),
        seq: 0,
        ..
    } = rx.recv().await.unwrap()
    else {
        panic!("missing initial frame")
    };
    assert!(
        matches!(rx.recv().await,Some(DesignLiveUpdate::FollowUp(text)) if text=="Inspect this")
    );
    input
        .send((
            11,
            json!({"type":"input","event":{"kind":"click","x":0,"y":0}}),
        ))
        .await
        .unwrap();
    assert!(matches!(
        rx.recv().await,
        Some(DesignLiveUpdate::Frame {
            seq: 2,
            request_id: 11,
            input: None,
            ..
        })
    ));
    if stale {
        input
            .send((12, json!({"type":"edit-text","text":"New","selector":"h1"})))
            .await
            .unwrap();
    } else {
        drop(input);
    }
    let DesignLiveUpdate::Closed(error) = rx.recv().await.unwrap() else {
        panic!("missing Close")
    };
    assert_eq!(error.is_some(), stale);
    task.await.unwrap();
}
