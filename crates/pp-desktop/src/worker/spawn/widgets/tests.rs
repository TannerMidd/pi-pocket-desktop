use super::*;
use pp_protocol::client::widgets::Reply;
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::timeout;

struct Worker {
    scope: ConnectionScope,
    queue: order::OrderedQueues,
    events: UnboundedReceiver<BackendEvent>,
    client: PocketClient,
}

impl Worker {
    fn new(url: &str) -> Self {
        let (tx, events) = unbounded_channel();
        let mut worker = Self {
            scope: ConnectionScope::new(
                Arc::new(move |ev| tx.send(ev).unwrap()),
                Default::default(),
                Default::default(),
            ),
            queue: Default::default(),
            events,
            client: PocketClient::new(url, "test-a").unwrap(),
        };
        worker.scope.begin(url);
        worker.connected();
        worker
    }

    fn connected(&mut self) {
        (self.scope.emit_server)(ServerEvent::Connected {
            url: self.client.base_url().into(),
        });
        self.events.try_recv().unwrap();
    }

    fn hello(&mut self, person: &str) -> Arc<WidgetScope> {
        (self.scope.emit_server)(hello(person));
        let BackendEvent::SessionHello { scope, .. } = self.events.try_recv().unwrap() else {
            panic!("missing scope")
        };
        scope
    }

    fn send(&mut self, scope: &Arc<WidgetScope>, request: Request) -> Uuid {
        let ticket = Uuid::new_v4();
        self.scope.run_widget(
            &mut self.queue,
            Some(self.client.clone()),
            scope.clone(),
            ticket,
            Box::new(request),
        );
        ticket
    }

    fn rejected(&mut self, scope: &Arc<WidgetScope>, request: Request) {
        let expected = self.send(scope, request);
        assert!(matches!(self.events.try_recv(), Ok(BackendEvent::Widget {
            ticket, result: Err(WidgetError { status: None, .. })
        }) if ticket == expected));
    }
}

fn hello(person: &str) -> ServerEvent {
    ServerEvent::Hello(
        serde_json::from_value(json!({
            "connection":"reused-id", "user":{"id":person,"name":"Tester","role":"owner"}
        }))
        .unwrap(),
    )
}

fn allow() -> Request {
    Request::AllowLive {
        id: "thg_a".into(),
        version: 1,
        topics: vec!["usage".into()],
    }
}

#[tokio::test]
async fn widget_switch_rejects_before_hello_after_account_change_and_on_generation_reuse() {
    let url = "http://127.0.0.1:9";
    let mut worker = Worker::new(url);
    let alice = worker.hello("alice");
    let stale_stream = worker.scope.emit_server.clone();
    worker.scope.begin(url);
    worker.client = PocketClient::new(url, "test-b").unwrap();
    worker.rejected(&alice, allow());
    worker.connected();
    stale_stream(hello("alice"));
    worker.rejected(&alice, Request::List);
    worker.rejected(&alice, allow());
    let bob = worker.hello("bob");
    worker.rejected(&alice, allow());
    assert!(
        Arc::ptr_eq(&bob, &worker.hello("bob")),
        "a repeated Hello is not a new session"
    );
    worker.scope.begin(url);
    worker.connected();
    let again = worker.hello("bob");
    assert!(!Arc::ptr_eq(&again, &bob));
    worker.rejected(&bob, Request::RevokeLive { id: "thg_a".into() });
    worker.client = PocketClient::new("http://127.0.0.1:8", "test-b").unwrap();
    worker.rejected(&again, allow());
}

#[tokio::test]
async fn widget_sse_resync_needs_hello_but_another_poll_batch_keeps_the_grant() {
    let mut worker = Worker::new("http://127.0.0.1:9");
    let old = worker.hello("alice");
    worker.connected();
    worker.rejected(&old, allow());
    let fresh = worker.hello("alice");
    worker.rejected(&old, allow());
    worker
        .scope
        .current
        .lock()
        .unwrap()
        .link
        .set_prefer_poll(true);
    worker.connected();
    worker.rejected(&fresh, allow());
    let polling = worker.hello("alice");
    worker.connected();
    assert!(worker.scope.current.lock().unwrap().accepts(&polling));
}

async fn receive(listener: &TcpListener) -> TcpStream {
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(socket.read_u8().await.unwrap());
    }
    assert!(head.starts_with(b"DELETE /api/things/thg_a/live "));
    socket
}

async fn answer(mut socket: TcpStream) {
    socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();
}

#[tokio::test]
async fn widget_worker_fences_inflight_reply_and_queued_permission_then_reconnects() {
    timeout(Duration::from_secs(5), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut worker = Worker::new(&format!("http://{}", listener.local_addr().unwrap()));
        let alice = worker.hello("alice");
        let revoke = || Request::RevokeLive { id: "thg_a".into() };
        let inflight = worker.send(&alice, revoke());
        let socket = receive(&listener).await;
        let queued = worker.send(&alice, allow());
        // The same stream reports another account while the first request is in flight.
        let bob = worker.hello("bob");
        answer(socket).await;
        for expected in [inflight, queued] {
            assert!(
                matches!(worker.events.recv().await, Some(BackendEvent::Widget {
                ticket, result: Err(WidgetError { status: None, .. })
            }) if ticket == expected)
            );
        }
        let current = worker.send(&bob, revoke());
        // No queued PUT has reached the server. The new account can make a fresh DELETE.
        answer(receive(&listener).await).await;
        assert!(
            matches!(worker.events.recv().await, Some(BackendEvent::Widget {
            ticket, result: Ok(reply)
        }) if ticket == current && matches!(*reply, Reply::Acknowledged))
        );
    })
    .await
    .expect("widget commands finished");
}
