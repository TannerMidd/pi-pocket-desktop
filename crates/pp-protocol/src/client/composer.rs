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
        self.post_json(
            &format!("/api/c/{id}/submit"),
            &SubmitBody {
                text,
                request_id,
                mode,
                attachments,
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
}
