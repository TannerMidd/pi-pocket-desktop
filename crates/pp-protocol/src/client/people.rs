use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateInviteBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<ConversationId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    minutes: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CancelInviteBody<'a> {
    code: &'a str,
}

impl PocketClient {
    /// GET `/api/me`
    pub async fn me(&self) -> Result<HelloPayload, ProtocolError> {
        self.get_json("/api/me").await
    }

    /// POST `/api/invite`
    pub async fn create_invite(
        &self,
        role: Option<&str>,
        session: Option<ConversationId>,
        minutes: Option<u32>,
    ) -> Result<InviteResponse, ProtocolError> {
        self.post_json(
            "/api/invite",
            &CreateInviteBody {
                role,
                session,
                minutes,
            },
        )
        .await
    }

    /// POST `/api/invite/cancel`
    pub async fn cancel_invite(&self, code: &str) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/invite/cancel", &CancelInviteBody { code })
            .await?;
        Ok(())
    }

    /// GET `/api/users`
    pub async fn list_users(&self) -> Result<Vec<UserSummary>, ProtocolError> {
        self.get_json("/api/users").await
    }

    /// POST `/api/users/:id`
    pub async fn update_user(
        &self,
        user_id: &str,
        patch: Value,
    ) -> Result<Vec<UserSummary>, ProtocolError> {
        let encoded_id = percent_encode_segment(user_id);
        self.post_json(&format!("/api/users/{encoded_id}"), &patch)
            .await
    }

    /// POST `/api/users/:id/remove`
    pub async fn remove_user(&self, user_id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(user_id);
        let _: Value = self
            .post_json(&format!("/api/users/{encoded_id}/remove"), &EmptyBody {})
            .await?;
        Ok(())
    }

    // ── area: protocol ──

    /// POST `/api/me` with `{ name }`: the person's own name (the server trims it to 40 characters).
    pub async fn set_my_name(&self, name: &str) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/me", &NameBody { name }).await?;
        Ok(())
    }

    /// POST `/api/me/avatar`: the person's picture, as image bytes with their `Content-Type`.
    pub async fn upload_avatar(&self, content_type: &str, bytes: Vec<u8>) -> Result<(), ProtocolError> {
        let _: Value = self.post_bytes("/api/me/avatar", content_type, bytes).await?;
        Ok(())
    }

    /// DELETE `/api/me/avatar`: remove the person's picture.
    pub async fn remove_avatar(&self) -> Result<(), ProtocolError> {
        let _: Value = self.delete_json("/api/me/avatar").await?;
        Ok(())
    }

    /// GET `/api/avatar/:userId?v=<version>`: a person's picture (bytes). The version keeps a copy from going stale.
    pub async fn fetch_avatar(
        &self,
        user_id: &str,
        version: Option<&str>,
    ) -> Result<Vec<u8>, ProtocolError> {
        let encoded_id = percent_encode_segment(user_id);
        let query: Vec<(&str, &str)> = version.map(|v| ("v", v)).into_iter().collect();
        self.get_bytes_with_query(&format!("/api/avatar/{encoded_id}"), &query)
            .await
    }

    /// POST `/api/logout`: end this sign-in. The client's token stays valid for other devices.
    pub async fn logout(&self) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/logout", &EmptyBody {}).await?;
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NameBody<'a> {
    name: &'a str,
}

#[cfg(test)]
mod tests {
    use crate::client::test_support::{mock, mock_with};
    use serde_json::json;

    #[tokio::test]
    async fn name_logout_and_avatar_routes() {
        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.set_my_name("Ada").await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/me", Some(json!({"name": "Ada"})));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.logout().await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/logout", Some(json!({})));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.remove_avatar().await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("DELETE", "/api/me/avatar", None);

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client
            .upload_avatar("image/png", vec![0x89, b'P', b'N', b'G'])
            .await
            .unwrap();
        let sent = server.await.unwrap();
        assert_eq!(sent.method, "POST");
        assert_eq!(sent.target, "/api/me/avatar");
        assert!(sent.has_header("content-type: image/png"));
        assert!(sent.has_header("x-pocket: 1"));
        assert_eq!(sent.body, vec![0x89, b'P', b'N', b'G']);

        let (client, server) = mock_with("200 OK", "image/png", vec![1, 2, 3]).await;
        let picture = client.fetch_avatar("u 1", Some("7")).await.unwrap();
        assert_eq!(picture, vec![1, 2, 3]);
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/avatar/u%201?v=7", None);
    }

    #[tokio::test]
    async fn upload_avatar_reports_the_server_error() {
        let (client, _server) = mock_with(
            "413 Payload Too Large",
            "application/json",
            br#"{"error":"The picture is too big"}"#.to_vec(),
        )
        .await;
        let err = client.upload_avatar("image/png", vec![0; 8]).await.unwrap_err();
        match err {
            crate::ProtocolError::Api { status, message } => {
                assert_eq!(status, 413);
                assert_eq!(message, "The picture is too big");
            }
            other => panic!("expected an API error, got {other:?}"),
        }
    }
}
