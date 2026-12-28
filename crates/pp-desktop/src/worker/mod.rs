//! Background Tokio worker: the command and event registries, the worker loop, and one
//! handler file per area.

use std::collections::HashMap;
use std::path::Path;

use pp_protocol::ConversationId;
use serde_json::Value;

mod actions;
pub(crate) mod cmd_account;
mod cmd_agy;
mod cmd_artifacts;
mod cmd_assistant;
mod cmd_background;
mod cmd_classifier_hub;
mod cmd_cleanup;
mod cmd_composer;
mod cmd_conversation;
mod cmd_design;
mod cmd_design_live;
mod cmd_extensions;
mod cmd_goal;
mod cmd_hush;
mod cmd_hooks;
mod cmd_limits;
mod cmd_memory;
mod cmd_panels;
mod cmd_providers;
mod cmd_queue;
mod cmd_relay;
mod cmd_sandbox;
pub(crate) mod cmd_schedules;
mod cmd_sessions;
mod cmd_settings;
mod cmd_shell;
mod cmd_tasks;
mod cmd_themes;
mod cmd_tools;
mod cmd_trust;
mod cmd_typing;
mod cmd_updates;
mod commands;
pub(crate) mod dispatch;
mod events_loop;
mod spawn;
#[cfg(test)]
mod tests;

pub(crate) use cmd_artifacts::default_downloads_dir;
pub use cmd_design_live::{DesignLiveLease, DesignLiveUpdate, LiveCommand, LiveGate};
pub use commands::{
    BackendCommand, BackendEvent, DesignCheckTarget, DesignSaveKind, HiddenToken, WidgetError,
    WidgetScope,
};
pub use spawn::{LaunchConfig, QUIT_SERVER_WAIT, QuitSignal, spawn_backend_worker};
#[cfg(test)]
pub(crate) use spawn::connfix6_probe;
#[cfg(test)]
pub(crate) use spawn::cancel_connect_during_switch;
#[cfg(test)]
pub(crate) use spawn::{saved, spawn_backend_worker_with_store};
#[cfg(test)]
pub(crate) use tests::reserve_refused_loopback_url;

/// Normalized server origin for tagging server-scoped worker notices (X-162).
pub(crate) fn server_origin_of(url: &str) -> Option<String> {
    pp_state::normalize_origin(url).or_else(|| {
        let normalized = pp_state::normalize_server_url(url);
        (!normalized.is_empty()).then_some(normalized)
    })
}

/// Tags an untagged `ServerEvent::Notice` with `origin` when `origin` is `Some` (X-162).
pub(crate) fn tag_server_notice(
    mut ev: pp_protocol::ServerEvent,
    origin: &Option<String>,
) -> pp_protocol::ServerEvent {
    if let pp_protocol::ServerEvent::Notice(notice) = &mut ev
        && notice.server_origin.is_none()
        && let Some(server_origin) = origin
    {
        notice.server_origin = Some(server_origin.clone());
    }
    ev
}

fn user_facing_error(err: &pp_protocol::ProtocolError) -> String {
    match err {
        pp_protocol::ProtocolError::Api { message, .. }
            if !message.trim().is_empty() && !message.trim_start().starts_with('<') =>
        {
            message.trim().to_string()
        }
        pp_protocol::ProtocolError::Api {
            status: 401 | 403, ..
        } => pp_protocol::sse::AUTH_REFUSED_REASON.to_string(),
        pp_protocol::ProtocolError::Api { status, .. } => {
            format!("Request failed (HTTP {status})")
        }
        pp_protocol::ProtocolError::Http(req_err) => {
            if req_err.is_connect() {
                "Cannot reach the server".to_string()
            } else if req_err.is_timeout() {
                "Request timed out".to_string()
            } else {
                "Connection to the server failed".to_string()
            }
        }
        pp_protocol::ProtocolError::Json(_) => "Unexpected response from the server".to_string(),
        pp_protocol::ProtocolError::InvalidUrl(_) => {
            pp_state::INVALID_SERVER_ADDRESS.to_string()
        }
        pp_protocol::ProtocolError::InvalidPathSegment(_) => {
            "This item has a name that the app cannot use.".to_string()
        }
        other => other.to_string(),
    }
}

/// Infers a MIME type from a file path's extension.
pub fn infer_mime_from_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("avif") => "image/avif",
        Some("pdf") => "application/pdf",
        Some("txt" | "log") => "text/plain",
        Some("md" | "markdown") => "text/markdown",
        Some("json") => "application/json",
        Some("rs") => "text/x-rust",
        Some("ts" | "tsx") => "text/typescript",
        Some("js" | "jsx" | "mjs" | "cjs") => "text/javascript",
        Some("html" | "htm") => "text/html",
        Some("css") => "text/css",
        Some("toml") => "application/toml",
        Some("yaml" | "yml") => "application/yaml",
        Some("xml") => "application/xml",
        Some("csv") => "text/csv",
        Some("py") => "text/x-python",
        Some("sh" | "bash" | "zsh") => "text/x-shellscript",
        Some("c" | "h") => "text/x-c",
        Some("cpp" | "cc" | "cxx" | "hpp") => "text/x-c++",
        Some("go") => "text/x-go",
        Some("java") => "text/x-java",
        Some("sql") => "application/sql",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

fn parse_session_tags_map(
    raw: HashMap<String, Vec<String>>,
) -> HashMap<ConversationId, Vec<String>> {
    raw.into_iter()
        .filter_map(|(k, v)| k.parse::<ConversationId>().ok().map(|id| (id, v)))
        .collect()
}

fn parse_conv_id_from_value(v: Option<&Value>) -> Option<ConversationId> {
    let val = v?;
    val.as_u64()
        .or_else(|| val.as_str().and_then(|s| s.parse::<u64>().ok()))
}
