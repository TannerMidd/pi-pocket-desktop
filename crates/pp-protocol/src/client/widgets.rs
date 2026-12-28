//! Saved Widget Things. HTML is source text, never a native executable preview.
use super::{Method, PocketClient, ProtocolError, RequestLimit, percent_encode_segment, read_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt};

/// Delivered on the person's existing event stream, not a connection per page.
#[derive(Clone, Deserialize)]
pub struct WidgetEvent {
    pub thing: String,
    pub event: String,
    pub data: Value,
}

impl fmt::Debug for WidgetEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Widget event")
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct LiveWish {
    pub version: u64,
    pub topics: Vec<String>,
    pub page: u64,
}

/// The signed frame response identifies a live page, not its HTML or its messages.
/// Refuse a live ticket unless the page has the server's no-network policy.
fn live_policy(hash: &str, csp: &str) -> bool {
    const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; worker-src blob:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; sandbox allow-scripts allow-modals; frame-ancestors 'self'";
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && csp == POLICY
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thing {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub owner_id: String,
    pub owner_name: String,
    pub scope: String,
    pub conversation_id: Option<u64>,
    pub newest_version: u64,
    pub revision: u64,
    pub effective_role: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Version {
    pub version: u64,
    pub size: u64,
    pub by: String,
}

#[derive(Clone, Deserialize)]
pub struct Capabilities {
    pub read: bool,
    pub write: bool,
    pub admin: bool,
}

#[derive(Clone, Deserialize)]
pub struct Access {
    pub role: String,
    pub capabilities: Capabilities,
}

#[derive(Clone, Deserialize)]
pub struct Detail {
    pub thing: Thing,
    pub access: Access,
    pub versions: Vec<Version>,
}

#[derive(Clone, Deserialize)]
pub struct State {
    pub revision: u64,
    pub value: Value,
}

#[derive(Clone, Deserialize)]
pub struct Person {
    pub name: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub person_id: String,
    pub name: String,
    pub role: String,
    pub owner: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub token: String,
    pub version: Option<u64>,
    pub expires_at: Option<u64>,
}

#[derive(Clone)]
pub enum Request {
    List,
    Create {
        name: String,
        html: String,
    },
    Open {
        id: String,
        version: Option<u64>,
    },
    Poll {
        id: String,
    },
    Write {
        id: String,
        html: String,
        expected: u64,
    },
    Access {
        id: String,
    },
    Update {
        id: String,
        name: String,
        description: String,
        scope: String,
        session: Option<u64>,
        revision: u64,
    },
    Grant {
        id: String,
        person: String,
        role: String,
    },
    Share {
        id: String,
        version: Option<u64>,
        hours: Option<u16>,
    },
    Revoke {
        id: String,
        token: String,
    },
    Send {
        id: String,
        version: u64,
        session: u64,
        key: String,
        json: String,
    },
    Delete {
        id: String,
    },
    /// One signed page to run in the app, with the shared state that it starts from.
    Frame {
        id: String,
        version: Option<u64>,
    },
    /// The live part of an open widget: shared state, people and the newest version.
    Watch {
        id: String,
    },
    /// All open pages on this connection. A new sequence replaces the whole list.
    Follow {
        connection: String,
        seq: u64,
        ids: Vec<String>,
        fresh: Vec<String>,
        live: BTreeMap<String, LiveWish>,
    },
    AllowLive {
        id: String,
        version: u64,
        topics: Vec<String>,
    },
    RevokeLive {
        id: String,
    },
    Presence {
        id: String,
        value: Value,
    },
    Errors {
        id: String,
        version: u64,
        errors: Vec<Value>,
    },
    /// A state change that the running page asked for.
    Change {
        id: String,
        ops: Value,
        expected: u64,
        key: String,
    },
}

impl Request {
    pub fn is_read(&self) -> bool {
        matches!(
            self,
            Self::List
                | Self::Open { .. }
                | Self::Access { .. }
                | Self::Poll { .. }
                | Self::Frame { .. }
                | Self::Watch { .. }
                | Self::Follow { .. }
        )
    }
}

#[derive(Clone)]
pub enum Reply {
    List(Vec<Thing>),
    Open {
        detail: Box<Detail>,
        version: u64,
        html: String,
    },
    Poll {
        detail: Box<Detail>,
        state: State,
        people: Vec<Person>,
    },
    Access {
        grants: Vec<Grant>,
        shares: Vec<Share>,
        detail: Box<Detail>,
    },
    Saved(String),
    SettingsUpdated,
    AccessUpdated,
    Sent,
    Deleted,
    Frame {
        detail: Box<Detail>,
        version: u64,
        /// The page's path and its ticket for 1 use, without the server address.
        path: String,
        html: String,
        /// The server's content policy for the page. The page does not run without it.
        csp: String,
        live: Option<String>,
        state: State,
    },
    Watch {
        detail: Box<Detail>,
        state: State,
        people: Value,
    },
    Changed(State),
    Acknowledged,
}

// Do not print source, state, sends or share tokens in worker diagnostics.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Widget request")
    }
}
impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Widget reply")
    }
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
    #[serde(rename = "nextCursor")]
    next_cursor: Option<String>,
}

