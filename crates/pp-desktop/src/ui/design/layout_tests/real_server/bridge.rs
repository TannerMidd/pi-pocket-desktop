use super::*;
use futures_util::StreamExt;
use pp_protocol::{DesignRenderRequest, DesignSessionStream};

async fn drain_to_read(stream: &mut DesignSessionStream) {
    let mut last = 0;
    let mut frame = false;
    loop {
        let event = timeout(Duration::from_secs(5), stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(event.seq > last);
        last = event.seq;
        frame |= event.kind == "frame";
        assert_ne!(event.kind, "follow-up");
        if event.kind == "state" && event.payload["op"] == "get" {
            assert!(frame);
            return;
        }
    }
}

pub(super) async fn check(client: &PocketClient, room: u64) {
    let request = DesignRenderRequest {
        id: Some("guard".into()),
        version: Some(1),
        viewport: "844x390".into(),
        scale: 1.,
        color_scheme: "light".into(),
        ..Default::default()
    };
    let first = client
        .create_design_session(room, &request, false)
        .await
        .unwrap();
    let id = &first.session_id;
    assert_eq!(first.seq, 0);
    assert!(
        first
            .snapshot
            .text_blocks
            .iter()
            .any(|b| b.text == "Loaded")
    );
    assert!(
        client
            .poll_design_session(room, id, Some(0))
            .await
            .unwrap()
            .is_none()
    );
    let mut events = client
        .stream_design_session(room, id, Some(0))
        .await
        .unwrap();
    let tweak = client
        .command_design_session(
            room,
            id,
            &json!({"type":"tweak-set","values":{"check":true}}),
            &first.snapshot.revision,
        )
        .await
        .unwrap();
    let poll = client
        .poll_design_session(room, id, None)
        .await
        .unwrap()
        .unwrap();
    assert!(
        poll.snapshot
            .text_blocks
            .iter()
            .any(|b| b.text == "Save denied")
    );
    let click = json!({"kind":"click","x":70,"y":30});
    let clicked = client
        .command_design_session(
            room,
            id,
            &json!({"type":"input","events":[click,{"kind":"insertText","text":"before"}]}),
            &tweak.snapshot.revision,
        )
        .await
        .unwrap();
    let get = json!({"op":"state-get","schema":"v1"});
    assert!(client.bridge_design_session(room, id, &get).await.unwrap()["state"].is_null());
    drain_to_read(&mut events).await;
    let mut replay = client
        .stream_design_session(room, id, Some(0))
        .await
        .unwrap();
    drain_to_read(&mut replay).await;
    drop(replay);
    drop(events);
    eprintln!("Boot seq 0, frame 204, blocked tweak save, ordered live/replay SSE");

    // A failed navigation must preserve the page's JavaScript state, not just its last PNG.
    let bad = json!({"type":"goto","page":"next.html","selector":"#missing"});
    let missing = client
        .command_design_session(room, id, &bad, &clicked.snapshot.revision)
        .await;
    assert!(matches!(
        missing,
        Err(ProtocolError::Api { status: 404, .. })
    ));
    let clicked = client
        .command_design_session(
            room,
            id,
            &json!({"type":"input","events":[{"kind":"insertText","text":"after"},click]}),
            &clicked.snapshot.revision,
        )
        .await
        .unwrap();
    let poll = client
        .poll_design_session(room, id, None)
        .await
        .unwrap()
        .unwrap();
    assert!(
        poll.snapshot
            .text_blocks
            .iter()
            .any(|b| b.text == "Count 2 beforeafter")
    );
    client
        .command_design_session(
            room,
            id,
            &json!({"type":"goto","page":"next.html"}),
            &clicked.snapshot.revision,
        )
        .await
        .unwrap();
    let poll = client
        .poll_design_session(room, id, None)
        .await
        .unwrap()
        .unwrap();
    assert!(
        poll.snapshot
            .text_blocks
            .iter()
            .any(|b| b.text == "No gesture")
    );
    eprintln!(
        "Failed goto preserved JS, text and focus; next page could not use the earlier click"
    );

    // Use the regular artifact route and the Design bridge against the same per-artifact budget.
    let web = reqwest::Client::new();
    let save = || {
        web.post(format!(
            "{}/api/c/{room}/artifact-state/guard",
            client.base_url().trim_end_matches('/')
        ))
        .bearer_auth(client.token())
        .header("X-Pocket", "1")
        .json(&json!({"schema":"v1","state":{"step":1}}))
    };
    assert_eq!(save().send().await.unwrap().status(), 200);
    for step in 2..=21 {
        let saved = client
            .bridge_design_session(
                room,
                id,
                &json!({"op":"state-set","schema":"v1","state":{"step":step}}),
            )
            .await;
        if step <= 20 {
            saved.unwrap();
        } else {
            assert!(matches!(saved, Err(ProtocolError::Api { status: 429, .. })));
        }
    }
    assert_eq!(save().send().await.unwrap().status(), 429);
    assert_eq!(
        client.bridge_design_session(room, id, &get).await.unwrap()["state"]["step"],
        20
    );
    client.stop_design_session(room, id).await.unwrap();
    assert!(matches!(
        client.poll_design_session(room, id, None).await,
        Err(ProtocolError::Api { status: 410, .. })
    ));
    eprintln!("20 shared saves accepted, 21st denied on both routes; stopped session returned 410");
}
