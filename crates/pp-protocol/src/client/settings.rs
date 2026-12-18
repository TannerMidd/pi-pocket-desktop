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

    // ── area: protocol ──

    /// POST `/api/settings` with `{ defaultModel }`: the owner's model and thinking level for new sessions;
    /// `None` clears it (new sessions start with the last model picked).
    pub async fn set_default_model(
        &self,
        choice: Option<&DefaultModelSpec>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/settings", &DefaultModelBody { default_model: choice })
            .await?;
        Ok(())
    }

    /// GET `/api/themes`: the server's themes (only the owner sees ones that are not usable).
    pub async fn get_themes(&self) -> Result<Vec<ThemeInfo>, ProtocolError> {
        let resp: ThemesResponse = self.get_json("/api/themes").await?;
        Ok(resp.themes)
    }

    /// PUT `/api/themes/default` with `{ default: { look, colors } }`: the theme folder and the colors for
    /// everyone who chose none (owner only). `None` goes back to the app's own theme.
    pub async fn set_default_theme(&self, choice: Option<(&str, &str)>) -> Result<(), ProtocolError> {
        let default = choice.map(|(look, colors)| ThemeDefaultChoice { look, colors });
        let _: Value = self
            .put_json("/api/themes/default", &ThemeDefaultBody { default })
            .await?;
        Ok(())
    }

    /// POST `/api/themes/duplicate`: a copy of the theme `from` named `name` (owner only); `colors_only`
    /// copies its palette without its stylesheets. Returns the new theme's id.
    pub async fn duplicate_theme(
        &self,
        from: &str,
        name: &str,
        colors_only: bool,
    ) -> Result<String, ProtocolError> {
        let resp: ThemeIdResponse = self
            .post_json(
                "/api/themes/duplicate",
                &DuplicateThemeBody {
                    from,
                    name,
                    colors: colors_only,
                },
            )
            .await?;
        Ok(resp.id)
    }

    /// PUT `/api/themes/:id/fonts`: a theme's fonts and ligatures (owner only).
    pub async fn set_theme_fonts(
        &self,
        theme_id: &str,
        fonts: &ThemeFontsChange,
    ) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(theme_id);
        let _: Value = self
            .put_json(&format!("/api/themes/{encoded_id}/fonts"), fonts)
            .await?;
        Ok(())
    }

    /// GET `/api/themes/:id/edit`: the folder and first message to edit a theme with Pi (owner only).
    pub async fn get_theme_edit(&self, theme_id: &str) -> Result<ThemeEditDraft, ProtocolError> {
        let encoded_id = percent_encode_segment(theme_id);
        self.get_json(&format!("/api/themes/{encoded_id}/edit")).await
    }

    /// DELETE `/api/themes/:id` (owner only; built-in themes cannot be removed).
    pub async fn delete_theme(&self, theme_id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(theme_id);
        let _: Value = self
            .delete_json(&format!("/api/themes/{encoded_id}"))
            .await?;
        Ok(())
    }

    /// GET `/api/theme/wallpaper`: the desktop theme's wallpaper image (owner only).
    pub async fn fetch_theme_wallpaper(&self) -> Result<Vec<u8>, ProtocolError> {
        self.get_bytes_with_query("/api/theme/wallpaper", &[]).await
    }

    /// GET `/api/classifier/local`: the local Pulse Nano classifier.
    pub async fn get_local_classifier(&self) -> Result<LocalClassifierStatus, ProtocolError> {
        self.get_json("/api/classifier/local").await
    }

    /// POST `/api/classifier/local/setup`: download or update the local classifier (owner only).
    pub async fn setup_local_classifier(&self) -> Result<LocalClassifierStatus, ProtocolError> {
        self.post_json("/api/classifier/local/setup", &EmptyBody {})
            .await
    }

    /// DELETE `/api/classifier/local`: remove the local classifier (owner only).
    pub async fn remove_local_classifier(&self) -> Result<LocalClassifierStatus, ProtocolError> {
        self.delete_json("/api/classifier/local").await
    }

    /// POST `/api/sign-in-link`: short-lived one-time sign-in link for the owner's browser
    /// (`docs/desktop-app.md`, X-19).
    pub async fn sign_in_link(&self) -> Result<SignInLink, ProtocolError> {
        self.post_json("/api/sign-in-link", &EmptyBody {}).await
    }
}

