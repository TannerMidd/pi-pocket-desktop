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
        self.post_json(&format!("/api/x/design/c/{conv_id}/export"), &Value::Object(map))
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
        self.post_json(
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
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/system/fix"),
            &Value::Object(map),
        )
        .await
    }
}
