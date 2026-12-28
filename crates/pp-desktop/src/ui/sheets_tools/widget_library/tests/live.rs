//! Opt-in, Linux: PPD_WIDGET_CHECKOUT must point at a matching Pi Pocket source checkout.
use super::*;
use crate::worker::{LaunchConfig, spawn_backend_worker};
use pp_protocol::{PocketClient, ProtocolError};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct TemporaryServer(Child);
impl Drop for TemporaryServer {
    fn drop(&mut self) {
        // The disposable server cleans up its own temporary data on SIGTERM.
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = Command::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
        }
        let _ = self.0.wait();
    }
}

fn start() -> (TemporaryServer, PocketClient, PocketClient) {
    let port = std::net::TcpListener::bind("127.0.0.2:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut server = TemporaryServer(
        Command::new("node")
            .args(["test/serve.ts", &port.to_string(), "127.0.0.2"])
            .current_dir(std::env::var("PPD_WIDGET_CHECKOUT").unwrap())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let origin = format!("http://127.0.0.2:{port}");
    let mut lines = BufReader::new(server.0.stdout.take().unwrap()).lines();
    let mut client = |role: &str| {
        let prefix = format!("{role}: {origin}/login?token=");
        let token = lines
            .by_ref()
            .find_map(|l| {
                let line = l.ok()?;
                let encoded = line.trim().strip_prefix(&prefix)?;
                url::form_urlencoded::parse(format!("token={encoded}").as_bytes())
                    .next()
                    .map(|(_, v)| v.into_owned())
            })
            .expect("temporary server did not provide a sign-in link");
        PocketClient::new(origin.clone(), token).unwrap()
    };
    let owner = client("owner");
    let guest = client("guest");
    std::thread::spawn(move || for _ in lines {});
    (server, owner, guest)
}

struct Worker(std::sync::mpsc::Receiver<BackendEvent>);

impl Worker {
    async fn connect(n: &mut Native, client: &PocketClient) -> Self {
        let (events, rx) = std::sync::mpsc::channel();
        let (tx, commands) = mpsc::unbounded_channel();
        let app = rune::App::new(rune::AppSpec::without_init(
            "Widgets",
            (900., 700.),
            crate::ui::render_root,
        ));
        spawn_backend_worker(
            LaunchConfig {
                url: Some(client.base_url().into()),
                token: Some(client.token().into()),
                data_dir: None,
                repo_dir: None,
                auto_spawn: false,
                access_mode: None,
                demo_scene: None,
            },
            uuid::Uuid::new_v4().to_string(),
            app.handle(),
            events,
            commands,
        );
        let worker = Self(rx);
        let BackendEvent::SessionHello { hello, scope } =
            worker.next(|ev| matches!(ev, BackendEvent::SessionHello { .. }))
        else { unreachable!() };
        n.rt.update(|s, _| {
            s.cmd_tx = Some(tx);
            s.app.user = hello.user;
            s.app.connection_id = Some(hello.connection);
            s.widget_scope = Some(scope);
            s.app.server_url = client.base_url().into();
            s.app.connection = ConnectionStatus::Connected {
                url: s.app.server_url.clone(),
            };
        });
        worker
    }

    // Keep unrelated SSE updates out of the test scene. Widget replies go through Desktop's poll.
    fn next(&self, matches: impl Fn(&BackendEvent) -> bool) -> BackendEvent {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let ev = self
                .0
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            if matches(&ev) {
                return ev;
            }
        }
    }

    fn deliver(&self, n: &mut Native, count: usize) {
        for _ in 0..count {
            n.deliver(self.next(|ev| matches!(ev, BackendEvent::Widget { .. })));
            assert!(
                n.rt.state.widgets.error.is_none(),
                "{:?}",
                n.rt.state.widgets.error
            );
        }
    }
}

