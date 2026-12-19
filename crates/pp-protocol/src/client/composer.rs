use super::*;

/// The largest error body read from an upload failure (X-237).
pub const MAX_UPLOAD_ERROR_BODY_BYTES: usize = 64 * 1024;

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
    /// The session a quoted passage came from (Ask PiP): the server tells PiP, unseen.
    #[serde(skip_serializing_if = "Option::is_none")]
    about: Option<SubmitAbout>,
}

/// `about` of a submit body (`web/pip.js` `send`): `{ session }`.
#[derive(Serialize)]
struct SubmitAbout {
    session: ConversationId,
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
                about: None,
            },
        )
        .await
    }

    /// POST `/api/c/:id/submit` to PiP with `about: { session }` when `about` is set: the session
    /// a quoted passage came from (`web/pip.js` `send`), which the server tells PiP, unseen.
    pub async fn submit_about(
        &self,
        id: ConversationId,
        text: &str,
        request_id: &str,
        mode: Option<&str>,
        about: Option<ConversationId>,
    ) -> Result<SubmitResponse, ProtocolError> {
        self.submit_about_with_attachments(id, text, request_id, mode, about, &[])
            .await
    }

    /// POST `/api/c/:id/submit` to PiP with its quote's source session and attached files
    /// (`web/pip.js` `send`, P-213).
    pub async fn submit_about_with_attachments(
        &self,
        id: ConversationId,
        text: &str,
        request_id: &str,
        mode: Option<&str>,
        about: Option<ConversationId>,
        attachments: &[Attachment],
    ) -> Result<SubmitResponse, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/submit"),
            &SubmitBody {
                text,
                request_id,
                mode,
                attachments,
                inline_files: false,
                about: about.map(|session| SubmitAbout { session }),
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
            if let Some(err) = redirect_error(&resp) {
                return Err(err);
            }
            let text = read_body_capped(resp, MAX_UPLOAD_ERROR_BODY_BYTES)
                .await
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default();
            return Err(api_error(status, &text));
        }
        read_json(resp).await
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
    async fn t131_x289_submit_about_sends_the_source_session() {
        let (client, server) = mock(r#"{"submissionId":11,"requestId":"r3"}"#).await;
        client
            .submit_about(7, "> a passage\n\nwhy?", "r3", Some("steer"), Some(101))
            .await
            .unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/7/submit",
            Some(json!({
                "text": "> a passage\n\nwhy?",
                "requestId": "r3",
                "mode": "steer",
                "about": {"session": 101},
            })),
        );

        let (client, server) = mock(r#"{"submissionId":12,"requestId":"r4"}"#).await;
        client.submit_about(7, "hi", "r4", None, None).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/7/submit",
            Some(json!({"text": "hi", "requestId": "r4"})),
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

    async fn spawn_raw_once(answer: Vec<u8>) -> (super::PocketClient, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut header_end = None;
            while header_end.is_none() {
                let n = stream.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                }
            }
            if let Some(end) = header_end {
                let head = String::from_utf8_lossy(&buf[..end]).to_string();
                let content_len: usize = head
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while buf.len() < end + content_len {
                    let n = stream.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
            }
            let _ = stream.write_all(&answer).await;
            let _ = stream.shutdown().await;
        });
        let client = super::PocketClient::new(format!("http://{addr}"), "tok").unwrap();
        (client, handle)
    }

    #[tokio::test]
    async fn t106_x237_oversized_upload_error_is_cut() {
        use super::ProtocolError;

        // 1. Oversized error body with Content-Length > 64 KB is cut cleanly.
        let big = "x".repeat(128 * 1024);
        let resp = format!(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            big.len(),
            big
        );
        let (client, server) = spawn_raw_once(resp.into_bytes()).await;
        let err = client
            .upload_attachment(7, "a.bin", "application/octet-stream", vec![1, 2, 3])
            .await
            .expect_err("500 upload must fail");
        match err {
            ProtocolError::Api { status, message } => {
                assert_eq!(status, 500);
                assert!(
                    message.len() <= 64 * 1024,
                    "oversized upload error must be cut, got {} bytes",
                    message.len()
                );
                assert_eq!(message, "Internal Server Error");
            }
            other => panic!("expected Api 500, got {other:?}"),
        }
        let _ = server.await;

        // 2. Oversized chunked error body without Content-Length is also cut at 64 KB.
        let mut chunked = b"HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        for _ in 0..32 {
            chunked.extend_from_slice(b"1000\r\n");
            chunked.extend(std::iter::repeat_n(b'e', 4096));
            chunked.extend_from_slice(b"\r\n");
        }
        chunked.extend_from_slice(b"0\r\n\r\n");
        let (client, server) = spawn_raw_once(chunked).await;
        let err = client
            .upload_attachment(7, "a.bin", "application/octet-stream", vec![1, 2, 3])
            .await
            .expect_err("chunked 500 upload must fail");
        match err {
            ProtocolError::Api { status, message } => {
                assert_eq!(status, 500);
                assert!(
                    message.len() <= 64 * 1024,
                    "oversized chunked upload error must be cut, got {} bytes",
                    message.len()
                );
                assert_eq!(message, "Internal Server Error");
            }
            other => panic!("expected Api 500, got {other:?}"),
        }
        let _ = server.await;

        // 3. Normal-sized JSON error message still comes through intact.
        let small = r#"{"error":"File too large"}"#;
        let resp = format!(
            "HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            small.len(),
            small
        );
        let (client, server) = spawn_raw_once(resp.into_bytes()).await;
        let err = client
            .upload_attachment(7, "a.bin", "application/octet-stream", vec![1, 2, 3])
            .await
            .expect_err("413 upload must fail");
        match err {
            ProtocolError::Api { status, message } => {
                assert_eq!(status, 413);
                assert_eq!(message, "File too large");
            }
            other => panic!("expected Api 413, got {other:?}"),
        }
        let _ = server.await;
    }

    #[tokio::test]
    async fn t106_x237_oversized_upload_json_is_refused() {
        use super::{MAX_JSON_BODY_BYTES, ProtocolError};

        let answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 70000000\r\nConnection: close\r\n\r\n{".to_vec();
        let (client, server) = spawn_raw_once(answer).await;
        let err = client
            .upload_attachment(7, "a.png", "image/png", vec![1, 2, 3])
            .await
            .expect_err("70 MB upload JSON answer must be refused");
        match &err {
            ProtocolError::TooLarge { limit } => assert_eq!(*limit, MAX_JSON_BODY_BYTES),
            other => panic!("expected TooLarge, got {other:?}"),
        }
        assert!(err.to_string().contains("larger than 64 MB"), "got {err}");
        let _ = server.await;
    }
    #[tokio::test]
    async fn p213_pip_submit_sends_attachments_and_about() {
        let (client, server) = mock(r#"{"submissionId":12,"requestId":"r4"}"#).await;
        let attachments = vec![crate::types::Attachment {
            path: "/data/uploads/a.png".into(),
            name: "a.png".into(),
            mime: "image/png".into(),
            size: 12,
        }];
        client
            .submit_about_with_attachments(
                7,
                "look",
                "r4",
                Some("steer"),
                Some(101),
                &attachments,
            )
            .await
            .unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/7/submit",
            Some(json!({
                "text": "look",
                "requestId": "r4",
                "mode": "steer",
                "attachments": [{
                    "path": "/data/uploads/a.png",
                    "name": "a.png",
                    "mime": "image/png",
                    "size": 12
                }],
                "about": { "session": 101 }
            })),
        );
    }

}
