//! Native Design Studio state and actions.

use std::collections::HashMap;

use pp_protocol::types::{
    ConversationId, DesignArtifactSummary, DesignCheckResponse, DesignDetailResponse,
    DesignExportResponse, DesignSystemResponse, DesignVersionMeta,
};
use pp_state::{AppAction, InspectorTab};
use rune::TextEdit;

use crate::worker::BackendCommand;

use super::DesktopState;

/// Active mode tab inside the native Design Studio inspector panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignTab {
    #[default]
    Canvas,
    Versions,
    Comments,
    System,
    Check,
}

/// Device viewport preset for Design Studio previews, exports, and checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignViewport {
    #[default]
    Desktop,
    Tablet,
    Mobile,
}

impl DesignViewport {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Tablet => "tablet",
            Self::Mobile => "mobile",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Tablet => "Tablet",
            Self::Mobile => "Mobile",
        }
    }

    pub fn dimensions_label(self) -> &'static str {
        match self {
            Self::Desktop => "1920×1080",
            Self::Tablet => "820×1180",
            Self::Mobile => "390×844",
        }
    }
}

/// Canvas backdrop preference inside Design Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignBackdrop {
    #[default]
    Auto,
    Light,
    Dark,
}

impl DesignBackdrop {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn color_scheme_arg(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Light => Some("light"),
            Self::Dark => Some("dark"),
        }
    }
}

/// Compact signature of `room.artifacts` (ids and newest versions) per conversation (ST-12).
pub type DesignArtifactsSignature = Vec<(String, u32, u32)>;

/// State for the native Design Studio (`InspectorTab::Design`).
pub struct DesignStudioState {
    pub tab: DesignTab,
    pub selected_artifact: Option<String>,
    pub selected_version: Option<u32>,
    pub viewport: DesignViewport,
    pub backdrop: DesignBackdrop,
    pub artifacts_by_room: HashMap<ConversationId, Vec<DesignArtifactSummary>>,
    pub artifacts_signature_by_room: HashMap<ConversationId, DesignArtifactsSignature>,
    pub artifacts_loading: bool,
    pub artifacts_error: Option<String>,
    pub detail_by_key: HashMap<(ConversationId, String), DesignDetailResponse>,
    pub system_by_room: HashMap<ConversationId, DesignSystemResponse>,
    pub system_loading: bool,
    pub system_error: Option<String>,
    pub system_selected_mode: Option<String>,
    pub check_by_key: HashMap<(ConversationId, String), DesignCheckResponse>,
    pub check_loading: bool,
    pub check_error: Option<String>,
    pub preview_key: Option<String>,
    pub preview_loading: bool,
    pub preview_error: Option<String>,
    pub last_export: Option<DesignExportResponse>,
    pub comment_text_edit: TextEdit,
    pub comment_selector_edit: TextEdit,
}

impl Default for DesignStudioState {
    fn default() -> Self {
        Self {
            tab: DesignTab::Canvas,
            selected_artifact: None,
            selected_version: None,
            viewport: DesignViewport::Desktop,
            backdrop: DesignBackdrop::Auto,
            artifacts_by_room: HashMap::new(),
            artifacts_signature_by_room: HashMap::new(),
            artifacts_loading: false,
            artifacts_error: None,
            detail_by_key: HashMap::new(),
            system_by_room: HashMap::new(),
            system_loading: false,
            system_error: None,
            system_selected_mode: None,
            check_by_key: HashMap::new(),
            check_loading: false,
            check_error: None,
            preview_key: None,
            preview_loading: false,
            preview_error: None,
            last_export: None,
            comment_text_edit: TextEdit::default(),
            comment_selector_edit: TextEdit::default(),
        }
    }
}

