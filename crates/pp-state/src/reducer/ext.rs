use pp_protocol::types::{
    AgyRunSummary, AskSomeoneQuestion, ConversationId, ExtSseEvent, ExtensionSettingsSchema,
    UpdatesStatus,
};
use serde_json::Value;

use crate::state::AppState;

pub(super) fn apply_ext_event(state: &mut AppState, ext: ExtSseEvent) {
    let prefix = |msg: &str| {
        if ext.module.trim().is_empty() {
            msg.to_string()
        } else {
            format!("[{}] {msg}", ext.module)
        }
    };
    match ext.event.as_str() {
        "notice" => {
            let level = ext
                .data
                .get("level")
                .and_then(Value::as_str)
                .unwrap_or("info");
            if let Some(msg) = ext.data.get("message").and_then(Value::as_str)
                && !msg.trim().is_empty()
            {
                state.push_notice(level, prefix(msg));
            }
        }
        "error" => {
            if let Some(msg) = ext
                .data
                .get("error")
                .or_else(|| ext.data.get("message"))
                .and_then(Value::as_str)
                && !msg.trim().is_empty()
            {
                state.push_notice("error", prefix(msg));
            }
        }
        "settings" | "settings-changed" => {
            if ext.data.get("fields").is_some()
                && let Ok(schema) =
                    serde_json::from_value::<ExtensionSettingsSchema>(ext.data.clone())
            {
                state.extension_settings.insert(ext.module.clone(), schema);
            } else if let Some(values) = ext.data.get("values").and_then(Value::as_object)
                && let Some(existing) = state.extension_settings.get_mut(&ext.module)
            {
                for (k, v) in values {
                    existing.values.insert(k.clone(), v.clone());
                }
            }
        }
        "reloaded" | "loaded" | "unloaded" | "enabled" | "disabled" => {
            state.push_notice(
                "info",
                format!("Extension {} {}", ext.module, ext.event),
            );
        }
        "status" => {
            state
                .ext_statuses
                .insert(ext.module.clone(), ext.data.clone());
            if ext.module == "updates"
                && let Ok(status) = serde_json::from_value::<UpdatesStatus>(ext.data.clone())
            {
                state.updates_status = Some(Box::new(status));
            }
        }
        _ => {
            if let Some(msg) = ext.data.get("message").and_then(Value::as_str)
                && !msg.trim().is_empty()
            {
                let level = ext
                    .data
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info");
                state.push_notice(level, prefix(msg));
            }
        }
    }
}

pub(super) fn apply_agy_runs_loaded(
    state: &mut AppState,
    conversation_id: ConversationId,
    runs: Vec<AgyRunSummary>,
) {
    let room = state.rooms.entry(conversation_id).or_default();
    room.agy_runs = runs;
    room.agy_eligible = Some(true);
    room.agy_error = None;
}

pub(super) fn apply_ask_someone_loaded(
    state: &mut AppState,
    conversation_id: ConversationId,
    questions: Vec<AskSomeoneQuestion>,
) {
    let room = state.rooms.entry(conversation_id).or_default();
    room.ask_someone_questions = questions;
    room.ask_someone_error = None;
}
