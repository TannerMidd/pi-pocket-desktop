//! Opt-in, Linux: PPD_WIDGET_CHECKOUT must point at a matching Pi Pocket source checkout.
use super::*;
use crate::worker::dispatch::execute_command;
use pp_protocol::{PocketClient, ProtocolError, ServerEvent};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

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

impl Native {
    async fn dispatch(&mut self, client: &PocketClient) {
        let (ticket, request) = self.take();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> =
            Arc::new(move |ev| tx.send(ev).unwrap());
        let fail: Arc<dyn Fn(ServerEvent) + Send + Sync> =
            Arc::new(|_| panic!("unexpected server event"));
        execute_command(
            client.clone(),
            None,
            0,
            Default::default(),
            BackendCommand::Widget {
                ticket,
                request: Box::new(request),
            },
            &emit,
            &fail,
        )
        .await;
        let ev = rx.try_recv().unwrap();
        self.rt.update(move |st, _| st.take_backend_event(ev));
        self.settle();
        assert!(
            self.rt.state.widgets.error.is_none(),
            "{:?}",
            self.rt.state.widgets.error
        );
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
    n.rt.update(|s, _| {
        s.app.users = people;
        s.app.server_url = owner.base_url().into();
        s.open_widgets();
    });
    n.dispatch(&owner).await;
    n.click("widget-new");
    n.rt.update(|s, _| {
        s.widgets.title.replace_text("Native timer");
        s.widgets.html.replace_text("<h1>First</h1>");
    });
    n.settle();
    n.click("widget-save");
    // Create, open, then read shared state and presence.
    for _ in 0..3 {
        n.dispatch(&owner).await;
    }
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
    for _ in 0..3 {
        n.dispatch(&owner).await;
    }
    assert_eq!(n.rt.state.widgets.version, 2);
    n.click("widget-all");
    n.dispatch(&owner).await;
    n.click(&format!("widget-row-{id}"));
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    n.click("widget-history");
    n.click("widget-version-1");
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    assert_eq!(n.rt.state.widgets.html.text, "<h1>First</h1>");
    n.click("widget-share");
    n.dispatch(&owner).await;
    n.click("widget-link");
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    assert_eq!(n.rt.state.widgets.shares[0].version, Some(1));
    n.click("widget-revoke-0");
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    assert!(n.rt.state.widgets.shares.is_empty());
    n.click(&format!("widget-grant-{visitor}-viewer"));
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    assert!(
        matches!(guest.widget(Request::Open{id:id.clone(),version:None}).await.unwrap(),Reply::Open{version:2,detail,..} if !detail.access.capabilities.write)
    );
    n.click("widget-back");
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    n.rt.update(|s, _| {
        s.app.active_session = Some(room);
        s.app.rooms.entry(room).or_default().header.id = room;
    });
    n.settle();
    n.click("widget-send");
    n.rt.paste("{\"count\":9}");
    n.settle();
    n.click("widget-send-confirm");
    n.dispatch(&owner).await;
    let history = owner.load_history(room, None, None, None).await.unwrap();
    assert!(history.entries.iter().any(|e|matches!(e,ClientEntry::WidgetSend{thing,version:1,json,..} if thing==&id && json=="{\"count\":9}")));
    n.rt.update(|s, _| s.open_widget(id.clone(), None));
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    n.click("widget-delete");
    n.click("widget-delete-confirm");
    for _ in 0..2 {
        n.dispatch(&owner).await;
    }
    assert!(n.rt.state.widgets.items.is_empty());
}
