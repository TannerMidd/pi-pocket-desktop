use super::*;
use crate::sse::{STREAM_IDLE_TIMEOUT, SseFrame, SseParser};

const MAX_SESSION_PNG_BYTES: usize = 12 * 1024 * 1024;
const MAX_SESSION_BASE64_BYTES: usize = MAX_SESSION_PNG_BYTES.div_ceil(3) * 4;
// A full-size PNG alone takes the normal SSE parser's entire 16 MiB budget.
const MAX_SESSION_EVENT_BYTES: usize = MAX_SESSION_BASE64_BYTES + 1024 * 1024;

fn check_session_png(bytes: u64, encoded_len: usize) -> Result<(), ProtocolError> {
    if bytes > MAX_SESSION_PNG_BYTES as u64 || encoded_len > MAX_SESSION_BASE64_BYTES {
        return Err(ProtocolError::TooLarge {
            limit: MAX_SESSION_PNG_BYTES,
        });
    }
    Ok(())
}

fn checked_frame(frame: DesignSessionFrame) -> Result<DesignSessionFrame, ProtocolError> {
    let png = &frame.snapshot.frame;
    check_session_png(png.bytes as u64, png.data.len())?;
    Ok(frame)
}

fn design_session_id(id: &str) -> Result<&str, ProtocolError> {
    if !(16..=64).contains(&id.len())
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        return Err(ProtocolError::InvalidPathSegment(
            "Invalid design session ID".into(),
        ));
    }
    Ok(id)
}

fn check_session_match(actual: &str, expected: &str) -> Result<(), ProtocolError> {
    if actual != expected {
        return Err(ProtocolError::Api {
            status: 200,
            message: "The server replied for a different design session.".into(),
        });
    }
    Ok(())
}

/// A single subscription. Drop it to disconnect, or resume with the last sequence number.
pub type DesignSessionStream =
    futures_util::stream::BoxStream<'static, Result<DesignSessionEvent, ProtocolError>>;

struct SessionEvents {
    session_id: String,
    response: reqwest::Response,
    parser: SseParser,
    pending: std::vec::IntoIter<SseFrame>,
}

impl SessionEvents {
    /// Reads one event without collecting the stream. The server sends heartbeats every 15s.
    async fn next_event(&mut self) -> Result<Option<DesignSessionEvent>, ProtocolError> {
        loop {
            if let Some(raw) = self.pending.next() {
                let event: DesignSessionEvent = serde_json::from_str(&raw.data)?;
                check_session_match(&event.session_id, &self.session_id)?;
                if let Some(png) = event.payload.get("frame") {
                    check_session_png(
                        png["bytes"].as_u64().unwrap_or_default(),
                        png["data"].as_str().map_or(0, str::len),
                    )?;
                }
                return Ok(Some(event));
            }
            let chunk = tokio::time::timeout(STREAM_IDLE_TIMEOUT, self.response.chunk())
                .await
                .map_err(|_| ProtocolError::Disconnected)??;
            let Some(chunk) = chunk else {
                return Ok(None);
            };
            self.pending = self
                .parser
                .push_bytes_with_limits(&chunk, MAX_SESSION_EVENT_BYTES, MAX_SESSION_EVENT_BYTES)
                .into_iter();
        }
    }
}

impl PocketClient {
    pub async fn get_design_snapshot(
        &self,
        conv_id: ConversationId,
        request: &DesignRenderRequest,
    ) -> Result<DesignSnapshot, ProtocolError> {
        self.get_design_render(
            &format!("/api/x/design/c/{conv_id}/render/snapshot"),
            serde_json::to_string(request)?,
        )
        .await
    }

    pub async fn get_design_hit_test(
        &self,
        conv_id: ConversationId,
        request: &DesignRenderRequest,
        point: DesignPoint,
    ) -> Result<DesignHit, ProtocolError> {
        let mut spec = serde_json::to_value(request)?;
        if let Value::Object(fields) = &mut spec {
            fields.remove("check");
            fields.remove("fullPage");
            fields.insert("point".into(), serde_json::to_value(point)?);
        }
        self.get_design_render(
            &format!("/api/x/design/c/{conv_id}/render/hit-test"),
            serde_json::to_string(&spec)?,
        )
        .await
    }

    async fn get_design_render<T: DeserializeOwned>(
        &self,
        route: &str,
        spec: String,
    ) -> Result<T, ProtocolError> {
        // Match JavaScript's UTF-16 length, not the encoded URL length.
        if spec.encode_utf16().count() > 16_384 {
            return Err(ProtocolError::Api {
                status: 400,
                message: "Design spec exceeds 16384 characters.".into(),
            });
        }
        self.get_pocket_json_within(route, &[("spec", &spec)], RequestLimit::Long)
            .await
            .map_err(|err| match err {
                // Transport and proxy errors can echo the URL, including private tweaks.
                ProtocolError::Http(err) => ProtocolError::Http(err.without_url()),
                ProtocolError::Api { status, message }
                    if message.contains("spec=")
                        || message.contains(&spec)
                        || message.contains("%7B%22") =>
                {
                    ProtocolError::Api {
                        status,
                        message: String::new(),
                    }
                }
                other => other,
            })
    }

