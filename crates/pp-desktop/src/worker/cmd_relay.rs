use std::sync::Arc;

use pp_protocol::PocketClient;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `extensions.relay` lane (B3-32a: P-230).
///
/// All relay commands have no `conv_id`, so non-passive mutations serialize in the worker's
/// global lane (`Lane::Global`).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadRelayConnectors => match client.get_relay_connectors().await {
            Ok(resp) => {
                emit(BackendEvent::RelayConnectorsLoaded(resp));
            }
            Err(err) => {
                emit(BackendEvent::RelayConnectorsFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::ToggleRelayConnector { id, input } => {
            match client.update_relay_connector(&id, &input).await {
                Ok(view) => {
                    emit(BackendEvent::RelayConnectorUpdated(Box::new(view)));
                }
                Err(err) => {
                    emit(BackendEvent::RelayConnectorUpdateFailed {
                        id,
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::DeleteRelayConnector { id } => {
            match client.delete_relay_connector(&id).await {
                Ok(()) => {
                    emit(BackendEvent::RelayConnectorDeleted { id });
                }
                Err(err) => {
                    emit(BackendEvent::RelayConnectorDeleteFailed {
                        id,
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::CreateRelayConnector { input } => {
            match client.create_relay_connector(&input).await {
                Ok(view) => {
                    emit(BackendEvent::RelayConnectorCreated(Box::new(view)));
                }
                Err(err) => {
                    emit(BackendEvent::RelayConnectorSaveFailed {
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::UpdateRelayConnector { id, input } => {
            match client.update_relay_connector(&id, &input).await {
                Ok(view) => {
                    emit(BackendEvent::RelayConnectorSaved(Box::new(view)));
                }
                Err(err) => {
                    emit(BackendEvent::RelayConnectorSaveFailed {
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        _ => unreachable!("cmd_relay got a command of another area"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::types::RelayConnectorInput;
    use pp_protocol::{PocketClient, ServerEvent};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::worker::dispatch::execute_command;
    use crate::worker::spawn::{Lane, lane_of};
    use crate::worker::{BackendCommand, BackendEvent};

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        path: String,
        body: Option<Value>,
    }

    async fn read_http_request(sock: &mut tokio::net::TcpStream) -> (String, String) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = match sock.read(&mut tmp).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            buf.extend_from_slice(&tmp[..n]);
            if header_end.is_none()
                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            {
                let head = String::from_utf8_lossy(&buf[..pos]);
                for line in head.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
                header_end = Some(pos + 4);
            }
            if let Some(end) = header_end
                && buf.len() >= end + content_len
            {
                break;
            }
        }
        let end = header_end.unwrap_or(buf.len());
        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
        let body = String::from_utf8_lossy(&buf[end..]).into_owned();
        (head, body)
    }

    async fn spawn_relay_mock(
        responder: impl Fn(&str, &str, Option<&Value>) -> (&'static str, String)
        + Send
        + Sync
        + 'static,
    ) -> (
        String,
        Arc<Mutex<Vec<RecordedRequest>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback relay mock");
        let addr = listener.local_addr().unwrap();
        let recorded = Arc::new(Mutex::new(Vec::<RecordedRequest>::new()));
        let recorded_srv = recorded.clone();
        let responder = Arc::new(responder);

        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let recorded = recorded_srv.clone();
                let responder = responder.clone();
                tokio::spawn(async move {
                    let (head, raw_body) = read_http_request(&mut sock).await;
                    let first = head.lines().next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let body = if raw_body.trim().is_empty() {
                        None
                    } else {
                        serde_json::from_str::<Value>(&raw_body).ok()
                    };
                    recorded.lock().unwrap().push(RecordedRequest {
                        method: method.clone(),
                        path: path.clone(),
                        body: body.clone(),
                    });
                    let (status, json_body) = responder(&method, &path, body.as_ref());
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
                        json_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), recorded, task)
    }

    type BackendEmit = Arc<dyn Fn(BackendEvent) + Send + Sync>;
    type ServerEmit = Arc<dyn Fn(ServerEvent) + Send + Sync>;

    fn run_emitters() -> (Arc<Mutex<Vec<BackendEvent>>>, BackendEmit, ServerEmit) {
        let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
        let ev1 = events.clone();
        let emit: BackendEmit = Arc::new(move |e| {
            ev1.lock().unwrap().push(e);
        });
        let ev2 = events.clone();
        let emit_srv: ServerEmit = Arc::new(move |se| {
            ev2.lock().unwrap().push(BackendEvent::Server(se));
        });
        (events, emit, emit_srv)
    }

    #[test]
    fn b332a_p230_relay_commands_use_global_lane() {
        assert_eq!(lane_of(&BackendCommand::LoadRelayConnectors), None);
        assert_eq!(
            lane_of(&BackendCommand::ToggleRelayConnector {
                id: "c1".into(),
                input: Box::new(RelayConnectorInput::new("Discord", "discord", 7)),
            }),
            Some(Lane::Global)
        );
        assert_eq!(
            lane_of(&BackendCommand::DeleteRelayConnector { id: "c1".into() }),
            Some(Lane::Global)
        );
    }

    #[tokio::test]
    async fn b332a_p230_load_toggle_and_delete_relay_commands() {
        let (url, recorded, task) = spawn_relay_mock(|method, path, body| {
            if method == "GET" && path == "/api/x/pocket-relay/connectors" {
                (
                    "200 OK",
                    json!({
                        "kinds": [{ "kind": "discord", "label": "Discord", "fields": [] }],
                        "connectors": [{
                            "id": "c1",
                            "name": "Discord inbox",
                            "kind": "discord",
                            "enabled": true,
                            "target": 7,
                            "status": { "state": "running", "delivered": 4, "dropped": 0, "pending": 0 }
                        }],
                        "sessions": [{ "id": 7, "title": "Inbox", "archived": false }]
                    })
                    .to_string(),
                )
            } else if method == "PUT" && path == "/api/x/pocket-relay/connectors/c1" {
                let enabled = body
                    .and_then(|b| b.get("enabled"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                (
                    "200 OK",
                    json!({
                        "id": "c1",
                        "name": "Discord inbox",
                        "kind": "discord",
                        "enabled": enabled,
                        "target": 7,
                        "status": { "state": if enabled { "running" } else { "off" }, "delivered": 4, "dropped": 0, "pending": 0 }
                    })
                    .to_string(),
                )
            } else if method == "DELETE" && path == "/api/x/pocket-relay/connectors/c1" {
                ("200 OK", "{}".to_string())
            } else {
                ("404 Not Found", r#"{"error":"No such connector."}"#.to_string())
            }
        })
        .await;

        let client = PocketClient::new(&url, "tok").expect("client");
        let (events, emit, emit_srv) = run_emitters();
        let bg = Arc::new(Mutex::new(HashMap::new()));

        execute_command(
            client.clone(),
            None,
            0,
            bg.clone(),
            BackendCommand::LoadRelayConnectors,
            &emit,
            &emit_srv,
        )
        .await;

        let mut input = RelayConnectorInput::new("Discord inbox", "discord", 7);
        input.enabled = false;
        execute_command(
            client.clone(),
            None,
            0,
            bg.clone(),
            BackendCommand::ToggleRelayConnector {
                id: "c1".into(),
                input: Box::new(input),
            },
            &emit,
            &emit_srv,
        )
        .await;

        execute_command(
            client.clone(),
            None,
            0,
            bg,
            BackendCommand::DeleteRelayConnector { id: "c1".into() },
            &emit,
            &emit_srv,
        )
        .await;

        task.abort();

        let calls = recorded.lock().unwrap();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].method, "GET");
        assert_eq!(calls[0].path, "/api/x/pocket-relay/connectors");
        assert_eq!(calls[1].method, "PUT");
        assert_eq!(calls[1].path, "/api/x/pocket-relay/connectors/c1");
        assert_eq!(
            calls[1].body.as_ref().and_then(|b| b.get("enabled")),
            Some(&Value::Bool(false))
        );
        assert_eq!(calls[2].method, "DELETE");
        assert_eq!(calls[2].path, "/api/x/pocket-relay/connectors/c1");

        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::RelayConnectorsLoaded(resp) if resp.connectors.len() == 1
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::RelayConnectorUpdated(v) if v.id == "c1" && !v.enabled
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::RelayConnectorDeleted { id } if id == "c1"
        )));
    }

    #[tokio::test]
    async fn b332a_p230_relay_load_failure_is_passive_and_user_facing() {
        let (url, _recorded, task) =
            spawn_relay_mock(|_, _, _| ("500 Internal Server Error", r#"{"error":"Relay store busy"}"#.to_string()))
                .await;

        let client = PocketClient::new(&url, "tok").expect("client");
        let (events, emit, emit_srv) = run_emitters();
        let bg = Arc::new(Mutex::new(HashMap::new()));

        execute_command(
            client,
            None,
            0,
            bg,
            BackendCommand::LoadRelayConnectors,
            &emit,
            &emit_srv,
        )
        .await;

        task.abort();

        let evs = events.lock().unwrap();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                BackendEvent::RelayConnectorsFailed { error } if error == "Relay store busy"
            )),
            "expected RelayConnectorsFailed with user-facing error, got {evs:?}"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "passive LoadRelayConnectors must not emit global ActionError toast"
        );
    }

    #[test]
    fn b332b_p230_create_and_update_relay_commands_use_global_lane() {
        assert_eq!(
            lane_of(&BackendCommand::CreateRelayConnector {
                input: Box::new(RelayConnectorInput::new("Discord", "discord", 7)),
            }),
            Some(Lane::Global)
        );
        assert_eq!(
            lane_of(&BackendCommand::UpdateRelayConnector {
                id: "c1".into(),
                input: Box::new(RelayConnectorInput::new("Discord", "discord", 7)),
            }),
            Some(Lane::Global)
        );
    }

    #[tokio::test]
    async fn b332b_p230_create_update_and_error_relay_commands() {
        use pp_protocol::types::RelaySecretChange;

        let (url, recorded, task) = spawn_relay_mock(|method, path, body| {
            if method == "POST" && path == "/api/x/pocket-relay/connectors" {
                let name = body
                    .and_then(|b| b.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if name == "Duplicate" {
                    (
                        "400 Bad Request",
                        r#"{"error":"Another connector has this name."}"#.to_string(),
                    )
                } else {
                    (
                        "200 OK",
                        json!({
                            "id": "c-new",
                            "name": name,
                            "kind": "discord",
                            "enabled": true,
                            "target": 7,
                            "secrets": { "token": true },
                            "status": { "state": "starting", "delivered": 0, "dropped": 0, "pending": 0 }
                        })
                        .to_string(),
                    )
                }
            } else if method == "PUT" && path == "/api/x/pocket-relay/connectors/c-new" {
                (
                    "200 OK",
                    json!({
                        "id": "c-new",
                        "name": "Team Discord Edited",
                        "kind": "discord",
                        "enabled": true,
                        "target": 7,
                        "secrets": { "token": true },
                        "status": { "state": "running", "delivered": 0, "dropped": 0, "pending": 0 }
                    })
                    .to_string(),
                )
            } else {
                ("404 Not Found", r#"{"error":"No such connector."}"#.to_string())
            }
        })
        .await;

        let client = PocketClient::new(&url, "tok").expect("client");
        let (events, emit, emit_srv) = run_emitters();
        let bg = Arc::new(Mutex::new(HashMap::new()));

        // 1. Create posts POST /api/x/pocket-relay/connectors with secret inside values.
        let mut create_input = RelayConnectorInput::new("Team Discord", "discord", 7);
        create_input.secrets.insert(
            "token".into(),
            RelaySecretChange::Set("bot-token-value".into()),
        );
        execute_command(
            client.clone(),
            None,
            0,
            bg.clone(),
            BackendCommand::CreateRelayConnector {
                input: Box::new(create_input),
            },
            &emit,
            &emit_srv,
        )
        .await;

        // 2. Update without secret change omits secret key from values so server keeps it.
        let update_input = RelayConnectorInput::new("Team Discord Edited", "discord", 7);
        execute_command(
            client.clone(),
            None,
            0,
            bg.clone(),
            BackendCommand::UpdateRelayConnector {
                id: "c-new".into(),
                input: Box::new(update_input),
            },
            &emit,
            &emit_srv,
        )
        .await;

        // 3. Server validation error surfaces cleanly through user_facing_error.
        let dup_input = RelayConnectorInput::new("Duplicate", "discord", 7);
        execute_command(
            client,
            None,
            0,
            bg,
            BackendCommand::CreateRelayConnector {
                input: Box::new(dup_input),
            },
            &emit,
            &emit_srv,
        )
        .await;

        task.abort();

        let calls = recorded.lock().unwrap();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].method, "POST");
        assert_eq!(calls[0].path, "/api/x/pocket-relay/connectors");
        assert_eq!(
            calls[0]
                .body
                .as_ref()
                .and_then(|b| b.get("values"))
                .and_then(|v| v.get("token")),
            Some(&Value::String("bot-token-value".into()))
        );
        assert_eq!(calls[1].method, "PUT");
        assert_eq!(calls[1].path, "/api/x/pocket-relay/connectors/c-new");
        assert!(
            calls[1]
                .body
                .as_ref()
                .and_then(|b| b.get("values"))
                .and_then(|v| v.get("token"))
                .is_none(),
            "kept secret must be omitted from PUT values"
        );

        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::RelayConnectorCreated(v) if v.id == "c-new" && v.secrets.get("token") == Some(&true)
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::RelayConnectorSaved(v) if v.id == "c-new" && v.name == "Team Discord Edited"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::RelayConnectorSaveFailed { error } if error == "Another connector has this name."
        )));
    }
}
