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
}