    /// Start an isolated artifact render, without the stateless snapshot's check or full-page flags.
    pub async fn create_design_session(
        &self,
        conv_id: ConversationId,
        request: &DesignRenderRequest,
        present: bool,
    ) -> Result<DesignSessionFrame, ProtocolError> {
        if request.component.is_some() || request.id.is_none() {
            return Err(ProtocolError::Api {
                status: 400,
                message: "A design session needs an artifact, not a component.".into(),
            });
        }
        let mut body = serde_json::to_value(request)?;
        if let Value::Object(fields) = &mut body {
            fields.remove("check");
            fields.remove("fullPage");
            if request.viewport.is_empty() {
                fields.remove("viewport");
            }
            if request.scale == 0.0 {
                fields.remove("scale");
            }
            if request.color_scheme.is_empty() {
                fields.remove("colorScheme");
            }
            let capability = if present { "present" } else { "edit" };
            fields.insert("capabilities".into(), capability.into());
        }
        let frame: DesignSessionFrame = self
            .post_json_long(&format!("/api/x/design/c/{conv_id}/render/sessions"), &body)
            .await?;
        design_session_id(&frame.session_id)?;
        checked_frame(frame)
    }

    /// A 204 means the current sequence is no newer than `since`.
    pub async fn poll_design_session(
        &self,
        conv_id: ConversationId,
        session_id: &str,
        since: Option<u64>,
    ) -> Result<Option<DesignSessionFrame>, ProtocolError> {
        let session_id = design_session_id(session_id)?;
        let url = self.design_session_url(
            &format!("/api/x/design/c/{conv_id}/render/sessions/{session_id}/frame"),
            since,
        )?;
        let response = self
            .send_limited_request(Method::GET, url, true, true, None, RequestLimit::Normal)
            .await?;
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let frame: DesignSessionFrame = read_json(response).await?;
        check_session_match(&frame.session_id, session_id)?;
        checked_frame(frame).map(Some)
    }

    /// Send one visual command. Use `stop_design_session` for Stop, which has no frame.
    pub async fn command_design_session(
        &self,
        conv_id: ConversationId,
        session_id: &str,
        body: &Value,
        expected_revision: &str,
    ) -> Result<DesignSessionFrame, ProtocolError> {
        let session_id = design_session_id(session_id)?;
        // Normalize the server's alternate {command: {...}} form before setting the revision.
        let body = if body.get("type").is_none() {
            &body["command"]
        } else {
            body
        };
        if matches!(
            body.get("type").and_then(Value::as_str),
            None | Some("stop")
        ) {
            return Err(ProtocolError::Api {
                status: 400,
                message: "Expected a visual design command.".into(),
            });
        }
        let mut command = body.clone();
        command["expectedRevision"] = expected_revision.into();
        let mut frame: DesignSessionFrame = self
            .post_json_long(
                &format!("/api/x/design/c/{conv_id}/render/sessions/{session_id}/commands"),
                &command,
            )
            .await?;
        frame.session_id = session_id.into();
        checked_frame(frame)
    }

    pub async fn stop_design_session(
        &self,
        conv_id: ConversationId,
        session_id: &str,
    ) -> Result<(), ProtocolError> {
        let session_id = design_session_id(session_id)?;
        let _: Value = self
            .delete_json(&format!(
                "/api/x/design/c/{conv_id}/render/sessions/{session_id}"
            ))
            .await?;
        Ok(())
    }