/// One-time sign-in link returned by `POST /api/sign-in-link` (owner only).
///
/// `path` holds `/login?once=<code>`. `Debug` redacts it so logs and panics never print the code.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInLink {
    pub path: String,
    #[serde(default)]
    pub expires_in_ms: Option<u64>,
}

impl std::fmt::Debug for SignInLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInLink")
            .field("path", &"<redacted>")
            .field("expires_in_ms", &self.expires_in_ms)
            .finish()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DefaultModelBody<'a> {
    default_model: Option<&'a DefaultModelSpec>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThemeDefaultBody<'a> {
    default: Option<ThemeDefaultChoice<'a>>,
}

#[derive(Serialize)]
struct ThemeDefaultChoice<'a> {
    look: &'a str,
    colors: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DuplicateThemeBody<'a> {
    from: &'a str,
    name: &'a str,
    colors: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThemeIdResponse {
    id: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::{mock, mock_with};
    use serde_json::json;

    #[tokio::test]
    async fn default_model_set_and_clear() {
        let (client, server) = mock(r#"{"ok":true}"#).await;
        let spec = DefaultModelSpec {
            provider: "anthropic".into(),
            model_id: "claude-opus".into(),
            thinking_level: Some("high".into()),
        };
        client.set_default_model(Some(&spec)).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/settings",
            Some(json!({"defaultModel": {"provider": "anthropic", "modelId": "claude-opus", "thinkingLevel": "high"}})),
        );

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.set_default_model(None).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/settings",
            Some(json!({"defaultModel": null})),
        );
    }

    #[tokio::test]
    async fn theme_routes() {
        let (client, server) = mock(
            r##"{"themes":[{"id":"tokyo","name":"Tokyo","builtIn":true,"css":["a.css"],"fonts":[],"colors":{"background":"#000000"},"typography":{"sans":"Inter","ligatures":true},"rev":"r1","usable":true}]}"##,
        )
        .await;
        let themes = client.get_themes().await.unwrap();
        assert_eq!(themes[0].id, "tokyo");
        assert!(themes[0].built_in);
        assert_eq!(themes[0].usable, Some(true));
        assert_eq!(
            themes[0].colors.as_ref().and_then(|c| c.get("background")).map(String::as_str),
            Some("#000000")
        );
        assert_eq!(
            themes[0].typography.as_ref().and_then(|t| t.sans.as_deref()),
            Some("Inter")
        );
        server.await.unwrap().assert_call("GET", "/api/themes", None);

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.set_default_theme(Some(("lantern", "tokyo"))).await.unwrap();
        server.await.unwrap().assert_call(
            "PUT",
            "/api/themes/default",
            Some(json!({"default": {"look": "lantern", "colors": "tokyo"}})),
        );

        let (client, server) = mock(r#"{"id":"tokyo-2"}"#).await;
        let id = client.duplicate_theme("tokyo", "Mine", true).await.unwrap();
        assert_eq!(id, "tokyo-2");
        server.await.unwrap().assert_call(
            "POST",
            "/api/themes/duplicate",
            Some(json!({"from": "tokyo", "name": "Mine", "colors": true})),
        );

        let (client, server) = mock(r#"{"ok":true}"#).await;
        let fonts = ThemeFontsChange {
            mono: Some(Some("Iosevka".into())),
            ligatures: Some(Some(false)),
            ..ThemeFontsChange::default()
        };
        client.set_theme_fonts("tokyo-2", &fonts).await.unwrap();
        server.await.unwrap().assert_call(
            "PUT",
            "/api/themes/tokyo-2/fonts",
            Some(json!({"mono": "Iosevka", "ligatures": false})),
        );

        let (client, server) = mock(r#"{"cwd":"/d/themes/tokyo-2","draft":"Edit the theme"}"#).await;
        let draft = client.get_theme_edit("tokyo-2").await.unwrap();
        assert_eq!(draft.cwd, "/d/themes/tokyo-2");
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/themes/tokyo-2/edit", None);

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.delete_theme("tokyo-2").await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("DELETE", "/api/themes/tokyo-2", None);

        let (client, server) = mock_with("200 OK", "image/jpeg", vec![0xff, 0xd8]).await;
        assert_eq!(client.fetch_theme_wallpaper().await.unwrap(), vec![0xff, 0xd8]);
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/theme/wallpaper", None);
    }

    #[tokio::test]
    async fn local_classifier_routes() {
        const STATUS: &str = r#"{"spec":"pulse-nano","available":true,"runtimeAvailable":true,"state":"ready","version":"1.2","sizeMb":48.5,"detail":"Ready"}"#;
        let (client, server) = mock(STATUS).await;
        let status = client.get_local_classifier().await.unwrap();
        assert_eq!(status.state, "ready");
        assert_eq!(status.size_mb, Some(48.5));
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/classifier/local", None);

        let (client, server) = mock(STATUS).await;
        client.setup_local_classifier().await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/classifier/local/setup", Some(json!({})));

        let (client, server) = mock(STATUS).await;
        client.remove_local_classifier().await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("DELETE", "/api/classifier/local", None);
    }

    /// X-177: each font field can be left out, reset to the theme's own (`null`), or set, as web
    /// `FontTools` sends `save({ ligatures: null })` and a font menu value "" as `null`.
    #[tokio::test]
    async fn t79_x177_fonts_change_serializes_null_for_theme_own() {
        let own = ThemeFontsChange {
            sans: Some(None),
            ligatures: Some(None),
            ..ThemeFontsChange::default()
        };
        assert_eq!(
            serde_json::to_value(&own).unwrap(),
            json!({"sans": null, "ligatures": null}),
            "`Some(None)` is `null` and `None` is left out"
        );
        let set = ThemeFontsChange {
            mono: Some(Some("Pocket Fira Code".into())),
            ligatures: Some(Some(true)),
            ..ThemeFontsChange::default()
        };
        assert_eq!(
            serde_json::to_value(&set).unwrap(),
            json!({"mono": "Pocket Fira Code", "ligatures": true})
        );
        assert_eq!(
            serde_json::to_value(ThemeFontsChange::default()).unwrap(),
            json!({})
        );

        let (client, server) = mock(r#"{"ok":true}"#).await;
        let reset = ThemeFontsChange {
            mono: Some(None),
            ..ThemeFontsChange::default()
        };
        client.set_theme_fonts("tokyo-2", &reset).await.unwrap();
        server.await.unwrap().assert_call(
            "PUT",
            "/api/themes/tokyo-2/fonts",
            Some(json!({"mono": null})),
        );
    }

    #[tokio::test]
    async fn b222b_x19_sign_in_link_request_response_and_redacted_debug() {
        let (client, server) =
            mock(r#"{"path":"/login?once=secret-code-123","expiresInMs":60000}"#).await;
        let link = client.sign_in_link().await.unwrap();
        assert_eq!(link.path, "/login?once=secret-code-123");
        assert_eq!(link.expires_in_ms, Some(60_000));
        let debug_str = format!("{link:?}");
        assert!(
            !debug_str.contains("secret-code-123"),
            "SignInLink Debug must redact the one-time code: {debug_str}"
        );
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/sign-in-link", Some(json!({})));
    }
}
