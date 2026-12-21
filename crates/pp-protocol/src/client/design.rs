use super::*;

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
    use crate::client::test_support::mock;
    use serde_json::json;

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
