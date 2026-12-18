use super::*;

impl PocketClient {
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
        self.get_json_with_pocket_header(&format!(
            "/api/x/design/c/{conv_id}/designs/{encoded}"
        ))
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
        let encoded = percent_encode_segment(artifact_id);
        let sel = selector
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("body");
        let body = serde_json::json!({
            "version": version,
            "text": text,
            "target": {
                "selector": sel,
                "tag": "",
                "text": "",
                "html": "",
                "rect": { "x": 0, "y": 0, "width": 0, "height": 0 },
                "styles": {}
            }
        });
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
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        map.insert("format".to_string(), Value::String(format.to_string()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        self.post_json_long(&format!("/api/x/design/c/{conv_id}/export"), &Value::Object(map))
            .await
    }

    /// GET `/api/x/design/c/:id/system`
    pub async fn get_design_system(
        &self,
        conv_id: ConversationId,
    ) -> Result<DesignSystemResponse, ProtocolError> {
        self.get_json_with_pocket_header(&format!("/api/x/design/c/{conv_id}/system"))
            .await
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
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        if let Some(scheme) = color_scheme {
            map.insert(
                "colorScheme".to_string(),
                Value::String(scheme.to_string()),
            );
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
            map.insert(
                "colorScheme".to_string(),
                Value::String(scheme.to_string()),
            );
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
}