fn mismatch() -> ProtocolError {
    ProtocolError::Api {
        status: 200,
        message: "Unexpected widget response".into(),
    }
}

impl PocketClient {
    async fn get_widget_detail(&self, id: &str) -> Result<Box<Detail>, ProtocolError> {
        let detail: Box<Detail> = self
            .get_json(&format!("/api/things/{}", percent_encode_segment(id)))
            .await?;
        if detail.thing.id != id || !detail.access.capabilities.read {
            return Err(mismatch());
        }
        Ok(detail)
    }

    async fn patch_widget(&self, path: &str, body: Value) -> Result<(), ProtocolError> {
        let url = self.build_url(path, &[])?;
        let resp = self
            .send_limited_request(
                Method::PATCH,
                url,
                true,
                true,
                Some(body.to_string()),
                RequestLimit::Normal,
            )
            .await?;
        read_json::<Value>(resp).await?;
        Ok(())
    }

    pub async fn widget(&self, request: Request) -> Result<Reply, ProtocolError> {
        Ok(match request {
            Request::List => {
                let mut all = Vec::new();
                let mut cursor = None::<String>;
                for _ in 0..5 {
                    let mut query = vec![("kind", "html-widget"), ("limit", "100")];
                    if let Some(c) = &cursor {
                        query.push(("cursor", c));
                    }
                    let page: Items<Thing> = self
                        .get_json_with_query("/api/things", &query, true)
                        .await?;
                    for item in page.items {
                        if !all.iter().any(|t: &Thing| t.id == item.id) {
                            all.push(item);
                        }
                    }
                    cursor = page.next_cursor;
                    if cursor.is_none() {
                        break;
                    }
                }
                Reply::List(all)
            }
            Request::Open { id, version } => {
                #[derive(Deserialize)]
                struct Source {
                    version: Version,
                    html: String,
                }
                let detail = self.get_widget_detail(&id).await?;
                let version = version.unwrap_or(detail.thing.newest_version);
                let source: Source = self
                    .get_json(&format!(
                        "/api/things/{}/versions/{version}",
                        percent_encode_segment(&id)
                    ))
                    .await?;
                if source.version.version != version {
                    return Err(mismatch());
                }
                Reply::Open {
                    detail,
                    version,
                    html: source.html,
                }
            }
            Request::Poll { id } => {
                #[derive(Deserialize)]
                struct Presence {
                    people: Vec<Person>,
                }
                let path = percent_encode_segment(&id);
                let (detail, state, presence): (_, State, Presence) = tokio::try_join!(
                    self.get_widget_detail(&id),
                    async { self.get_json(&format!("/api/things/{path}/state")).await },
                    async { self.get_json(&format!("/api/things/{path}/presence")).await },
                )?;
                Reply::Poll {
                    detail,
                    state,
                    people: presence.people,
                }
            }
            Request::Create { name, html } => {
                let data: Value = self
                    .post_json(
                        "/api/things",
                        &json!({"name": name, "html": html, "scope":"private"}),
                    )
                    .await?;
                let thing = &data["thing"];
                Reply::Saved(
                    thing["id"]
                        .as_str()
                        .or_else(|| thing.as_str())
                        .ok_or_else(mismatch)?
                        .into(),
                )
            }
            Request::Write { id, html, expected } => {
                let _: Value = self
                    .post_json(
                        &format!("/api/things/{}/versions", percent_encode_segment(&id)),
                        &json!({"html": html, "expectedVersion": expected}),
                    )
                    .await?;
                Reply::Saved(id)
            }
            Request::Access { id } => {
                let path = percent_encode_segment(&id);
                let (detail, grants, shares): (_, Items<Grant>, Items<Share>) = tokio::try_join!(
                    self.get_widget_detail(&id),
                    async { self.get_json(&format!("/api/things/{path}/grants")).await },
                    async { self.get_json(&format!("/api/things/{path}/shares")).await },
                )?;
                if !detail.access.capabilities.admin {
                    return Err(mismatch());
                }
                Reply::Access {
                    detail,
                    grants: grants.items,
                    shares: shares.items,
                }
            }
            Request::Update {
                id,
                name,
                description,
                scope,
                session,
                revision,
            } => {
                let mut body = json!({"name":name,"description":description,"scope":scope,"expectedRevision":revision});
                if scope == "session" {
                    body["conversationId"] = json!(session);
                }
                self.patch_widget(
                    &format!("/api/things/{}", percent_encode_segment(&id)),
                    body,
                )
                .await?;
                Reply::SettingsUpdated
            }
            Request::Grant { id, person, role } => {
                let _: Value = self
                    .put_json(
                        &format!(
                            "/api/things/{}/grants/{}",
                            percent_encode_segment(&id),
                            percent_encode_segment(&person)
                        ),
                        &json!({"role":role}),
                    )
                    .await?;
                Reply::AccessUpdated
            }
            Request::Share { id, version, hours } => {
                let mut body = json!({"hours":hours});
                if let Some(version) = version {
                    body["version"] = json!(version);
                }
                let _: Value = self
                    .post_json(
                        &format!("/api/things/{}/shares", percent_encode_segment(&id)),
                        &body,
                    )
                    .await?;
                Reply::AccessUpdated
            }
            Request::Revoke { id, token } => {
                let _: Value = self
                    .delete_json(&format!(
                        "/api/things/{}/shares/{}",
                        percent_encode_segment(&id),
                        percent_encode_segment(&token)
                    ))
                    .await?;
                Reply::AccessUpdated
            }
            Request::Send {
                id,
                version,
                session,
                key,
                json,
            } => {
                let _: Value = self.post_json(&format!("/api/things/{}/send", percent_encode_segment(&id)),
                    &json!({"version":version,"conversationId":session,"requestId":key,"json":json})).await?;
                Reply::Sent
            }
            Request::Frame { id, version } => {
                #[derive(Deserialize)]
                struct Signed {
                    url: String,
                    live: Option<String>,
                }
                let detail = self.get_widget_detail(&id).await?;
                let version = version.unwrap_or(detail.thing.newest_version);
                let at = percent_encode_segment(&id);
                let state: State = self.get_json(&format!("/api/things/{at}/state")).await?;
                let signed: Signed = self
                    .post_json(
                        &format!("/api/things/{at}/frame"),
                        &json!({"version": version}),
                    )
                    .await?;
                // Only this widget's page on this server, never a different address.
                let (path, ticket) = signed.url.split_once("?t=").ok_or_else(mismatch)?;
                let plain = !ticket.is_empty()
                    && ticket
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
                if path != format!("/widget/frame/{at}/{version}") || !plain {
                    return Err(mismatch());
                }
                let url = self.build_url(path, &[("t", ticket)])?;
                let resp = self
                    .send_limited_request(
                        Method::GET,
                        url,
                        false,
                        false,
                        None,
                        RequestLimit::Normal,
                    )
                    .await?;
                let csp = resp
                    .headers()
                    .get("content-security-policy")
                    .and_then(|v| v.to_str().ok())
                    .filter(|csp| {
                        csp.contains("sandbox allow-scripts") && !csp.contains("allow-same-origin")
                    })
                    .ok_or_else(mismatch)?
                    .to_owned();
                if signed
                    .live
                    .as_ref()
                    .is_some_and(|hash| !live_policy(hash, &csp))
                {
                    return Err(mismatch());
                }
                let html = super::read_body_capped(resp, super::MAX_JSON_BODY_BYTES).await?;
                Reply::Frame {
                    detail,
                    version,
                    path: format!("{path}?t={ticket}"),
                    html: String::from_utf8(html).map_err(|_| mismatch())?,
                    csp,
                    live: signed.live,
                    state,
                }
            }
            Request::Watch { id } => {
                let path = percent_encode_segment(&id);
                let (detail, state, presence): (_, State, Value) = tokio::try_join!(
                    self.get_widget_detail(&id),
                    async { self.get_json(&format!("/api/things/{path}/state")).await },
                    async { self.get_json(&format!("/api/things/{path}/presence")).await },
                )?;
                Reply::Watch {
                    detail,
                    state,
                    people: presence["people"].clone(),
                }
            }
            Request::Follow {
                connection,
                seq,
                ids,
                fresh,
                live,
            } => {
                let _: Value = self.post_json(
                    "/api/widgets/open",
                    &json!({"connection": connection, "seq": seq, "ids": ids, "fresh": fresh, "live": live}),
                ).await?;
                Reply::Acknowledged
            }
            Request::AllowLive {
                id,
                version,
                topics,
            } => {
                let _: Value = self
                    .put_json(
                        &format!("/api/things/{}/live", percent_encode_segment(&id)),
                        &json!({"version": version, "topics": topics}),
                    )
                    .await?;
                Reply::Acknowledged
            }
            Request::RevokeLive { id } => {
                let _: Value = self
                    .delete_json(&format!("/api/things/{}/live", percent_encode_segment(&id)))
                    .await?;
                Reply::Acknowledged
            }
            Request::Presence { id, value } => {
                let _: Value = self
                    .post_json(
                        &format!("/api/things/{}/presence", percent_encode_segment(&id)),
                        &json!({"value": value}),
                    )
                    .await?;
                Reply::Acknowledged
            }
            Request::Errors {
                id,
                version,
                errors,
            } => {
                let _: Value = self
                    .post_json(
                        &format!("/api/things/{}/errors", percent_encode_segment(&id)),
                        &json!({"version": version, "errors": errors}),
                    )
                    .await?;
                Reply::Acknowledged
            }
            Request::Change {
                id,
                ops,
                expected,
                key,
            } => Reply::Changed(
                self.post_json(
                    &format!("/api/things/{}/state", percent_encode_segment(&id)),
                    &json!({"ops": ops, "expectedRevision": expected, "requestId": key}),
                )
                .await?,
            ),
            Request::Delete { id } => {
                let _: Value = self
                    .delete_json(&format!("/api/things/{}", percent_encode_segment(&id)))
                    .await?;
                Reply::Deleted
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::{mock, mock_with};

    #[tokio::test]
    async fn subscriptions_and_live_grants_use_the_widget_routes() {
        let id = "thg_a".to_owned();
        let topics = vec!["agents".to_owned(), "usage".to_owned(), "events".to_owned()];
        let wish = LiveWish {
            page: 93,
            version: 7,
            topics: topics.clone(),
        };
        for (request, method, route, body) in [
            (
                Request::Follow {
                    connection: "tab".into(),
                    seq: 12,
                    ids: vec![id.clone()],
                    fresh: vec![id.clone()],
                    live: BTreeMap::from([(id.clone(), wish)]),
                },
                "POST",
                "/api/widgets/open",
                Some(
                    json!({"connection":"tab","seq":12,"ids":[id],"fresh":[id],"live":{"thg_a":{"page":93,"version":7,"topics":topics}}}),
                ),
            ),
            (
                Request::AllowLive {
                    id: id.clone(),
                    version: 7,
                    topics: topics.clone(),
                },
                "PUT",
                "/api/things/thg_a/live",
                Some(json!({"version":7,"topics":topics})),
            ),
            (
                Request::RevokeLive { id: id.clone() },
                "DELETE",
                "/api/things/thg_a/live",
                None,
            ),
            (
                Request::Presence {
                    id: id.clone(),
                    value: json!({"cursor":1}),
                },
                "POST",
                "/api/things/thg_a/presence",
                Some(json!({"value":{"cursor":1}})),
            ),
            (
                Request::Errors {
                    id,
                    version: 7,
                    errors: vec![json!({"kind":"console","text":"example"})],
                },
                "POST",
                "/api/things/thg_a/errors",
                Some(json!({"version":7,"errors":[{"kind":"console","text":"example"}]})),
            ),
        ] {
            let (client, capture) = mock("{}").await;
            assert!(matches!(
                client.widget(request).await.unwrap(),
                Reply::Acknowledged
            ));
            capture.await.unwrap().assert_call(method, route, body);
        }
    }

    #[test]
    fn widget_events_do_not_log_data_and_a_network_policy_is_not_live() {
        let data = json!({"thing":"thg_a","event":"live","data":{"page":93,"status":"online","set":{"agents":[{"title":"private"}]}}});
        let event = crate::sse::parse_sse_event("widget", &data.to_string()).unwrap();
        assert!(!format!("{event:?}").contains("private"));
        assert!(matches!(event, crate::ServerEvent::Widget(e) if e.data == data["data"]));
        assert!(!live_policy(
            &"a".repeat(64),
            "sandbox allow-scripts; connect-src https:"
        ));
    }

    #[tokio::test]
    async fn widget_routes_and_sensitive_payloads() {
        let id = "thg_1".to_owned();
        let (client,capture) = mock(r#"{"items":[{"id":"thg_1","name":"Timer","scope":"private","ownerId":"u1","ownerName":"Ada","newestVersion":2,"revision":5,"effectiveRole":"admin"}],"nextCursor":null}"#).await;
        assert!(
            matches!(client.widget(Request::List).await.unwrap(),Reply::List(items) if items[0].id==id)
        );
        capture
            .await
            .unwrap()
            .assert_call("GET", "/api/things?kind=html-widget&limit=100", None);

        let (client, capture) = mock(r#"{"thing":{"id":"thg_1"},"version":{"version":1}}"#).await;
        let create = Request::Create {
            name: "Timer".into(),
            html: "<h1>source</h1>".into(),
        };
        assert!(!format!("{create:?}").contains("source"));
        assert!(matches!(client.widget(create).await.unwrap(),Reply::Saved(saved) if saved==id));
        capture.await.unwrap().assert_call(
            "POST",
            "/api/things",
            Some(json!({"name":"Timer","html":"<h1>source</h1>","scope":"private"})),
        );

        let (client, capture) = mock_with(
            "409 Conflict",
            "application/json",
            br#"{"error":"Version changed"}"#.to_vec(),
        )
        .await;
        assert!(matches!(
            client
                .widget(Request::Write {
                    id: id.clone(),
                    html: "abc".into(),
                    expected: 2
                })
                .await,
            Err(ProtocolError::Api { status: 409, .. })
        ));
        capture.await.unwrap().assert_call(
            "POST",
            "/api/things/thg_1/versions",
            Some(json!({"html":"abc","expectedVersion":2})),
        );

        let (client, capture) = mock("{}").await;
        client
            .widget(Request::Update {
                id: id.clone(),
                name: "Playlist".into(),
                description: "Jazz".into(),
                scope: "session".into(),
                session: Some(7),
                revision: 11,
            })
            .await
            .unwrap();
        capture.await.unwrap().assert_call("PATCH","/api/things/thg_1",Some(json!({"name":"Playlist","description":"Jazz","scope":"session","conversationId":7,"expectedRevision":11})));

        for (version, hours, body) in [
            (Some(3), Some(24), json!({"version":3,"hours":24})),
            (None, None, json!({"hours":null})),
        ] {
            let (client, capture) = mock("{}").await;
            client.widget(Request::Share { id: id.clone(), version, hours }).await.unwrap();
            capture.await.unwrap().assert_call("POST", "/api/things/thg_1/shares", Some(body));
        }

        let (client, capture) = mock("{}").await;
        client
            .widget(Request::Grant {
                id: id.clone(),
                person: "a/b".into(),
                role: "viewer".into(),
            })
            .await
            .unwrap();
        capture.await.unwrap().assert_call(
            "PUT",
            "/api/things/thg_1/grants/a%2Fb",
            Some(json!({"role":"viewer"})),
        );

        let (client, capture) = mock("{}").await;
        client
            .widget(Request::Send {
                id: id.clone(),
                version: 2,
                session: 7,
                key: "k".into(),
                json: "{}".into(),
            })
            .await
            .unwrap();
        capture.await.unwrap().assert_call(
            "POST",
            "/api/things/thg_1/send",
            Some(json!({"version":2,"conversationId":7,"requestId":"k","json":"{}"})),
        );

        let (client, capture) = mock("{}").await;
        client.widget(Request::Delete { id }).await.unwrap();
        capture
            .await
            .unwrap()
            .assert_call("DELETE", "/api/things/thg_1", None);
    }
}
