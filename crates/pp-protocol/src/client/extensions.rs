use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GalleryReachResponse {
    #[serde(default)]
    entries: HashMap<String, Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionEnabledBody {
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RunExtensionCommandBody<'a> {
    command_id: &'a str,
    args: &'a str,
    request_id: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GalleryPinBody<'a> {
    pin: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GalleryUpdateBody<'a> {
    pin: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceActBody<'a> {
    pv: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    set: Option<HashMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<&'a str>,
}

impl PocketClient {
    /// GET `/api/extensions`
    pub async fn get_extensions(&self) -> Result<ExtensionsResponse, ProtocolError> {
        self.get_json("/api/extensions").await
    }

    /// POST `/api/onboarding`: the owner finished or skipped the walkthrough. Returns the state
    /// that the server keeps.
    pub async fn finish_onboarding(&self) -> Result<String, ProtocolError> {
        #[derive(Deserialize)]
        struct Answer {
            onboarding: String,
        }
        let answer: Answer = self
            .post_json("/api/onboarding", &serde_json::json!({ "status": "done" }))
            .await?;
        Ok(answer.onboarding)
    }

    /// POST `/api/extensions/<url-encoded file>`
    pub async fn set_extension_enabled(
        &self,
        file: &str,
        enabled: bool,
    ) -> Result<ExtensionsResponse, ProtocolError> {
        let encoded_file = percent_encode_segment(file);
        self.post_json(
            &format!("/api/extensions/{encoded_file}"),
            &ExtensionEnabledBody { enabled },
        )
        .await
    }

    /// POST `/api/extensions/<url-encoded file>/reload`
    pub async fn reload_extension(&self, file: &str) -> Result<ExtensionsResponse, ProtocolError> {
        let encoded_file = percent_encode_segment(file);
        self.post_json(
            &format!("/api/extensions/{encoded_file}/reload"),
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/guard/model`
    pub async fn install_guard_model(&self) -> Result<ExtensionsResponse, ProtocolError> {
        self.post_json("/api/guard/model", &EmptyBody {}).await
    }

    /// GET `/api/extension-settings/:slug`
    pub async fn get_extension_settings(
        &self,
        slug: &str,
    ) -> Result<ExtensionSettingsSchema, ProtocolError> {
        let encoded_slug = percent_encode_segment(slug);
        self.get_json(&format!("/api/extension-settings/{encoded_slug}"))
            .await
    }

    /// PUT `/api/extension-settings/:slug`
    pub async fn put_extension_settings(
        &self,
        slug: &str,
        patch: Value,
    ) -> Result<ExtensionSettingsSchema, ProtocolError> {
        let encoded_slug = percent_encode_segment(slug);
        self.put_json(&format!("/api/extension-settings/{encoded_slug}"), &patch)
            .await
    }

    /// POST `/api/c/:id/extension-commands`
    pub async fn run_extension_command(
        &self,
        id: ConversationId,
        command_id: &str,
        args: &str,
        request_id: &str,
    ) -> Result<CommandReceipt, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/extension-commands"),
            &RunExtensionCommandBody {
                command_id,
                args,
                request_id,
            },
        )
        .await
    }

    /// POST `/api/c/:id/extension-commands/:taskId/stop`
    pub async fn stop_extension_command(
        &self,
        id: ConversationId,
        task_id: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/extension-commands/{task_id}/stop"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/x/gallery/index` (with `X-Pocket: 1`)
    pub async fn gallery_index(
        &self,
        refresh: bool,
    ) -> Result<GalleryIndexResponse, ProtocolError> {
        let query: &[(&str, &str)] = if refresh { &[("refresh", "1")] } else { &[] };
        self.get_json_with_query_and_pocket_header("/api/x/gallery/index", query)
            .await
    }

    /// GET `/api/x/gallery/reach` (with `X-Pocket: 1`, extracts `.entries`)
    pub async fn gallery_reach(&self) -> Result<HashMap<String, Value>, ProtocolError> {
        let resp: GalleryReachResponse = self
            .get_json_with_pocket_header("/api/x/gallery/reach")
            .await?;
        Ok(resp.entries)
    }

    /// POST `/api/x/gallery/install/:name`
    pub async fn gallery_install(&self, name: &str, pin: &str) -> Result<Value, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.post_json_long(
            &format!("/api/x/gallery/install/{encoded_name}"),
            &GalleryPinBody { pin },
        )
        .await
    }

    /// GET `/api/x/gallery/update/:name` (with `X-Pocket: 1`)
    pub async fn gallery_update_preview(
        &self,
        name: &str,
    ) -> Result<GalleryUpdatePreview, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.get_json_with_pocket_header_long(&format!("/api/x/gallery/update/{encoded_name}"))
            .await
    }

    /// POST `/api/x/gallery/update/:name`
    pub async fn gallery_update_apply(
        &self,
        name: &str,
        pin: &str,
        enabled: bool,
    ) -> Result<Value, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.post_json_long(
            &format!("/api/x/gallery/update/{encoded_name}"),
            &GalleryUpdateBody { pin, enabled },
        )
        .await
    }

    /// POST `/api/x/gallery/uninstall/:name`
    pub async fn gallery_uninstall(&self, name: &str) -> Result<(), ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        let _: Value = self
            .post_json(
                &format!("/api/x/gallery/uninstall/{encoded_name}"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/surfaces/:surfaceId/act`
    pub async fn act_surface(
        &self,
        id: ConversationId,
        surface_id: &str,
        pv: u64,
        set: Option<HashMap<String, Value>>,
        event: Option<&str>,
    ) -> Result<SurfaceActResponse, ProtocolError> {
        let encoded_surface = percent_encode_segment(surface_id);
        self.post_json(
            &format!("/api/c/{id}/surfaces/{encoded_surface}/act"),
            &SurfaceActBody { pv, set, event },
        )
        .await
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GallerySettingsBody<'a> {
    index: &'a str,
}

impl PocketClient {
    /// GET `/api/x/gallery/installed`
    pub async fn gallery_installed(&self) -> Result<GalleryInstalledResponse, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/gallery/installed")
            .await
    }

    /// GET `/api/x/gallery/source/:name`: the files of an entry, installed or from the index.
    pub async fn gallery_source(&self, name: &str) -> Result<GallerySource, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.get_json_with_pocket_header_long(&format!("/api/x/gallery/source/{encoded_name}"))
            .await
    }

    /// GET `/api/x/gallery/review/:name`: a folder and a prompt for a review session.
    pub async fn gallery_review(&self, name: &str) -> Result<GalleryReview, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.get_json_with_pocket_header(&format!("/api/x/gallery/review/{encoded_name}"))
            .await
    }

    /// GET `/api/x/gallery/share/:file`: a draft index entry for a drop-in (`file` is like `my-tool.ts`).
    pub async fn gallery_share(&self, file: &str) -> Result<GalleryShareDraft, ProtocolError> {
        let encoded_file = percent_encode_segment(file);
        self.get_json_with_pocket_header(&format!("/api/x/gallery/share/{encoded_file}"))
            .await
    }

    /// GET `/api/x/gallery/share-theme/:id`: a draft index entry for one of the owner's themes.
    pub async fn gallery_share_theme(&self, id: &str) -> Result<GalleryShareDraft, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.get_json_with_pocket_header(&format!("/api/x/gallery/share-theme/{encoded_id}"))
            .await
    }

    /// GET `/api/x/gallery/settings`
    pub async fn gallery_settings(&self) -> Result<GallerySettings, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/gallery/settings")
            .await
    }

    /// POST `/api/x/gallery/settings`: sets the index address (empty for the default).
    pub async fn gallery_set_index(&self, index: &str) -> Result<GallerySettings, ProtocolError> {
        self.post_json("/api/x/gallery/settings", &GallerySettingsBody { index })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::mock;
    use serde_json::json;

    const DRAFT: &str = r#"{
        "name": "my-tool", "entry": { "name": "my-tool" }, "problems": [], "notes": ["n"],
        "declaresKnown": true, "repoUrl": "https://github.com/o/g", "contributingUrl": null,
        "newEntryPage": null
    }"#;

    #[tokio::test]
    async fn gallery_installed_decodes_items() {
        let (client, handle) = mock(
            r#"{ "items": [{ "name": "my-tool", "file": "my-tool.ts", "title": "My tool", "version": "1.0.0",
                             "installedAt": 1765000000000.5, "enabled": true, "update": null,
                             "revoked": null, "listed": true, "unlisted": null, "changed": [],
                             "declares": {} }] }"#,
        )
        .await;
        let resp = client.gallery_installed().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gallery/installed", None);
        assert_eq!(resp.items[0].file, "my-tool.ts");
        assert_eq!(resp.items[0].installed_at, 1_765_000_000_001);
        assert!(resp.items[0].listed);
    }

    #[tokio::test]
    async fn gallery_source_decodes_files() {
        let (client, handle) = mock(
            r#"{ "name": "my-tool", "title": "My tool", "from": "index",
                 "files": [{ "name": "my-tool.ts", "size": 12, "missing": false, "binary": false,
                             "text": "export {};", "pinned": true }] }"#,
        )
        .await;
        let resp = client.gallery_source("my-tool").await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gallery/source/my-tool", None);
        assert_eq!(resp.from, "index");
        assert_eq!(resp.files[0].text.as_deref(), Some("export {};"));
    }

    #[tokio::test]
    async fn gallery_review_decodes_cwd_and_prompt() {
        let (client, handle) = mock(r#"{ "cwd": "/tmp/review", "prompt": "Review it." }"#).await;
        let resp: GalleryReview = client.gallery_review("my-tool").await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gallery/review/my-tool", None);
        assert_eq!(resp.cwd, "/tmp/review");
        assert_eq!(resp.prompt, "Review it.");
    }

    #[tokio::test]
    async fn gallery_share_encodes_file() {
        let (client, handle) = mock(DRAFT).await;
        let draft = client.gallery_share("my-tool.ts").await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gallery/share/my-tool.ts", None);
        assert!(draft.declares_known);
        assert_eq!(draft.repo_url.as_deref(), Some("https://github.com/o/g"));
    }

    #[tokio::test]
    async fn gallery_share_theme_gets_draft() {
        let (client, handle) = mock(DRAFT).await;
        let draft = client.gallery_share_theme("dusk").await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gallery/share-theme/dusk", None);
        assert_eq!(draft.notes, vec!["n".to_string()]);
    }

    #[tokio::test]
    async fn gallery_settings_gets_index() {
        let (client, handle) =
            mock(r#"{ "index": "https://a/index.json", "default": "https://d/index.json" }"#).await;
        let settings = client.gallery_settings().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gallery/settings", None);
        assert_eq!(settings.index, "https://a/index.json");
        assert_eq!(settings.default, "https://d/index.json");
    }

    #[tokio::test]
    async fn gallery_set_index_posts_index() {
        let (client, handle) =
            mock(r#"{ "index": "https://b/index.json", "default": "https://d/index.json" }"#).await;
        let settings = client
            .gallery_set_index("https://b/index.json")
            .await
            .unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/gallery/settings",
            Some(json!({ "index": "https://b/index.json" })),
        );
        assert_eq!(settings.index, "https://b/index.json");
    }
}
