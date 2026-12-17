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
        self.post_json(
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
        self.get_json_with_pocket_header(&format!("/api/x/gallery/update/{encoded_name}"))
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
        self.post_json(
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
