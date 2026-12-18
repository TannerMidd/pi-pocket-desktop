use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PipResponse {
    #[serde(default)]
    pip: Option<PipStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionToggleBody<'a> {
    connection: &'a str,
    on: bool,
}

impl PocketClient {
    /// GET `/api/running/board`
    pub async fn get_running_board(&self) -> Result<RunningBoard, ProtocolError> {
        self.get_json("/api/running/board").await
    }

    /// GET `/api/subagents`
    pub async fn get_subagents_board(&self) -> Result<Vec<SubagentBoardEntry>, ProtocolError> {
        self.get_json("/api/subagents").await
    }

    /// POST `/api/subagents`
    pub async fn subscribe_subagents(
        &self,
        connection: &str,
        on: bool,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/subagents", &ConnectionToggleBody { connection, on })
            .await?;
        Ok(())
    }

    /// POST `/api/pip`
    pub async fn toggle_pip(
        &self,
        connection: &str,
        on: bool,
    ) -> Result<Option<PipStatus>, ProtocolError> {
        let resp: PipResponse = self
            .post_json("/api/pip", &ConnectionToggleBody { connection, on })
            .await?;
        Ok(resp.pip)
    }

    // ── area: protocol ──

    /// POST `/api/pip/ask`: assistant mode asks PiP. Sending the same `request_id` again finds the same turn.
    pub async fn pip_ask(&self, text: &str, request_id: &str) -> Result<AssistantTurn, ProtocolError> {
        self.post_json("/api/pip/ask", &PipAskBody { text, request_id })
            .await
    }

    /// GET `/api/pip/turns/:turn?have=&v=&visible=`: one assistant turn, as a long poll. It answers when the
    /// turn differs from the fingerprint `v`, or after a while. `have`: the rows already read; `visible`: the
    /// person follows PiP now.
    pub async fn pip_turn(
        &self,
        turn: u64,
        have: u64,
        v: &str,
        visible: bool,
    ) -> Result<AssistantTurn, ProtocolError> {
        let have = have.to_string();
        let mut query: Vec<(&str, &str)> = vec![("have", have.as_str())];
        if !v.is_empty() {
            query.push(("v", v));
        }
        if visible {
            query.push(("visible", "1"));
        }
        self.get_json_with_query(&format!("/api/pip/turns/{turn}"), &query, true)
            .await
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PipAskBody<'a> {
    text: &'a str,
    request_id: &'a str,
}

#[cfg(test)]
mod tests {
    use crate::client::test_support::mock;
    use serde_json::json;

    const TURN: &str = r#"{"turn":77,"pip":5,"state":"done","rows":[{"id":1,"kind":"user","text":"hi","images":0}],"count":2,"approvals":[{"id":"a/1","tool":"bash"}],"speech":{"ack":"On it","rest":"Done"},"seenAt":1700000000000,"v":"f1"}"#;

    #[tokio::test]
    async fn pip_ask_and_turn_poll() {
        let (client, server) = mock(TURN).await;
        let turn = client.pip_ask("what is new?", "req-12345").await.unwrap();
        assert_eq!(turn.turn, 77);
        assert!(turn.is_final());
        assert_eq!(turn.rows.len(), 1);
        assert_eq!(turn.speech.ack.as_deref(), Some("On it"));
        assert_eq!(turn.approvals[0].tool, "bash");
        server.await.unwrap().assert_call(
            "POST",
            "/api/pip/ask",
            Some(json!({"text": "what is new?", "requestId": "req-12345"})),
        );

        let (client, server) = mock(TURN).await;
        client.pip_turn(77, 1, "f0", true).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/pip/turns/77?have=1&v=f0&visible=1", None);

        let (client, server) = mock(TURN).await;
        client.pip_turn(77, 0, "", false).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/pip/turns/77?have=0", None);
    }
}
