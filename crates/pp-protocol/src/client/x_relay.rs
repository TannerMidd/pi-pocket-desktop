use super::*;

impl PocketClient {
    /// GET `/api/x/pocket-relay/connectors`
    pub async fn get_relay_connectors(&self) -> Result<RelayConnectorsResponse, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/pocket-relay/connectors")
            .await
    }

    /// POST `/api/x/pocket-relay/connectors`
    pub async fn create_relay_connector(
        &self,
        input: &RelayConnectorInput,
    ) -> Result<RelayConnectorView, ProtocolError> {
        self.post_json("/api/x/pocket-relay/connectors", input)
            .await
    }

    /// PUT `/api/x/pocket-relay/connectors/:id`
    pub async fn update_relay_connector(
        &self,
        id: &str,
        input: &RelayConnectorInput,
    ) -> Result<RelayConnectorView, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.put_json(
            &format!("/api/x/pocket-relay/connectors/{encoded_id}"),
            input,
        )
        .await
    }

    /// DELETE `/api/x/pocket-relay/connectors/:id`
    pub async fn delete_relay_connector(&self, id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        let _: Value = self
            .delete_json(&format!("/api/x/pocket-relay/connectors/{encoded_id}"))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::mock;

    const VIEW: &str = r#"{
        "id": "c1",
        "name": "Discord",
        "kind": "discord",
        "enabled": true,
        "target": 7,
        "instructions": "",
        "ownerIds": ["42"],
        "mentionOnly": false,
        "perHour": 30,
        "perAuthor": 10,
        "values": { "channel": "general" },
        "secrets": { "token": true },
        "status": { "state": "running", "delivered": 3, "dropped": 0, "pending": 1, "lastEventAt": 1765000000000.5 },
        "createdAt": 1765000000000,
        "updatedAt": 1765000000001
    }"#;

    fn input() -> RelayConnectorInput {
        let mut input = RelayConnectorInput::new("Discord", "discord", 7);
        input.owner_ids = vec!["42".into()];
        input
            .values
            .insert("channel".into(), Value::String("general".into()));
        input.secrets.insert(
            "token".into(),
            RelaySecretChange::Set("s3cret-token".into()),
        );
        input
    }

    fn input_body(token: Value) -> Value {
        serde_json::json!({
            "name": "Discord",
            "kind": "discord",
            "enabled": true,
            "target": 7,
            "instructions": "",
            "ownerIds": ["42"],
            "mentionOnly": false,
            "perHour": 30,
            "perAuthor": 10,
            "values": { "channel": "general", "token": token }
        })
    }

    #[tokio::test]
    async fn get_relay_connectors_decodes_kinds_connectors_and_sessions() {
        let (client, handle) = mock(
            r#"{
                "kinds": [{
                    "kind": "discord", "label": "Discord", "shape": "stream", "mentions": true,
                    "authorLimit": true, "reply": true, "files": { "max": 10, "maxBytes": 8000000 },
                    "fetch": true,
                    "fields": [{ "name": "token", "label": "Bot token", "type": "secret", "required": true }]
                }],
                "connectors": [],
                "sessions": [{ "id": 7, "title": "Inbox", "archived": false }]
            }"#,
        )
        .await;
        let resp = client.get_relay_connectors().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/pocket-relay/connectors", None);
        assert_eq!(resp.kinds[0].fields[0].field_type, "secret");
        assert!(resp.kinds[0].fields[0].required);
        assert_eq!(resp.kinds[0].files.as_ref().unwrap().max_bytes, 8_000_000);
        assert_eq!(resp.sessions[0].id, 7);
    }

    #[tokio::test]
    async fn create_relay_connector_sends_secret_in_values() {
        let (client, handle) = mock(VIEW).await;
        let view = client.create_relay_connector(&input()).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/pocket-relay/connectors",
            Some(input_body(Value::String("s3cret-token".into()))),
        );
        assert_eq!(view.id, "c1");
        assert_eq!(view.secrets.get("token"), Some(&true));
        assert_eq!(view.status.last_event_at, Some(1_765_000_000_001));
    }

    #[tokio::test]
    async fn update_relay_connector_puts_and_clears_a_secret() {
        let (client, handle) = mock(VIEW).await;
        let mut input = input();
        input
            .secrets
            .insert("token".into(), RelaySecretChange::Clear);
        let view = client.update_relay_connector("c 1", &input).await.unwrap();
        handle.await.unwrap().assert_call(
            "PUT",
            "/api/x/pocket-relay/connectors/c%201",
            Some(input_body(Value::Null)),
        );
        assert_eq!(view.status.state, "running");
    }

    #[tokio::test]
    async fn delete_relay_connector_sends_delete() {
        let (client, handle) = mock("{}").await;
        client.delete_relay_connector("c1").await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("DELETE", "/api/x/pocket-relay/connectors/c1", None);
    }
}