impl DesktopState {
    /// Computes the `(id, current, versions)` signature of `room.artifacts` for `conv_id` (ST-12).
    fn design_artifacts_signature(&self, conv_id: ConversationId) -> DesignArtifactsSignature {
        self.app
            .rooms
            .get(&conv_id)
            .map(|room| {
                room.artifacts
                    .iter()
                    .map(|art| (art.id.clone(), art.current, art.versions))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Sends `LoadDesignArtifacts` for `conv_id` only when `room.artifacts` changed since the
    /// last recorded signature for that conversation (ST-12).
    pub(super) fn maybe_reload_design_artifacts(&mut self, conv_id: ConversationId) {
        let sig = self.design_artifacts_signature(conv_id);
        if self.design.artifacts_signature_by_room.get(&conv_id) != Some(&sig) {
            self.design.artifacts_signature_by_room.insert(conv_id, sig);
            self.send_command(BackendCommand::LoadDesignArtifacts { conv_id });
        }
    }

    /// Returns HTML design artifacts for `conv_id`, merging the server's Design API list
    /// with any HTML artifacts already present in `room.artifacts`.
    pub fn design_artifacts_for(&self, conv_id: ConversationId) -> Vec<DesignArtifactSummary> {
        let server_list = self.design.artifacts_by_room.get(&conv_id);
        let mut by_id: HashMap<String, DesignArtifactSummary> = HashMap::new();
        let mut order: Vec<String> = Vec::new();

        if let Some(list) = server_list {
            for item in list {
                order.push(item.id.clone());
                by_id.insert(item.id.clone(), item.clone());
            }
        }

        if let Some(room) = self.app.rooms.get(&conv_id) {
            for art in &room.artifacts {
                if !art.r#type.eq_ignore_ascii_case("html") {
                    continue;
                }
                if !by_id.contains_key(&art.id) {
                    let count = art.versions.max(1);
                    let versions = (1..=count)
                        .map(|v| DesignVersionMeta {
                            version: v,
                            size: art.size,
                            created_at: art.updated_at,
                            restored_from: None,
                        })
                        .collect();
                    order.push(art.id.clone());
                    by_id.insert(
                        art.id.clone(),
                        DesignArtifactSummary {
                            id: art.id.clone(),
                            title: if art.title.is_empty() {
                                art.id.clone()
                            } else {
                                art.title.clone()
                            },
                            group: art.group.clone(),
                            kind: art
                                .kind
                                .clone()
                                .filter(|k| !k.is_empty())
                                .unwrap_or_else(|| "page".to_string()),
                            versions,
                        },
                    );
                }
            }
        }

        order
            .into_iter()
            .filter_map(|id| by_id.remove(&id))
            .collect()
    }

    /// Opens the native Design Studio (`InspectorTab::Design`), widens the inspector pane
    /// for comfortable canvas viewing, and loads artifacts, design system, detail, and preview.
    pub fn open_design_studio(&mut self, artifact_id: Option<String>) {
        let was_browser = self.app.inspector == InspectorTab::Browser;
        let was_subagents = self.app.inspector == InspectorTab::Subagents;
        let was_pip = self.app.inspector == InspectorTab::Pip;

        if was_browser {
            self.send_command(BackendCommand::StopBrowserFrames);
        }
        if was_subagents {
            self.send_command(BackendCommand::SubscribeSubagents { on: false });
        }
        if was_pip {
            self.dispatch(AppAction::TogglePip(false));
        }

        self.app.inspector = InspectorTab::Design;
        if self.inspector_pane.width() < 620.0 {
            self.inspector_pane.set_width(640.0_f32.clamp(620.0, 960.0));
        }

        let clean_arg = artifact_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(arg) = clean_arg {
            if arg.eq_ignore_ascii_case("system") {
                self.design.tab = DesignTab::System;
            } else {
                self.design.tab = DesignTab::Canvas;
                self.design.selected_artifact = Some(arg);
                self.design.selected_version = None;
            }
        }

        let Some(conv_id) = self.app.active_session else {
            return;
        };

        self.design.artifacts_loading = true;
        self.design.artifacts_error = None;
        self.design.system_loading = true;
        self.design.system_error = None;
        let sig = self.design_artifacts_signature(conv_id);
        self.design.artifacts_signature_by_room.insert(conv_id, sig);
        self.send_command(BackendCommand::LoadDesignArtifacts { conv_id });
        self.send_command(BackendCommand::LoadDesignSystem { conv_id });

        let available = self.design_artifacts_for(conv_id);
        let chosen = self
            .design
            .selected_artifact
            .clone()
            .or_else(|| available.first().map(|a| a.id.clone()));

        if let Some(art_id) = chosen {
            let ver = self.design.selected_version.or_else(|| {
                available
                    .iter()
                    .find(|a| a.id == art_id)
                    .map(DesignArtifactSummary::latest_version)
            });
            self.design.selected_artifact = Some(art_id.clone());
            self.design.selected_version = ver;
            self.send_command(BackendCommand::LoadDesignDetail {
                conv_id,
                artifact_id: art_id,
            });
            self.render_active_design_preview();
        }
    }

    /// Selects a specific design artifact/version in Design Studio and fetches its detail & preview.
    pub fn select_design_artifact(&mut self, artifact_id: String, version: Option<u32>) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let resolved_ver = version.or_else(|| {
            self.design_artifacts_for(conv_id)
                .into_iter()
                .find(|a| a.id == artifact_id)
                .map(|a| a.latest_version())
        });
        self.design.selected_artifact = Some(artifact_id.clone());
        self.design.selected_version = resolved_ver;
        self.design.preview_error = None;
        self.send_command(BackendCommand::LoadDesignDetail {
            conv_id,
            artifact_id,
        });
        self.render_active_design_preview();
    }

    /// Requests a crisp Chromium PNG preview for the currently selected design artifact/version/viewport.
    pub fn render_active_design_preview(&mut self) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let Some(artifact_id) = self.design.selected_artifact.clone() else {
            return;
        };
        let version = self.design.selected_version;
        let viewport = self.design.viewport.as_api_str().to_string();
        let ver_num = version.unwrap_or(0);
        let cache_key = format!("design:{conv_id}:{artifact_id}:{ver_num}:{viewport}");
        if self.decoded_images.contains_key(&cache_key) {
            self.design.preview_key = Some(cache_key);
            self.design.preview_loading = false;
            self.design.preview_error = None;
            return;
        }
        self.design.preview_loading = true;
        self.design.preview_error = None;
        self.send_command(BackendCommand::RenderDesignPreview {
            conv_id,
            artifact_id,
            version,
            viewport,
        });
    }

