use super::*;

#[derive(Deserialize)]
struct SubscriptionUsage {
    at: u64,
    reports: Vec<Report>,
}

#[derive(Deserialize)]
struct Report {
    id: String,
    ok: bool,
    limits: Option<Value>,
}

impl PocketClient {
    /// Only return Codex limits. Other accounts, free-form notes and private errors stay out of the UI.
    pub async fn codex_usage(&self, fresh: bool) -> Result<Option<CodexUsage>, ProtocolError> {
        let query: &[(&str, &str)] = if fresh { &[("fresh", "1")] } else { &[] };
        let result: SubscriptionUsage = self
            .get_json_with_query_and_pocket_header("/api/x/subscription-usage/usage", query)
            .await?;
        let Some(limits) = result
            .reports
            .into_iter()
            .find(|r| r.id == "openai" && r.ok)
            .and_then(|r| r.limits)
        else {
            return Ok(None);
        };
        let limits: Vec<CodexLimit> = serde_json::from_value(limits)?;
        if limits
            .iter()
            .any(|l| l.percent < 0.0 || l.label.trim().is_empty())
        {
            return Ok(None);
        }
        Ok(Some(CodexUsage {
            at: result.at,
            limits,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{mock, mock_with};
    use super::*;

    #[tokio::test]
    async fn codex_usage_only_returns_the_extension_openai_report() {
        for (fresh, target) in [
            (false, "/api/x/subscription-usage/usage"),
            (true, "/api/x/subscription-usage/usage?fresh=1"),
        ] {
            let (client, request) = mock(r#"{"at":1797500000000,"reports":[
                {"id":"openai-codex","ok":true,"limits":[{"percent":98}]},
                {"id":"openai","name":"ChatGPT (OpenAI Codex)","ok":true,
                 "limits":[{"label":"Model, Week","percent":24.5,"level":"ok","resetsAt":"2026-12-20T10:30:00.000Z"}],
                 "notes":["private"]},
                {"id":"another","ok":false,"error":"private"}
            ]}"#).await;
            let usage = client.codex_usage(fresh).await.unwrap().unwrap();
            let req = request.await.unwrap();
            req.assert_call("GET", target, None);
            assert!(req.has_header("x-pocket: 1"));
            assert_eq!(usage.at, 1_797_500_000_000);
            assert_eq!(usage.limits.len(), 1);
            assert_eq!(usage.limits[0].label, "Model, Week");
            assert_eq!(usage.limits[0].percent, 24.5);
            assert_eq!(
                usage.limits[0].resets_at.as_deref(),
                Some("2026-12-20T10:30:00.000Z")
            );
            assert!(!format!("{usage:?}").contains("private"));
        }
    }

    #[tokio::test]
    async fn codex_usage_missing_failed_or_forbidden_is_not_zero_usage() {
        for body in [
            r#"{"at":1,"reports":[]}"#,
            r#"{"at":1,"reports":[{"id":"openai","ok":false,"error":"private"}]}"#,
            r#"{"at":1,"reports":[{"id":"openai","ok":true,"limits":[{"label":"Week","percent":-1}]}]}"#,
        ] {
            let (client, _) = mock(body).await;
            assert!(client.codex_usage(false).await.unwrap().is_none());
        }
        let (client, _) = mock_with("404 Not Found", "application/json", b"{}".to_vec()).await;
        assert!(matches!(
            client.codex_usage(false).await,
            Err(ProtocolError::Api { status: 404, .. })
        ));
    }
}