#[tokio::test]
#[ignore = "requires PPD_WIDGET_CHECKOUT with test/serve.ts and the Things API"]
async fn widget_disposable_server() {
    let (_server, owner, guest) = start();
    let room = owner.sessions().await.unwrap()[0].id;
    let people = owner.list_users().await.unwrap();
    let visitor = people
        .iter()
        .find(|p| p.role == "guest")
        .unwrap()
        .id
        .clone();
    let mut n = Native::new();
    let worker = Worker::connect(&mut n, &owner).await;
    let sender = n.rt.state.app.user.clone();
    n.rt.update(|s, _| {
        s.app.users = people;
        s.open_widgets();
    });
    worker.deliver(&mut n, 1);
    n.click("widget-new");
    n.rt.update(|s, _| {
        s.widgets.title.replace_text("Native timer");
        s.widgets.html.replace_text("<h1>First</h1>");
    });
    n.settle();
    n.click("widget-save");
    // Create, open, then read shared state and presence.
    worker.deliver(&mut n, 3);
    let id = n.rt.state.widgets.detail.as_ref().unwrap().thing.id.clone();
    assert_eq!(n.rt.state.widgets.state.as_ref().unwrap().revision, 0);
    assert!(matches!(
        guest
            .widget(Request::Open {
                id: id.clone(),
                version: None
            })
            .await,
        Err(ProtocolError::Api { status: 404, .. })
    ));
    n.click("widget-edit");
    n.rt.update(|s, _| s.widgets.html.replace_text("<h1>Second</h1>"));
    n.settle();
    n.click("widget-save");
    worker.deliver(&mut n, 3);
    assert_eq!(n.rt.state.widgets.version, 2);
    n.click("widget-all");
    worker.deliver(&mut n, 1);
    n.click(&format!("widget-row-{id}"));
    worker.deliver(&mut n, 2);
    n.click("widget-history");
    n.click("widget-version-1");
    worker.deliver(&mut n, 2);
    assert_eq!(n.rt.state.widgets.html.text, "<h1>First</h1>");
    n.click("widget-share");
    worker.deliver(&mut n, 1);
    n.click("widget-link");
    worker.deliver(&mut n, 2);
    assert_eq!(n.rt.state.widgets.shares[0].version, Some(1));
    n.click("widget-revoke-0");
    worker.deliver(&mut n, 2);
    assert!(n.rt.state.widgets.shares.is_empty());
    n.click(&format!("widget-grant-{visitor}-viewer"));
    worker.deliver(&mut n, 2);
    let mut reader = Native::new();
    let guest_worker = Worker::connect(&mut reader, &guest).await;
    reader.rt.update(|s, _| s.open_widget(id.clone(), None));
    guest_worker.deliver(&mut reader, 2);
    assert_eq!(reader.rt.state.widgets.version, 2);
    assert!(!reader.has("widget-edit") && !reader.has("widget-run"));
    reader.rt.state.app.connection = ConnectionStatus::Disconnected;
    reader.tick(1.);
    reader.rt.state.app.connection = ConnectionStatus::Connected {
        url: guest.base_url().into(),
    };
    reader.tick(2.);
    guest_worker.deliver(&mut reader, 2);
    assert!(reader.rt.state.widgets.state.is_some());
    n.click(&format!("widget-grant-{visitor}-none"));
    worker.deliver(&mut n, 2);
    reader.tick(8.);
    reader.deliver(guest_worker.next(|ev| {
        matches!(
            ev,
            BackendEvent::Widget {
                result: Err(WidgetError {
                    status: Some(404),
                    ..
                }),
                ..
            }
        )
    }));
    assert!(
        reader.rt.state.widgets.detail.is_none() && reader.rt.state.widgets.html.text.is_empty()
    );
    n.click("widget-back");
    worker.deliver(&mut n, 2);
    n.rt.update(|s, _| {
        s.app.active_session = Some(room);
        s.app.rooms.entry(room).or_default().header.id = room;
    });
    n.settle();
    n.click("widget-send");
    n.rt.paste("{\"count\":9}");
    n.settle();
    n.click("widget-send-confirm");
    worker.deliver(&mut n, 1);
    let history = owner.load_history(room, None, None, None).await.unwrap();
    assert!(history.entries.iter().any(|e| matches!(e,
        ClientEntry::WidgetSend{thing,version:1,json,by,by_name,..}
        if thing==&id && json=="{\"count\":9}" && by == &sender.id && by_name == &sender.name
    )));
    n.rt.update(|s, _| s.open_widget(id.clone(), None));
    worker.deliver(&mut n, 2);
    n.click("widget-delete");
    n.click("widget-delete-confirm");
    worker.deliver(&mut n, 2);
    assert!(n.rt.state.widgets.items.is_empty());
}
