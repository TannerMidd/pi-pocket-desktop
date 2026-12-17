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
    pub async fn refresh_models(&self) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/models/refresh", &EmptyBody {}).await?;
        Ok(())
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
    ) -> Result<UsageSnapshot, ProtocolError> {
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
}
