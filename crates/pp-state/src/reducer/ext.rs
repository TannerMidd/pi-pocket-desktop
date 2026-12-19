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
    let ask_someone = ext.module == "ask-someone"
        || ext.module == "pocket-ask-someone"
        || ext.module.ends_with("-ask-someone");
    if ask_someone && ext.event == "drafted" {
        let conversation = ext.data.get("conversation").and_then(Value::as_u64);
        let title = ext.data.get("title").and_then(Value::as_str).unwrap_or("");
        if !title.trim().is_empty() && conversation == state.active_session {
            state.push_notice(
                "info",
                format!("Pi drafted \"{title}\". Review it in Questions."),
            );
        }
        return;
    }
    if ask_someone && ext.event == "answered" {
        let title = ext.data.get("title").and_then(Value::as_str).unwrap_or("");
        if !title.trim().is_empty() {
            let name = ext
                .data
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.trim().is_empty())
                .unwrap_or("Someone");
            state.push_notice("info", format!("{name} answered \"{title}\"."));
        }
        return;
    }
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
        "status" if ext.module == "updates" => {
            if let Ok(status) = serde_json::from_value::<UpdatesStatus>(ext.data.clone()) {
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


#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn notice_texts(state: &AppState) -> Vec<String> {
        state.notices.iter().map(|n| n.message.clone()).collect()
    }

    #[test]
    fn p118_drafted_shows_only_for_the_active_session() {
        let mut state = AppState::new();
        state.active_session = Some(7);
        apply_ext_event(
            &mut state,
            ExtSseEvent {
                module: "ask-someone".into(),
                event: "drafted".into(),
                data: json!({ "conversation": 8, "title": "Release plan" }),
            },
        );
        assert!(
            !notice_texts(&state)
                .iter()
                .any(|t| t.contains("Release plan")),
            "a draft of another session makes no toast"
        );
        apply_ext_event(
            &mut state,
            ExtSseEvent {
                module: "ask-someone".into(),
                event: "drafted".into(),
                data: json!({ "conversation": 7, "title": "Release plan" }),
            },
        );
        assert!(
            notice_texts(&state)
                .iter()
                .any(|t| t == "Pi drafted \"Release plan\". Review it in Questions."),
            "a draft of this session shows its toast: {:?}",
            notice_texts(&state)
        );
    }

    #[test]
    fn p118_answered_shows_name_or_someone() {
        let mut state = AppState::new();
        apply_ext_event(
            &mut state,
            ExtSseEvent {
                module: "pocket-ask-someone".into(),
                event: "answered".into(),
                data: json!({ "conversation": 7, "title": "Release plan", "name": null }),
            },
        );
        apply_ext_event(
            &mut state,
            ExtSseEvent {
                module: "ask-someone".into(),
                event: "answered".into(),
                data: json!({ "conversation": 7, "title": "Release date", "name": "Sam" }),
            },
        );
        let texts = notice_texts(&state);
        assert!(
            texts
                .iter()
                .any(|t| t == "Someone answered \"Release plan\"."),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t == "Sam answered \"Release date\"."),
            "{texts:?}"
        );
    }
}
