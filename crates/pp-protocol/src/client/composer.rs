use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmitBody<'a> {
    text: &'a str,
    request_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<&'a str>,
    #[serde(skip_serializing_if = "<[Attachment]>::is_empty")]
    attachments: &'a [Attachment],
    /// The files the message mentions with `@` go along with it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    inline_files: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmissionIdBody {
    submission_id: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MoveQueuedBody<'a> {
    submission_id: u64,
    mode: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HeldActionBody<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<&'a str>,
}

impl PocketClient {
    /// POST `/api/c/:id/submit`
    pub async fn submit(
        &self,
        id: ConversationId,
        text: &str,
        request_id: &str,
        mode: Option<&str>,
        attachments: &[Attachment],
    ) -> Result<SubmitResponse, ProtocolError> {
        self.submit_with_inline_files(id, text, request_id, mode, attachments, false)
            .await
    }

    /// POST `/api/c/:id/submit`. `inline_files`: the files the message mentions with `@` go along with it.
    /// Sending the same `request_id` again finds the first message instead of posting a second.
    pub async fn submit_with_inline_files(
        &self,
        id: ConversationId,
        text: &str,
        request_id: &str,
        mode: Option<&str>,
        attachments: &[Attachment],
        inline_files: bool,
    ) -> Result<SubmitResponse, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/submit"),
            &SubmitBody {
                text,
                request_id,
                mode,
                attachments,
                inline_files,
            },
        )
        .await
    }

    /// POST `/api/c/:id/withdraw`
    pub async fn withdraw(
        &self,
        id: ConversationId,
        submission_id: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/withdraw"),
                &SubmissionIdBody { submission_id },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/move`
    pub async fn move_queued(
        &self,
        id: ConversationId,
        submission_id: u64,
        mode: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/move"),
                &MoveQueuedBody {
                    submission_id,
                    mode,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/held`
    pub async fn held_action(
        &self,
        id: ConversationId,
        action: &str,
        key: Option<&str>,
    ) -> Result<Value, ProtocolError> {
        self.post_json(&format!("/api/c/{id}/held"), &HeldActionBody { action, key })
            .await
    }

    /// POST `/api/c/:id/upload?name=...` (raw binary body, `Content-Type`, `X-Pocket: 1`)
    pub async fn upload_attachment(
        &self,
        conv_id: ConversationId,
        filename: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<UploadedAttachment, ProtocolError> {
        let url = self.build_url(&format!("/api/c/{conv_id}/upload"), &[("name", filename)])?;
        let headers = self.auth_headers(true, true);
        let resp = self
            .http
            .post(url)
            .headers(headers)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(bytes)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let status_code = status.as_u16();
            let text = resp.text().await.unwrap_or_default();
            let message = extract_error_message(&text)
                .or_else(|| {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        status.canonical_reason().map(str::to_string)
                    } else {
                        Some(trimmed.to_string())
                    }
                })
                .unwrap_or_else(|| format!("HTTP {status_code}"));
            return Err(ProtocolError::Api {
                status: status_code,
                message,
            });
        }
        let body = resp.bytes().await?;
        Ok(serde_json::from_slice(&body)?)
    }

    // ── area: protocol ──

    /// POST `/api/c/:id/edit-queued`: take one's own queued message back into the message box.
    pub async fn edit_queued(
        &self,
        id: ConversationId,
        submission_id: u64,
    ) -> Result<EditableDraft, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/edit-queued"),
            &SubmissionIdBody { submission_id },
        )
        .await
    }

    /// POST `/api/c/:id/held` with `{ action: "edit", key }`: take one's own held message back into the box.
    pub async fn edit_held(
        &self,
        id: ConversationId,
        key: &str,
    ) -> Result<EditableDraft, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/held"),
            &HeldActionBody {
                action: "edit",
                key: Some(key),
            },
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use crate::client::test_support::mock;
    use serde_json::json;

    #[tokio::test]
    async fn submit_sends_inline_files_only_when_on() {
        let (client, server) = mock(r#"{"submissionId":9,"requestId":"r1"}"#).await;
        let sent = client
            .submit_with_inline_files(2, "see @a.rs", "r1", None, &[], true)
            .await
            .unwrap();
        assert_eq!(sent.submission_id, 9);
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/2/submit",
            Some(json!({"text": "see @a.rs", "requestId": "r1", "inlineFiles": true})),
        );

        let (client, server) = mock(r#"{"submissionId":10,"requestId":"r2"}"#).await;
        client.submit(2, "hi", "r2", Some("steer"), &[]).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/2/submit",
            Some(json!({"text": "hi", "requestId": "r2", "mode": "steer"})),
        );
    }

    #[tokio::test]
    async fn edit_queued_and_held_return_the_draft() {
        const DRAFT: &str = r#"{"text":"fix it","attachments":[{"path":"/u/a.png","name":"a.png","mime":"image/png","size":3}]}"#;
        let (client, server) = mock(DRAFT).await;
        let draft = client.edit_queued(2, 17).await.unwrap();
        assert_eq!(draft.text, "fix it");
        assert_eq!(draft.attachments[0].name, "a.png");
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/2/edit-queued",
            Some(json!({"submissionId": 17})),
        );

        let (client, server) = mock(DRAFT).await;
        client.edit_held(2, "held-1").await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/2/held",
            Some(json!({"action": "edit", "key": "held-1"})),
        );
    }
}