    pub async fn bridge_design_session(
        &self,
        conv_id: ConversationId,
        session_id: &str,
        body: &Value,
    ) -> Result<Value, ProtocolError> {
        let session_id = design_session_id(session_id)?;
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/render/sessions/{session_id}/bridge"),
            body,
        )
        .await
    }

    pub async fn stream_design_session(
        &self,
        conv_id: ConversationId,
        session_id: &str,
        since: Option<u64>,
    ) -> Result<DesignSessionStream, ProtocolError> {
        let session_id = design_session_id(session_id)?;
        let url = self.design_session_url(
            &format!("/api/x/design/c/{conv_id}/render/sessions/{session_id}/events"),
            since,
        )?;
        // Bound the handshake, not the lifetime of this subscription.
        let response = tokio::time::timeout(
            self.request_timeout,
            self.send_request(Method::GET, url, true, true, None),
        )
        .await
        .map_err(|_| ProtocolError::Disconnected)??;
        let mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        if !mime.is_some_and(|value| value.trim().eq_ignore_ascii_case("text/event-stream")) {
            return Err(ProtocolError::Api {
                status: response.status().as_u16(),
                message: "Expected a design event stream.".into(),
            });
        }
        let events = SessionEvents {
            session_id: session_id.into(),
            response,
            parser: SseParser::new(),
            pending: Default::default(),
        };
        Ok(Box::pin(futures_util::stream::try_unfold(
            events,
            |mut events| async move { Ok(events.next_event().await?.map(|event| (event, events))) },
        )))
    }

    fn design_session_url(&self, path: &str, since: Option<u64>) -> Result<Url, ProtocolError> {
        match since {
            Some(seq) => self.build_url(path, &[("since", &seq.to_string())]),
            None => self.build_url(path, &[]),
        }
    }

    /// GET `/api/x/design/c/:id/artifacts`
    pub async fn get_design_artifacts(
        &self,
        conv_id: ConversationId,
    ) -> Result<Vec<DesignArtifactSummary>, ProtocolError> {
        let resp: DesignArtifactsResponse = self
            .get_json_with_pocket_header(&format!("/api/x/design/c/{conv_id}/artifacts"))
            .await?;
        Ok(resp.artifacts)
    }

    /// GET `/api/x/design/c/:id/designs/:artifact`
    pub async fn get_design_detail(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
    ) -> Result<DesignDetailResponse, ProtocolError> {
        let encoded = percent_encode_segment(artifact_id);
        self.get_json_with_pocket_header(&format!("/api/x/design/c/{conv_id}/designs/{encoded}"))
            .await
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/comments`
    pub async fn add_design_comment(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: u32,
        text: &str,
        selector: Option<&str>,
    ) -> Result<DesignComment, ProtocolError> {
        let target = DesignCommentTarget {
            selector: selector
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("body")
                .into(),
            rect: Some(serde_json::json!({ "x": 0, "y": 0, "width": 0, "height": 0 })),
            ..Default::default()
        };
        self.add_design_comment_at(conv_id, artifact_id, version, text, &target)
            .await
    }

    pub async fn add_design_comment_at(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: u32,
        text: &str,
        target: &DesignCommentTarget,
    ) -> Result<DesignComment, ProtocolError> {
        let encoded = percent_encode_segment(artifact_id);
        let body = serde_json::json!({ "version": version, "text": text, "target": target });
        let resp: DesignCommentResponse = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded}/comments"),
                &body,
            )
            .await?;
        Ok(resp.comment)
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/comments/:comment`
    pub async fn resolve_design_comment(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        comment_id: &str,
        resolved: bool,
    ) -> Result<DesignComment, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_comment = percent_encode_segment(comment_id);
        let body = serde_json::json!({ "resolved": resolved });
        let resp: DesignCommentResponse = self
            .post_json(
                &format!(
                    "/api/x/design/c/{conv_id}/designs/{encoded_art}/comments/{encoded_comment}"
                ),
                &body,
            )
            .await?;
        Ok(resp.comment)
    }

    /// DELETE `/api/x/design/c/:id/designs/:artifact/comments/:comment`
    pub async fn delete_design_comment(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        comment_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_comment = percent_encode_segment(comment_id);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/design/c/{conv_id}/designs/{encoded_art}/comments/{encoded_comment}"
            ))
            .await?;
        Ok(())
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/resolve`
    pub async fn resolve_design_comments_batch(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        ids: &[String],
    ) -> Result<Value, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let body = serde_json::json!({ "ids": ids });
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/resolve"),
            &body,
        )
        .await
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/tweaks`
    pub async fn save_design_tweaks(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        values: Option<Value>,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let body = serde_json::json!({ "values": values });
        let _: Value = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/tweaks"),
                &body,
            )
            .await?;
        Ok(())
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/restore`
    pub async fn restore_design_version(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: u32,
    ) -> Result<u32, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let key = Self::new_request_id();
        let body = serde_json::json!({ "version": version, "key": key });
        let resp: DesignRestoreResponse = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/restore"),
                &body,
            )
            .await?;
        Ok(resp.version)
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/accepted`
    pub async fn accept_design_finding(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        finding_id: &str,
        rule: &str,
        message: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let body = serde_json::json!({
            "id": finding_id,
            "rule": rule,
            "message": message,
        });
        let _: Value = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/accepted"),
                &body,
            )
            .await?;
        Ok(())
    }

    /// DELETE `/api/x/design/c/:id/designs/:artifact/accepted/:finding`
    pub async fn unaccept_design_finding(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        finding_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_finding = percent_encode_segment(finding_id);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/design/c/{conv_id}/designs/{encoded_art}/accepted/{encoded_finding}"
            ))
            .await?;
        Ok(())
    }

    /// POST `/api/x/design/c/:id/export`
    pub async fn export_design(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        format: &str,
        viewport: Option<&str>,
    ) -> Result<DesignExportResponse, ProtocolError> {
        self.export_design_with_options(conv_id, artifact_id, version, format, viewport, None, None)
            .await
    }

    /// POST `/api/x/design/c/:id/export` with optional tweaks and deck slide number (1-based).
    #[allow(clippy::too_many_arguments)]
    pub async fn export_design_with_options(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        format: &str,
        viewport: Option<&str>,
        tweaks: Option<&Value>,
        slide: Option<u32>,
    ) -> Result<DesignExportResponse, ProtocolError> {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        map.insert("format".to_string(), Value::String(format.to_string()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        if let Some(tw) = tweaks.filter(|v| v.as_object().is_some_and(|o| !o.is_empty())) {
            map.insert("tweaks".to_string(), tw.clone());
        }
        if let Some(s) = slide.filter(|s| format == "png" && *s >= 1) {
            map.insert("slide".to_string(), Value::Number(s.into()));
        }
        self.post_json_long(
            &format!("/api/x/design/c/{conv_id}/export"),
            &Value::Object(map),
        )
        .await
    }

    /// GET `/api/x/design/c/:id/system`
    pub async fn get_design_system(
        &self,
        conv_id: ConversationId,
    ) -> Result<DesignSystemResponse, ProtocolError> {
        self.get_design_system_with_revision(conv_id, None).await
    }

    /// GET `/api/x/design/c/:id/system` with an optional `?revision=` query (X-325).
    /// When the revision matches the server's current system, the server answers
    /// `{ "unchanged": true, "revision": "..." }`.
    pub async fn get_design_system_with_revision(
        &self,
        conv_id: ConversationId,
        revision: Option<&str>,
    ) -> Result<DesignSystemResponse, ProtocolError> {
        match revision.map(str::trim).filter(|r| !r.is_empty()) {
            Some(rev) => {
                self.get_json_with_pocket_header(&format!(
                    "/api/x/design/c/{conv_id}/system?revision={}",
                    percent_encode_segment(rev)
                ))
                .await
            }
            None => {
                self.get_json_with_pocket_header(&format!("/api/x/design/c/{conv_id}/system"))
                    .await
            }
        }
    }

    /// POST `/api/x/design/c/:id/system/check`
    pub async fn check_design(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        viewport: Option<&str>,
        color_scheme: Option<&str>,
    ) -> Result<DesignCheckResponse, ProtocolError> {
        self.check_design_in_mode(conv_id, artifact_id, version, viewport, color_scheme, None)
            .await
    }

    pub async fn check_design_in_mode(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        viewport: Option<&str>,
        color_scheme: Option<&str>,
        mode: Option<&str>,
    ) -> Result<DesignCheckResponse, ProtocolError> {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        if let Some(scheme) = color_scheme {
            map.insert("colorScheme".to_string(), Value::String(scheme.to_string()));
        }
        if let Some(mode) = mode {
            map.insert("mode".to_string(), Value::String(mode.to_string()));
        }
        self.post_json_long(
            &format!("/api/x/design/c/{conv_id}/system/check"),
            &Value::Object(map),
        )
        .await
    }

    /// POST `/api/x/design/c/:id/system/fix`
    pub async fn fix_design(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        viewport: Option<&str>,
        color_scheme: Option<&str>,
    ) -> Result<DesignFixResponse, ProtocolError> {
        self.fix_design_in_mode(conv_id, artifact_id, version, viewport, color_scheme, None)
            .await
    }

    pub async fn fix_design_in_mode(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        viewport: Option<&str>,
        color_scheme: Option<&str>,
        mode: Option<&str>,
    ) -> Result<DesignFixResponse, ProtocolError> {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        map.insert("key".to_string(), Value::String(Self::new_request_id()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        if let Some(scheme) = color_scheme {
            map.insert("colorScheme".to_string(), Value::String(scheme.to_string()));
        }
        if let Some(mode) = mode {
            map.insert("mode".to_string(), Value::String(mode.to_string()));
        }
        self.post_json_long(
            &format!("/api/x/design/c/{conv_id}/system/fix"),
            &Value::Object(map),
        )
        .await
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DesignDocsBody {
    key: String,
}

impl PocketClient {
    /// POST `/api/x/design/c/:id/system`: saves a change. Set `base_revision` to refuse a save over a newer system.
    pub async fn save_design_system(
        &self,
        conv_id: ConversationId,
        change: &DesignSystemChange,
    ) -> Result<DesignSystemSaveResponse, ProtocolError> {
        self.post_json(&format!("/api/x/design/c/{conv_id}/system"), change)
            .await
    }

    /// POST `/api/x/design/c/:id/system/docs`: publishes the documentation page as an artifact.
    pub async fn publish_design_system_docs(
        &self,
        conv_id: ConversationId,
    ) -> Result<DesignSystemDocsResponse, ProtocolError> {
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/system/docs"),
            &DesignDocsBody {
                key: Self::new_request_id(),
            },
        )
        .await
    }

    /// POST `/api/x/design/c/:id/system/export`: writes a zip of the compiled tokens to the session's folder.
    pub async fn export_design_system(
        &self,
        conv_id: ConversationId,
    ) -> Result<DesignSystemExportResponse, ProtocolError> {
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/system/export"),
            &EmptyBody {},
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::{mock, mock_with};
    use futures_util::StreamExt;
    use serde_json::json;

    const SESSION: &str = "abc0123456789def";
    const SESSIONS: &str = "/api/x/design/c/12/render/sessions";

    fn session_frame() -> Value {
        json!({
            "sessionId": SESSION, "capabilities": "edit", "seq": 0,
            "renderKey": "rnd:1", "revision": "art:1", "scroll": {"x": 0, "y": 1},
            "artifact": {"id": "card", "version": 2},
            "frame": {"mime": "image/png", "encoding": "base64", "data": "AA==", "bytes": 1,
                      "width": 780, "height": 1688, "cssWidth": 390, "cssHeight": 844, "scale": 2},
            "geometry": [{"selector":"h1"}], "geometryTruncated": false,
            "textBlocks": [{"text":"Title"}], "textBlocksTruncated": true,
            "errors": [], "failedRequests": []
        })
    }

    #[tokio::test]
    async fn session_create_keeps_artifact_options_and_omits_snapshot_flags() {
        let request = DesignRenderRequest {
            id: Some("card".into()),
            version: Some(2),
            viewport: "mobile".into(),
            scale: 2.0,
            color_scheme: "dark".into(),
            mode: Some("night".into()),
            page: Some("pitch.html".into()),
            slide: Some(3),
            tweaks: Some(json!({"name":"a & b"})),
            check: true,
            full_page: true,
            ..Default::default()
        };
        for (present, capability) in [(true, "present"), (false, "edit")] {
            let mut response = session_frame();
            response["capabilities"] = capability.into();
            let (client, handle) = mock_with(
                "200 OK",
                "application/json",
                response.to_string().into_bytes(),
            )
            .await;
            let frame = client
                .create_design_session(12, &request, present)
                .await
                .unwrap();
            handle.await.unwrap().assert_call("POST", SESSIONS, Some(json!({
                "id":"card", "version":2, "viewport":"mobile", "scale":2.0, "colorScheme":"dark",
                "mode":"night", "page":"pitch.html", "slide":3, "tweaks":{"name":"a & b"},
                "capabilities":capability
            })));
            assert_eq!(frame.session_id, SESSION);
            assert_eq!(frame.capabilities, capability);
            assert_eq!(frame.seq, 0);
            assert_eq!(frame.snapshot.artifact.unwrap()["id"], "card");
            assert_eq!(frame.snapshot.geometry[0].selector, "h1");
            assert!(frame.snapshot.text_blocks_truncated);
            assert!(frame.result.is_null());
        }
    }

    #[tokio::test]
    async fn session_poll_distinguishes_no_cursor_from_unchanged_at_zero() {
        let (client, handle) = mock_with(
            "200 OK",
            "application/json",
            session_frame().to_string().into_bytes(),
        )
        .await;
        let frame = client
            .poll_design_session(12, SESSION, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(frame.snapshot.render_key, "rnd:1");
        let call = handle.await.unwrap();
        call.assert_call("GET", &format!("{SESSIONS}/{SESSION}/frame"), None);
        assert!(call.has_header("x-pocket: 1"));

        let (client, handle) = mock_with("204 No Content", "application/json", vec![]).await;
        assert!(
            client
                .poll_design_session(12, SESSION, Some(0))
                .await
                .unwrap()
                .is_none()
        );
        handle.await.unwrap().assert_call(
            "GET",
            &format!("{SESSIONS}/{SESSION}/frame?since=0"),
            None,
        );
    }

    #[tokio::test]
    async fn session_command_sets_revision_and_decodes_a_sparse_frame() {
        let (client, handle) = mock(r#"{
            "ok":true,"seq":2,"revision":"art:1:r1","renderKey":"rnd:2",
            "result":{"target":{"selector":"h1"}},"scroll":{"x":4,"y":5},
            "frame":{"mime":"image/png","encoding":"base64","data":"AA==","bytes":1,"width":780,"height":1688,"cssWidth":390,"cssHeight":844}
        }"#).await;
        let command = json!({"type":"pick", "point":{"x":4,"y":3}, "expectedRevision":"old"});
        let frame = client
            .command_design_session(12, SESSION, &command, "art:1")
            .await
            .unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            &format!("{SESSIONS}/{SESSION}/commands"),
            Some(json!({"type":"pick", "point":{"x":4,"y":3}, "expectedRevision":"art:1"})),
        );
        assert_eq!(frame.seq, 2);
        assert_eq!(frame.session_id, SESSION);
        assert!(frame.capabilities.is_empty());
        assert_eq!(frame.snapshot.revision, "art:1:r1");
        assert_eq!(frame.snapshot.scroll.y, 5.0);
        assert_eq!(frame.snapshot.frame.data, "AA==");
        assert!(frame.snapshot.geometry.is_empty());
        assert!(frame.snapshot.artifact.is_none());
        assert_eq!(frame.result["target"]["selector"], "h1");

        let (client, handle) = mock_with(
            "409 Conflict",
            "application/json",
            br#"{"error":"Stale revision"}"#.to_vec(),
        )
        .await;
        assert!(
            matches!(client.command_design_session(12, SESSION, &json!({"command":command}), "art:2").await,
            Err(ProtocolError::Api {status:409, message}) if message == "Stale revision")
        );
        assert_eq!(
            handle.await.unwrap().body_json()["expectedRevision"],
            "art:2"
        );
    }

    #[tokio::test]
    async fn session_bridge_and_stop_use_separate_routes() {
        let (client, handle) = mock(r#"{"ok":true,"op":"state-set","at":42}"#).await;
        let body = json!({"op":"state-set", "schema":"v1", "state":{"count":2}});
        let saved = client
            .bridge_design_session(12, SESSION, &body)
            .await
            .unwrap();
        assert_eq!(saved["at"], 42);
        handle.await.unwrap().assert_call(
            "POST",
            &format!("{SESSIONS}/{SESSION}/bridge"),
            Some(body),
        );

        let (client, handle) = mock(r#"{"ok":true,"closed":true,"reason":"stopped"}"#).await;
        client.stop_design_session(12, SESSION).await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("DELETE", &format!("{SESSIONS}/{SESSION}"), None);
    }

    #[tokio::test]
    async fn session_events_resume_and_accept_a_full_size_png_then_control_events() {
        let mut body = b": connected seq=5\r\n\r\n".to_vec();
        let mut write_event = |seq: u64, kind: &str, mut event: Value| {
            event["sessionId"] = SESSION.into();
            event["type"] = kind.into();
            event["seq"] = seq.into();
            event["revision"] = "art:2".into();
            event["renderKey"] = "rnd:2".into();
            event["at"] = 11.into();
            body.extend_from_slice(format!("id: {seq}\nevent: {kind}\ndata: ").as_bytes());
            serde_json::to_writer(&mut body, &event).unwrap();
            body.extend_from_slice(b"\n\n: ping\n\n");
        };
        let mut frame = json!({"frame":{"bytes":MAX_SESSION_PNG_BYTES}});
        frame["frame"]["data"] = "A".repeat(MAX_SESSION_BASE64_BYTES).into();
        write_event(6, "frame", frame);
        write_event(7, "follow-up", json!({"text":"Hello!"}));
        write_event(8, "closed", json!({"reason":"idle"}));
        let (client, handle) = mock_with("200 OK", "text/event-stream; charset=utf-8", body).await;
        let mut events = client
            .stream_design_session(12, SESSION, Some(5))
            .await
            .unwrap();
        let frame = events.next().await.unwrap().unwrap();
        assert_eq!(frame.kind, "frame");
        assert_eq!(frame.seq, 6);
        assert_eq!(
            frame.payload["frame"]["data"].as_str().unwrap().len(),
            MAX_SESSION_BASE64_BYTES
        );
        let follow_up = events.next().await.unwrap().unwrap();
        assert_eq!(follow_up.kind, "follow-up");
        assert_eq!(follow_up.payload["text"], "Hello!");
        let close = events.next().await.unwrap().unwrap();
        assert_eq!(close.kind, "closed");
        assert_eq!(close.payload["reason"], "idle");
        assert!(events.next().await.is_none());
        let call = handle.await.unwrap();
        call.assert_call("GET", &format!("{SESSIONS}/{SESSION}/events?since=5"), None);
        assert!(call.has_header("x-pocket: 1"));
    }

    #[tokio::test]
    async fn session_rejects_oversized_frames_and_reports_stream_errors() {
        let mut frame = session_frame();
        frame["frame"]["bytes"] = (MAX_SESSION_PNG_BYTES + 1).into();
        let (client, handle) =
            mock_with("200 OK", "application/json", frame.to_string().into_bytes()).await;
        assert!(matches!(
            client.poll_design_session(12, SESSION, None).await,
            Err(ProtocolError::TooLarge {
                limit: MAX_SESSION_PNG_BYTES
            })
        ));
        handle.await.unwrap();
        frame["type"] = "frame".into();
        frame["at"] = 123.into();
        let (client, handle) = mock_with(
            "200 OK",
            "text/event-stream",
            format!("data: {frame}\n\n").into_bytes(),
        )
        .await;
        let mut events = client
            .stream_design_session(12, SESSION, None)
            .await
            .unwrap();
        assert!(matches!(
            events.next().await,
            Some(Err(ProtocolError::TooLarge {
                limit: MAX_SESSION_PNG_BYTES
            }))
        ));
        handle
            .await
            .unwrap()
            .assert_call("GET", &format!("{SESSIONS}/{SESSION}/events"), None);

        let (client, handle) = mock_with(
            "410 Gone",
            "application/json",
            br#"{"error":"closed"}"#.to_vec(),
        )
        .await;
        assert!(matches!(
            client.stream_design_session(12, SESSION, None).await,
            Err(ProtocolError::Api { status: 410, .. })
        ));
        handle.await.unwrap();
    }

    #[tokio::test]
    async fn session_rejects_non_artifact_create_non_visual_commands_and_invalid_segments() {
        let (client, handle) = mock("{}").await;
        let request = DesignRenderRequest {
            component: Some(json!({"slug":"button"})),
            ..Default::default()
        };
        assert!(matches!(
            client.create_design_session(12, &request, false).await,
            Err(ProtocolError::Api { status: 400, .. })
        ));
        for body in [Value::Null, json!({"type":"stop"})] {
            assert!(matches!(
                client
                    .command_design_session(12, SESSION, &body, "art:1")
                    .await,
                Err(ProtocolError::Api { status: 400, .. })
            ));
        }
        for id in [
            "",
            "..",
            "a123456789012345/..",
            "a123456789012345%2F",
            "a123456789012345?",
            "a123456789012345#",
        ] {
            assert!(matches!(
                client.stop_design_session(12, id).await,
                Err(ProtocolError::InvalidPathSegment(_))
            ));
        }
        assert!(!handle.is_finished());
        handle.abort();
    }

    fn render_spec(call: crate::client::test_support::Captured, route: &str) -> Value {
        call.assert_call("GET", &call.target, None);
        assert!(call.has_header("x-pocket: 1"));
        let url = Url::parse(&format!("http://localhost{}", call.target)).unwrap();
        assert_eq!(url.path(), format!("/api/x/design/c/12/render/{route}"));
        let pairs: Vec<_> = url.query_pairs().collect();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].0, "spec");
        serde_json::from_str(&pairs[0].1).unwrap()
    }

    #[tokio::test]
    async fn snapshot_sends_one_spec_and_preserves_geometry() {
        let (client, handle) = mock(r#"{
            "renderKey":"rnd:1", "revision":"art:2", "scroll":{"x":0,"y":1},
            "frame":{"mime":"image/png","encoding":"base64","data":"AA==","bytes":1,"width":780,"height":1688,"cssWidth":390,"cssHeight":844},
            "geometry":[{"pid":"p1","selector":"h1"}],"geometryTruncated":false,
            "textBlocks":[{"text":"Title"}],"textBlocksTruncated":true,
            "check":{"findings":[{"rect":{"x":3},"elements":[{"tag":"h1"}]}]},
            "errors":[], "failedRequests":[]
        }"#).await;
        let request = DesignRenderRequest {
            id: Some("card".into()),
            viewport: "mobile".into(),
            scale: 2.0,
            color_scheme: "light".into(),
            tweaks: Some(json!({"label":"a & b?+"})),
            check: true,
            ..Default::default()
        };
        let result = client.get_design_snapshot(12, &request).await.unwrap();
        assert_eq!(
            render_spec(handle.await.unwrap(), "snapshot"),
            json!({"id":"card","viewport":"mobile","scale":2.0,"colorScheme":"light","check":true,"fullPage":false,"tweaks":{"label":"a & b?+"}})
        );
        assert_eq!(result.frame.css_width, 390);
        assert_eq!(result.geometry[0].pid.as_deref(), Some("p1"));
        assert_eq!(result.text_blocks[0].text, "Title");
        assert!(result.text_blocks_truncated);
        let report = result.check.unwrap();
        assert_eq!(report.findings[0].rect, Some(json!({"x":3})));
        assert_eq!(report.findings[0].elements[0]["tag"], "h1");
    }

    #[tokio::test]
    async fn component_hit_omits_snapshot_fields() {
        let (client,handle)=mock(r#"{"renderKey":"rnd:a","revision":"cmp:b","point":{"x":1.5,"y":2},"scroll":{"x":0,"y":0},"target":null,"textBlock":{"selector":"p"}}"#).await;
        let req = DesignRenderRequest {
            component: Some(json!({"slug":"card"})),
            viewport: "tablet".into(),
            scale: 1.0,
            color_scheme: "dark".into(),
            check: true,
            full_page: true,
            ..Default::default()
        };
        let point = DesignPoint { x: 1.5, y: 2.0 };
        let hit = client.get_design_hit_test(12, &req, point).await.unwrap();
        assert_eq!(
            render_spec(handle.await.unwrap(), "hit-test"),
            json!({"component":{"slug":"card"},"point":point,"viewport":"tablet","scale":1.0,"colorScheme":"dark"})
        );
        assert!(hit.target.is_none());
        assert_eq!(hit.text_block.unwrap().selector, "p");
    }

    #[tokio::test]
    async fn render_limits_spec_and_redacts_echoed_url() {
        let (client, handle) = crate::client::test_support::mock_with(
            "403 Forbidden",
            "text/plain",
            b"denied /render/snapshot?spec=private".to_vec(),
        )
        .await;
        let mut req = DesignRenderRequest {
            id: Some("private".into()),
            tweaks: Some(json!("🥑".repeat(8192))),
            ..Default::default()
        };
        assert!(matches!(
            client.get_design_snapshot(12, &req).await,
            Err(ProtocolError::Api { status: 400, .. })
        ));
        req.tweaks = None;
        let err = client.get_design_snapshot(12, &req).await.unwrap_err();
        handle.await.unwrap();
        assert!(matches!(err, ProtocolError::Api { status: 403, .. }));
        assert!(!err.to_string().contains("private"));
    }

    #[tokio::test]
    async fn design_comment_posts_picked_target_or_selector_fallback() {
        let (client, handle) = mock("{}").await;
        let target = json!({"selector":"p","pid":"p1","tag":"p","text":"Title","html":"<p>Title</p>","rect":{"x":1},"styles":{"color":"red"}});
        client
            .add_design_comment_at(
                12,
                "card",
                1,
                "note",
                &serde_json::from_value(target.clone()).unwrap(),
            )
            .await
            .unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/design/c/12/designs/card/comments",
            Some(json!({"version":1,"text":"note","target":target})),
        );
        let (client, handle) = mock("{}").await;
        client
            .add_design_comment(12, "card", 1, "note", Some(" "))
            .await
            .unwrap();
        let body = handle.await.unwrap().body_json();
        assert_eq!(body["target"]["selector"], "body");
        assert!(body["target"].get("pid").is_none());
    }

    #[tokio::test]
    async fn save_design_system_sends_change_with_base_revision() {
        let (client, handle) = mock(
            r#"{ "ok": true, "legacy": null,
                 "system": { "name": "Pocket UI", "modes": ["light", "dark"], "tokens": [], "components": [],
                             "guidelines": "", "problems": [], "revision": "rev2" } }"#,
        )
        .await;
        let change = DesignSystemChange {
            set: vec![DesignTokenSet {
                mode: "light".into(),
                token: "color.brand".into(),
                value: json!("#e85d3c"),
            }],
            remove: Some(vec![DesignTokenRef {
                mode: "dark".into(),
                token: "color.brand".into(),
            }]),
            modes: Some(HashMap::from([
                ("contrast".to_string(), true),
                ("old".to_string(), false),
            ])),
            guidelines: None,
            base_revision: Some("rev1".into()),
        };
        let resp = client.save_design_system(12, &change).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/design/c/12/system",
            Some(json!({
                "set": [{ "mode": "light", "token": "color.brand", "value": "#e85d3c" }],
                "remove": [{ "mode": "dark", "token": "color.brand" }],
                "modes": { "contrast": {}, "old": null },
                "baseRevision": "rev1"
            })),
        );
        assert!(resp.ok);
        assert_eq!(resp.system.unwrap().name, "Pocket UI");
    }

    #[tokio::test]
    async fn save_design_system_decodes_refusal() {
        let (client, handle) = mock(
            r#"{ "ok": false, "error": "Bad token", "problems": [{ "level": "error", "message": "x" }] }"#,
        )
        .await;
        let change = DesignSystemChange {
            guidelines: Some("Be calm.".into()),
            ..DesignSystemChange::default()
        };
        let resp = client.save_design_system(12, &change).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/design/c/12/system",
            Some(json!({ "guidelines": "Be calm." })),
        );
        assert!(!resp.ok);
        assert_eq!(resp.error.as_deref(), Some("Bad token"));
        assert_eq!(resp.problems.len(), 1);
    }

    #[tokio::test]
    async fn publish_design_system_docs_sends_a_key() {
        let (client, handle) = mock(r#"{ "id": "design-system", "version": 3 }"#).await;
        let resp = client.publish_design_system_docs(12).await.unwrap();
        let call = handle.await.unwrap();
        assert_eq!(call.method, "POST");
        assert_eq!(call.target, "/api/x/design/c/12/system/docs");
        assert!(call.has_header("x-pocket: 1"));
        let key = call.body_json()["key"].as_str().unwrap().to_string();
        assert!(key.len() >= 8 && key.len() <= 64);
        assert!(
            key.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(resp.id, "design-system");
        assert_eq!(resp.version, 3);
    }

    #[tokio::test]
    async fn export_design_system_posts_empty_body() {
        let (client, handle) = mock(
            r#"{ "path": "/w/exports/pocket-ui-tokens.zip", "relative": "exports/pocket-ui-tokens.zip",
                 "name": "pocket-ui-tokens.zip", "size": 2048 }"#,
        )
        .await;
        let resp = client.export_design_system(12).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/design/c/12/system/export",
            Some(json!({})),
        );
        assert_eq!(resp.relative, "exports/pocket-ui-tokens.zip");
        assert_eq!(resp.size, 2048);
    }

    #[tokio::test]
    async fn get_design_system_with_revision_sends_query_and_decodes_unchanged() {
        let (client, handle) = mock(r#"{ "unchanged": true, "revision": "rev-abc" }"#).await;
        let resp = client
            .get_design_system_with_revision(12, Some("rev-abc"))
            .await
            .unwrap();
        let call = handle.await.unwrap();
        assert_eq!(call.method, "GET");
        assert_eq!(call.target, "/api/x/design/c/12/system?revision=rev-abc");
        assert!(call.has_header("x-pocket: 1"));
        assert!(resp.unchanged);
        assert!(resp.system.is_none());
        assert_eq!(resp.revision.as_deref(), Some("rev-abc"));
    }

    #[tokio::test]
    async fn export_design_with_options_sends_tweaks_slide_and_wxh_viewport() {
        let (client, handle) = mock(
            r#"{ "path": "/w/exports/deck-v2.png", "relative": "exports/deck-v2.png",
                 "name": "deck-v2.png", "size": 4096 }"#,
        )
        .await;
        let tweaks = json!({ "--accent": "#e85d3c", "density": 12 });
        let resp = client
            .export_design_with_options(
                12,
                "deck",
                Some(2),
                "png",
                Some("844x390"),
                Some(&tweaks),
                Some(3),
            )
            .await
            .unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/design/c/12/export",
            Some(json!({
                "id": "deck",
                "format": "png",
                "version": 2,
                "viewport": "844x390",
                "tweaks": { "--accent": "#e85d3c", "density": 12 },
                "slide": 3
            })),
        );
        assert_eq!(resp.name, "deck-v2.png");
    }
}