    /// Runs the server-side Design Check / Lint pass on the active design artifact.
    pub fn run_active_design_check(&mut self) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let Some(artifact_id) = self.design.selected_artifact.clone() else {
            return;
        };
        self.design.check_loading = true;
        self.design.check_error = None;
        self.send_command(BackendCommand::RunDesignCheck {
            conv_id,
            artifact_id,
            version: self.design.selected_version,
            viewport: self.design.viewport.as_api_str().to_string(),
            color_scheme: self.design.backdrop.color_scheme_arg().map(str::to_string),
        });
    }

    /// Handles SSE `ext` events emitted by `pocket-design` (`comments`, `system`, `open`).
    pub(super) fn handle_design_ext_event(&mut self, event: &str, data: &serde_json::Value) {
        let conv_id = data
            .get("conversation")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));

        match event {
            "open" => {
                if let Some(cid) = conv_id
                    && self.app.active_session != Some(cid)
                {
                    self.select_session(cid);
                }
                let artifact = data
                    .get("artifact")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                self.open_design_studio(artifact);
            }
            "comments" => {
                if self.app.inspector == InspectorTab::Design
                    && let Some(cid) = conv_id
                    && self.app.active_session == Some(cid)
                {
                    if let Some(art) = data
                        .get("artifact")
                        .and_then(serde_json::Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        self.send_command(BackendCommand::LoadDesignDetail {
                            conv_id: cid,
                            artifact_id: art.to_string(),
                        });
                    }
                    self.send_command(BackendCommand::LoadDesignArtifacts { conv_id: cid });
                }
            }
            "system" => {
                if self.app.inspector == InspectorTab::Design
                    && let Some(cid) = conv_id
                    && self.app.active_session == Some(cid)
                {
                    self.send_command(BackendCommand::LoadDesignSystem { conv_id: cid });
                }
            }
            _ => {}
        }
    }
}
