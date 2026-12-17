use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelAutoCompactResponse {
    #[serde(default)]
    model_auto_compact_at: HashMap<String, u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubagentModelsResponse {
    #[serde(default)]
    subagent_models: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelAutoCompactBody<'a> {
    model: &'a str,
    tokens: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubagentModelBody<'a> {
    model: &'a str,
    allowed: bool,
}

impl PocketClient {
    /// POST `/api/model-auto-compact`
    pub async fn set_model_auto_compact(
        &self,
        model: &str,
        tokens: Option<u64>,
    ) -> Result<HashMap<String, u64>, ProtocolError> {
        let resp: ModelAutoCompactResponse = self
            .post_json(
                "/api/model-auto-compact",
                &ModelAutoCompactBody { model, tokens },
            )
            .await?;
        Ok(resp.model_auto_compact_at)
    }

    /// POST `/api/settings` with a single-key JSON object `{ key: value }`
    pub async fn update_setting(&self, key: &str, value: Value) -> Result<(), ProtocolError> {
        let mut map = serde_json::Map::with_capacity(1);
        map.insert(key.to_string(), value);
        let _: Value = self.post_json("/api/settings", &Value::Object(map)).await?;
        Ok(())
    }

    /// POST `/api/subagent-models`
    pub async fn set_subagent_model(
        &self,
        model: &str,
        allowed: bool,
    ) -> Result<Vec<String>, ProtocolError> {
        let resp: SubagentModelsResponse = self
            .post_json(
                "/api/subagent-models",
                &SubagentModelBody { model, allowed },
            )
            .await?;
        Ok(resp.subagent_models)
    }

    /// GET `/api/classifier-models`
    pub async fn get_classifier_models(&self) -> Result<Vec<ClassifierModelOption>, ProtocolError> {
        self.get_json("/api/classifier-models").await
    }

    /// GET `/api/theme`
    pub async fn get_desktop_theme(&self) -> Result<DesktopThemeResponse, ProtocolError> {
        self.get_json("/api/theme").await
    }
}
