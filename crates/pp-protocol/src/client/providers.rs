use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlowIdResponse {
    flow_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderLoginBody<'a> {
    #[serde(rename = "type")]
    login_type: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthPromptAnswerBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cancel: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateCustomProviderBody<'a> {
    name: &'a str,
    base_url: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    no_key: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshUsageBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionBudgetBody {
    session: ConversationId,
    budget: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PersonBudgetBody<'a> {
    person: &'a str,
    budget: Option<f64>,
}

impl PocketClient {
    /// GET `/api/providers`
    pub async fn get_providers(&self) -> Result<Vec<ProviderRow>, ProtocolError> {
        self.get_json("/api/providers").await
    }

    /// POST `/api/providers/:id/login`
    pub async fn provider_login(
        &self,
        provider_id: &str,
        login_type: &str,
    ) -> Result<String, ProtocolError> {
        let encoded_id = percent_encode_segment(provider_id);
        let resp: FlowIdResponse = self
            .post_json(
                &format!("/api/providers/{encoded_id}/login"),
                &ProviderLoginBody { login_type },
            )
            .await?;
        Ok(resp.flow_id)
    }

    /// POST `/api/providers/:id/logout`
    pub async fn provider_logout(&self, provider_id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(provider_id);
        let _: Value = self
            .post_json(&format!("/api/providers/{encoded_id}/logout"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/auth/:flowId/:promptId`
    pub async fn answer_auth_prompt(
        &self,
        flow_id: &str,
        prompt_id: &str,
        value: Option<&str>,
        cancel: bool,
    ) -> Result<(), ProtocolError> {
        let encoded_flow = percent_encode_segment(flow_id);
        let encoded_prompt = percent_encode_segment(prompt_id);
        let _: Value = self
            .post_json(
                &format!("/api/auth/{encoded_flow}/{encoded_prompt}"),
                &AuthPromptAnswerBody { value, cancel },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/auth/:flowId/cancel`
    pub async fn cancel_auth_flow(&self, flow_id: &str) -> Result<(), ProtocolError> {
        let encoded_flow = percent_encode_segment(flow_id);
        let _: Value = self
            .post_json(&format!("/api/auth/{encoded_flow}/cancel"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/models/refresh`
    pub async fn refresh_models(&self) -> Result<ModelRefreshResult, ProtocolError> {
        self.post_json("/api/models/refresh", &EmptyBody {}).await
    }

    /// GET `/api/custom-providers`
    pub async fn get_custom_providers(&self) -> Result<Vec<CustomProviderRow>, ProtocolError> {
        self.get_json("/api/custom-providers").await
    }

    /// POST `/api/custom-providers`
    pub async fn create_custom_provider(
        &self,
        name: &str,
        base_url: &str,
        api_key: Option<&str>,
        no_key: bool,
    ) -> Result<CustomProviderRow, ProtocolError> {
        self.post_json(
            "/api/custom-providers",
            &CreateCustomProviderBody {
                name,
                base_url,
                api_key,
                no_key,
            },
        )
        .await
    }

    /// DELETE `/api/custom-providers/:id`
    pub async fn delete_custom_provider(&self, id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        let _: Value = self
            .delete_json(&format!("/api/custom-providers/{encoded_id}"))
            .await?;
        Ok(())
    }

    /// GET `/api/usage`
    pub async fn get_usage(&self) -> Result<UsageSnapshot, ProtocolError> {
        self.get_json("/api/usage").await
    }

    /// POST `/api/usage/refresh`
    pub async fn refresh_usage(
        &self,
        provider: Option<&str>,
    ) -> Result<UsageRefreshResult, ProtocolError> {
        self.post_json("/api/usage/refresh", &RefreshUsageBody { provider })
            .await
    }

    /// GET `/api/spend`
    pub async fn get_spend(&self) -> Result<SpendSummary, ProtocolError> {
        self.get_json("/api/spend").await
    }

    /// POST `/api/spend` (session budget)
    pub async fn set_session_budget(
        &self,
        session: ConversationId,
        budget: Option<f64>,
    ) -> Result<SpendSummary, ProtocolError> {
        self.post_json("/api/spend", &SessionBudgetBody { session, budget })
            .await
    }

    /// POST `/api/spend` (person budget)
    pub async fn set_person_budget(
        &self,
        person: &str,
        budget: Option<f64>,
    ) -> Result<SpendSummary, ProtocolError> {
        self.post_json("/api/spend", &PersonBudgetBody { person, budget })
            .await
    }

    // ── area: protocol ──

    /// POST `/api/models/refresh`, with what the refresh found (owner only).
    pub async fn refresh_models_report(&self) -> Result<ModelRefreshResult, ProtocolError> {
        self.refresh_models().await
    }

    /// POST `/api/custom-providers` with models (owner only).
    pub async fn create_custom_provider_with(
        &self,
        input: &CustomProviderInput,
    ) -> Result<CustomProviderRow, ProtocolError> {
        self.post_json("/api/custom-providers", input).await
    }

    /// PUT `/api/custom-providers/:id`: change an endpoint; fields left out stay as they are (owner only).
    pub async fn update_custom_provider(
        &self,
        id: &str,
        input: &CustomProviderInput,
    ) -> Result<CustomProviderRow, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.put_json(&format!("/api/custom-providers/{encoded_id}"), input)
            .await
    }

    /// POST `/api/custom-providers/discover`: the models an endpoint lists (owner only). With no `api_key`,
    /// `saved_id` names a saved endpoint whose stored key to use.
    pub async fn discover_custom_models(
        &self,
        base_url: &str,
        api_key: Option<&str>,
        saved_id: Option<&str>,
    ) -> Result<Vec<ListedModel>, ProtocolError> {
        let resp: DiscoverResponse = self
            .post_json(
                "/api/custom-providers/discover",
                &DiscoverBody {
                    base_url,
                    api_key,
                    id: saved_id,
                },
            )
            .await?;
        Ok(resp.models)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverBody<'a> {
    base_url: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverResponse {
    #[serde(default)]
    models: Vec<ListedModel>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::mock;
    use serde_json::json;

    const ENDPOINT: &str = r#"{"id":"lab","name":"Lab","baseUrl":"http://gpu:8000/v1","key":"stored","models":[{"id":"qwen","images":false,"thinking":[{"level":"off","value":""},{"level":"high","value":"high"}],"contextWindow":32768,"maxTokens":null,"cost":null}]}"#;

    #[tokio::test]
    async fn refresh_models_report_keeps_the_result() {
        let (client, server) = mock(
            r#"{"added":2,"removed":1,"total":40,"errors":[{"provider":"openrouter","message":"timed out"}]}"#,
        )
        .await;
        let found = client.refresh_models_report().await.unwrap();
        assert_eq!((found.added, found.removed, found.total), (2, 1, 40));
        assert!(!found.offline);
        assert_eq!(found.errors[0].provider, "openrouter");
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/models/refresh", Some(json!({})));
    }

    #[tokio::test]
    async fn b112d_p162_refresh_models_parses_result() {
        let (client, server) = mock(
            r#"{"added":3,"removed":2,"total":25,"offline":true,"errors":[{"provider":"anthropic","message":"rate limited"}]}"#,
        )
        .await;
        let result = client.refresh_models().await.unwrap();
        assert_eq!(result.added, 3);
        assert_eq!(result.removed, 2);
        assert_eq!(result.total, 25);
        assert!(result.offline);
        assert_eq!(result.errors.len(), 1);
        assert_eq!(result.errors[0].provider, "anthropic");
        assert_eq!(result.errors[0].message, "rate limited");
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/models/refresh", Some(json!({})));
    }

    #[tokio::test]
    async fn custom_provider_create_update_and_discover() {
        let input = CustomProviderInput {
            name: Some("Lab".into()),
            base_url: Some("http://gpu:8000/v1".into()),
            api_key: Some("sk-secret".into()),
            models: Some(vec![CustomModelInput {
                id: "qwen".into(),
                context_window: Some(Some(32768)),
                thinking: Some(None),
                ..CustomModelInput::default()
            }]),
            ..CustomProviderInput::default()
        };
        assert!(!format!("{input:?}").contains("sk-secret"));

        let (client, server) = mock(ENDPOINT).await;
        let made = client.create_custom_provider_with(&input).await.unwrap();
        assert_eq!(made.id, "lab");
        let models = made.model_infos();
        assert_eq!(models[0].context_window, Some(32768));
        assert_eq!(models[0].thinking.as_ref().map(Vec::len), Some(2));
        server.await.unwrap().assert_call(
            "POST",
            "/api/custom-providers",
            Some(json!({
                "name": "Lab",
                "baseUrl": "http://gpu:8000/v1",
                "apiKey": "sk-secret",
                "models": [{"id": "qwen", "contextWindow": 32768, "thinking": null}]
            })),
        );

        let (client, server) = mock(ENDPOINT).await;
        let change = CustomProviderInput {
            name: Some("Lab 2".into()),
            ..CustomProviderInput::default()
        };
        client.update_custom_provider("lab", &change).await.unwrap();
        server.await.unwrap().assert_call(
            "PUT",
            "/api/custom-providers/lab",
            Some(json!({"name": "Lab 2"})),
        );

        let (client, server) =
            mock(r#"{"models":[{"id":"qwen","contextWindow":32768},{"id":"llama"}]}"#).await;
        let listed = client
            .discover_custom_models("http://gpu:8000/v1", None, Some("lab"))
            .await
            .unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[1].context_window, None);
        server.await.unwrap().assert_call(
            "POST",
            "/api/custom-providers/discover",
            Some(json!({"baseUrl": "http://gpu:8000/v1", "id": "lab"})),
        );
    }

    #[tokio::test]
    async fn refresh_usage_parses_outcome_cooldown_and_holds() {
        let payload = r#"{
            "at": 1797500000000,
            "providers": [
                {
                    "id": "anthropic",
                    "name": "Anthropic",
                    "kind": "subscription",
                    "status": "reported",
                    "asOf": 1797500000000,
                    "refreshable": true,
                    "windows": [
                        {
                            "id": "5h",
                            "tag": "5h",
                            "label": "5-hour window",
                            "left": 41,
                            "resetAt": 1797518000000,
                            "state": "ok"
                        },
                        {
                            "id": "7d_sonnet",
                            "tag": "7d",
                            "label": "Weekly window (Sonnet)",
                            "left": 0,
                            "tiny": true,
                            "resetAt": 1797900000000,
                            "model": "sonnet",
                            "state": "low"
                        }
                    ],
                    "held": {
                        "until": 1797503600000,
                        "reason": "Rate limited"
                    },
                    "modelHolds": [
                        {
                            "modelId": "claude-opus-4-6",
                            "until": 1797507200000,
                            "reason": "Opus limit"
                        }
                    ]
                }
            ],
            "refreshed": ["anthropic"],
            "cooldownMs": 45000,
            "failed": ["openai-codex"]
        }"#;

        let (client, server) = mock(payload).await;
        let res = client.refresh_usage(None).await.unwrap();
        assert_eq!(res.at, 1_797_500_000_000);
        assert_eq!(res.refreshed, vec!["anthropic"]);
        assert_eq!(res.cooldown_ms, 45_000);
        assert_eq!(res.failed, vec!["openai-codex"]);
        assert_eq!(res.providers.len(), 1);
        let p = &res.providers[0];
        assert_eq!(p.refreshable, Some(true));
        assert_eq!(p.held.as_ref().map(|h| h.reason.as_str()), Some("Rate limited"));
        assert_eq!(p.model_holds.len(), 1);
        assert_eq!(p.model_holds[0].model_id, "claude-opus-4-6");
        assert_eq!(p.windows[1].tiny, Some(true));
        assert_eq!(p.windows[1].model.as_deref(), Some("sonnet"));
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/usage/refresh", Some(json!({})));

        let (client, server) = mock(payload).await;
        let _ = client.refresh_usage(Some("anthropic")).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/usage/refresh",
            Some(json!({"provider": "anthropic"})),
        );
    }
}
