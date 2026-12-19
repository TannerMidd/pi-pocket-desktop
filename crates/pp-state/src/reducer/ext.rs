use pp_protocol::types::{
    AgyRunSummary, AskSomeoneQuestion, ConversationId, ExtSseEvent, ExtensionSettingsSchema,
    UpdatesStatus,
};
use serde_json::Value;

use crate::state::AppState;

const MAX_EXT_STATUSES: usize = 64;

fn is_ask_someone_module(module: &str) -> bool {
    module == "ask-someone"
        || module == "pocket-ask-someone"
        || module.ends_with("-ask-someone")
}

fn parse_conv_id(val: Option<&Value>) -> Option<ConversationId> {
    val.and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    })
}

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
        "drafted" if is_ask_someone_module(&ext.module) => {
            if let Some(conv_id) = parse_conv_id(ext.data.get("conversation"))
                && state.active_session == Some(conv_id)
                && let Some(title) = ext
                    .data
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
            {
                state.push_notice(
                    "info",
                    format!("Pi drafted \"{title}\". Review it in Questions."),
                );
            }
        }
        "answered" if is_ask_someone_module(&ext.module) => {
            if let Some(title) = ext
                .data
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                let who = ext
                    .data
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .unwrap_or("Someone");
                state.push_notice("info", format!("{who} answered \"{title}\"."));
            }
        }
        "status" => {
            if ext.module == "updates"
                && let Ok(status) = serde_json::from_value::<UpdatesStatus>(ext.data.clone())
            {
                state.updates_status = Some(Box::new(status));
            }
            let key = ext.module.trim().to_string();
            if !key.is_empty()
                && ext.data.is_object()
                && (state.ext_statuses.contains_key(&key)
                    || state.ext_statuses.len() < MAX_EXT_STATUSES)
            {
                state.ext_statuses.insert(key, ext.data);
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

    #[test]
    fn p274_ask_someone_drafted_and_answered_push_web_notices() {
        let mut st = AppState {
            active_session: Some(42),
            ..Default::default()
        };

        // Drafted on another conversation: ignored.
        apply_ext_event(
            &mut st,
            ExtSseEvent {
                module: "ask-someone".into(),
                event: "drafted".into(),
                data: json!({ "conversation": 99, "title": "Other chat" }),
            },
        );
        assert!(st.notices.is_empty());

        // Drafted on active conversation: pushes notice.
        apply_ext_event(
            &mut st,
            ExtSseEvent {
                module: "ask-someone".into(),
                event: "drafted".into(),
                data: json!({ "conversation": 42, "title": "Deploy window?" }),
            },
        );
        assert_eq!(
            st.notices.last().map(|n| n.message.as_str()),
            Some("Pi drafted \"Deploy window?\". Review it in Questions.")
        );

        // Answered with explicit name and with missing name.
        apply_ext_event(
            &mut st,
            ExtSseEvent {
                module: "ask-someone".into(),
                event: "answered".into(),
                data: json!({ "conversation": 42, "title": "Deploy window?", "name": "Sam" }),
            },
        );
        assert_eq!(
            st.notices.last().map(|n| n.message.as_str()),
            Some("Sam answered \"Deploy window?\".")
        );

        apply_ext_event(
            &mut st,
            ExtSseEvent {
                module: "pocket-ask-someone".into(),
                event: "answered".into(),
                data: json!({ "conversation": 42, "title": "Budget?", "name": null }),
            },
        );
        assert_eq!(
            st.notices.last().map(|n| n.message.as_str()),
            Some("Someone answered \"Budget?\".")
        );
    }

    #[test]
    fn p274_generic_ext_status_events_are_recorded_and_bounded() {
        let mut st = AppState::default();
        apply_ext_event(
            &mut st,
            ExtSseEvent {
                module: "hush".into(),
                event: "status".into(),
                data: json!({ "state": "ready", "tier": "base" }),
            },
        );
        assert_eq!(
            st.ext_statuses
                .get("hush")
                .and_then(|v| v.get("state"))
                .and_then(Value::as_str),
            Some("ready")
        );

        for i in 0..(MAX_EXT_STATUSES + 10) {
            apply_ext_event(
                &mut st,
                ExtSseEvent {
                    module: format!("mod-{i}"),
                    event: "status".into(),
                    data: json!({ "ok": true }),
                },
            );
        }
        assert_eq!(st.ext_statuses.len(), MAX_EXT_STATUSES);
    }
}
