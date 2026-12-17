use pp_protocol::types::{ConversationId, ServerEvent, UsageSnapshot};
use serde_json::Value;

use crate::state::{AppState, ConnectionStatus, RoomState};

mod ext;
mod segments;
mod sessions;
mod view;

pub use segments::{ActivityItem, TranscriptSegment, build_transcript_segments};
pub use sessions::{PriorityBuckets, filter_sessions, group_sessions_priority};
pub use view::apply_live_message_delta;
use view::apply_view_payload;

fn format_usage_value(val: &Value) -> Option<String> {
    if val.is_null() {
        return None;
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if let Some(obj) = val.as_object() {
        for key in ["summary", "text", "label", "message"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        let mut parts = Vec::new();
        if let Some(cost) = obj.get("cost").and_then(Value::as_f64) {
            parts.push(format!("${cost:.2}"));
        }
        if let Some(pct) = obj
            .get("percent")
            .or_else(|| obj.get("usedPercent"))
            .and_then(Value::as_f64)
        {
            parts.push(format!("{pct:.0}% used"));
        }
        if !parts.is_empty() {
            return Some(parts.join(" · "));
        }
    }
    Some(val.to_string())
}

/// Applies an incoming typed `ServerEvent` from the background client worker onto `AppState`.
pub fn apply_server_event(state: &mut AppState, ev: ServerEvent) {
    match ev {
        ServerEvent::Connected { url } => {
            state.server_url = url.clone();
            state.connection = ConnectionStatus::Connected { url };
        }
        ServerEvent::Reconnecting { attempt, reason } => {
            state.connection = ConnectionStatus::Reconnecting {
                url: state.server_url.clone(),
                attempt,
                reason,
            };
        }
        ServerEvent::Disconnected { reason } => {
            if reason.trim().is_empty() {
                state.connection = ConnectionStatus::Disconnected;
            } else {
                state.connection = ConnectionStatus::Error { message: reason };
            }
        }
        ServerEvent::Hello(hello) => {
            let hello = *hello;
            state.connection_id = Some(hello.connection);
            state.user = hello.user;
            state.users = hello.users;
            state.models = hello.models;
            state.guard = hello.guard;
            if state.new_session_cwd.is_empty()
                && let Some(cwd) = hello
                    .server
                    .default_cwd
                    .clone()
                    .or_else(|| hello.server.home.clone())
            {
                state.new_session_cwd = cwd;
            }
            state.server_meta = hello.server;
            state.folder_favorites = hello.folder_favorites;
        }
        ServerEvent::Sessions(sessions) => {
            state.sessions = sessions;
            state.sessions_rev = state.sessions_rev.wrapping_add(1);
        }
        ServerEvent::Switched(switched) => {
            if switched.seq >= state.switch_seq {
                state.switch_seq = switched.seq;
                state.active_session = switched.conversation_id;
                if let Some(id) = switched.conversation_id {
                    state.mark_session_seen(id);
                }
            }
        }
        ServerEvent::View(view) => {
            let view = *view;
            let conv_id = view.conversation.id;
            let room = state.rooms.entry(conv_id).or_default();
            apply_view_payload(room, view);
        }
        ServerEvent::Chat(chat_ev) => {
            let room = state.rooms.entry(chat_ev.conversation_id).or_default();
            if chat_ev.full.unwrap_or(false) {
                room.chat = chat_ev.messages;
            } else {
                for msg in chat_ev.messages {
                    if let Some(existing) = room.chat.iter_mut().find(|m| m.id == msg.id) {
                        *existing = msg;
                    } else {
                        room.chat.push(msg);
                    }
                }
            }
        }
        ServerEvent::Notes(notes_ev) => {
            let room = state.rooms.entry(notes_ev.conversation_id).or_default();
            room.notes = Some(notes_ev);
        }
        ServerEvent::Presence(pres_ev) => {
            let room = state.rooms.entry(pres_ev.conversation_id).or_default();
            room.presence = pres_ev.people;
        }
        ServerEvent::Peek(peek) => {
            state.peeks.insert(peek.conversation_id, peek);
        }
        ServerEvent::Users(users) => {
            state.users = users;
        }
        ServerEvent::Models(models) => {
            state.models = models;
        }
        ServerEvent::FolderFavorites(favs) => {
            state.folder_favorites = favs;
        }
        ServerEvent::Seen(seen_map) => {
            for (k, ts) in seen_map {
                if let Ok(id) = k.parse::<ConversationId>() {
                    state.seen_at.insert(id, ts);
                }
            }
        }
        ServerEvent::Usage(val) => {
            state.usage_summary = format_usage_value(&val);
            if val.get("providers").is_some()
                && let Ok(snap) = serde_json::from_value::<UsageSnapshot>(val)
            {
                state.usage_snapshot = Some(snap);
            }
        }
        ServerEvent::Notice(notice) => {
            let level = if notice.level.trim().is_empty() {
                "info".to_string()
            } else {
                notice.level
            };
            if !notice.message.trim().is_empty() {
                state.push_notice(level, notice.message);
            }
        }
        ServerEvent::Missing(missing) => {
            state.rooms.remove(&missing.conversation_id);
            if state.active_session == Some(missing.conversation_id) {
                state.active_session = None;
            }
            if state.split_session == Some(missing.conversation_id) {
                state.split_session = None;
            }
            let message = if missing.message.trim().is_empty() {
                format!("Session #{} is no longer available", missing.conversation_id)
            } else {
                missing.message
            };
            state.push_notice("warn", message);
        }
        ServerEvent::Notify(notify) => {
            let msg = match (notify.title.trim(), notify.body.trim()) {
                ("", body) => body.to_string(),
                (title, "") => title.to_string(),
                (title, body) => format!("{title}: {body}"),
            };
            if !msg.is_empty() {
                let level = if notify.urgency.eq_ignore_ascii_case("critical") {
                    "error"
                } else {
                    "info"
                };
                state.push_notice(level, msg);
            }
        }
        ServerEvent::Closing => {
            state.connection = ConnectionStatus::Disconnected;
            state.push_notice("info", "Server is shutting down");
        }
        ServerEvent::FilesLoaded {
            conversation_id,
            files,
        } => {
            state.rooms.entry(conversation_id).or_default().files = files;
        }
        ServerEvent::FileViewed {
            conversation_id,
            view,
        } => {
            let room = state.rooms.entry(conversation_id).or_default();
            room.selected_file_path = Some(view.path.clone());
            room.selected_file_view = Some(view);
        }
        ServerEvent::ChangesLoaded {
            conversation_id,
            changes,
        } => {
            state.rooms.entry(conversation_id).or_default().changes = Some(changes);
        }
        ServerEvent::DiffLoaded {
            conversation_id,
            path,
            patch,
        } => {
            let room = state.rooms.entry(conversation_id).or_default();
            room.selected_diff_path = Some(path);
            room.selected_diff_patch = Some(patch);
        }
        ServerEvent::BranchesLoaded {
            conversation_id,
            branches,
        } => {
            state.rooms.entry(conversation_id).or_default().branches = Some(branches);
        }
        ServerEvent::PromptsLoaded {
            conversation_id,
            prompts,
        } => {
            state.rooms.entry(conversation_id).or_default().prompts = prompts;
        }
        ServerEvent::FsLoaded(fs) => {
            state.fs_browse = Some(fs);
        }
        ServerEvent::AuthEvent(auth) => {
            let label = if auth.provider_name.trim().is_empty() {
                auth.provider_id.as_str()
            } else {
                auth.provider_name.as_str()
            };
            if auth.step.eq_ignore_ascii_case("cancelled") {
                state.auth_flow = None;
                state.push_notice("info", format!("Sign-in cancelled for {label}"));
            } else if (auth.step.eq_ignore_ascii_case("done")
                || auth.step.eq_ignore_ascii_case("complete"))
                && auth.ok == Some(true)
            {
                state.auth_flow = None;
                state.push_notice("info", format!("Signed in to {label}"));
            } else {
                if let Some(err) = auth.error.as_deref()
                    && !err.trim().is_empty()
                {
                    state.push_notice("error", err);
                }
                state.auth_flow = Some(auth);
            }
        }
        ServerEvent::ExtEvent(ext) => {
            ext::apply_ext_event(state, ext);
        }
        ServerEvent::MemoryChanged => {}
        ServerEvent::PipUpdated(status) => {
            state.pip_status = status;
        }
        ServerEvent::PipView(view) => {
            let pip_room = state.pip_room.get_or_insert_with(RoomState::default);
            apply_view_payload(pip_room, *view);
        }
        ServerEvent::SubagentsBoardLoaded(entries) => {
            state.subagents_board = entries;
        }
        ServerEvent::BrowserStateLoaded {
            conversation_id,
            state: browser_state,
        } => {
            let room = state.rooms.entry(conversation_id).or_default();
            room.browser = Some(browser_state);
            room.browser_error = None;
        }
        ServerEvent::BrowserConsoleLoaded {
            conversation_id,
            entries,
        } => {
            state
                .rooms
                .entry(conversation_id)
                .or_default()
                .browser_console = entries;
        }
        ServerEvent::BrowserServersLoaded {
            conversation_id,
            servers,
        } => {
            state
                .rooms
                .entry(conversation_id)
                .or_default()
                .browser_servers = servers;
        }
        ServerEvent::ProvidersLoaded(providers) => {
            state.providers = providers;
        }
        ServerEvent::CustomProvidersLoaded(custom) => {
            state.custom_providers = custom;
        }
        ServerEvent::ClassifierModelsLoaded(models) => {
            state.classifier_models = models;
        }
        ServerEvent::UsageSnapshotLoaded(snapshot) => {
            state.usage_snapshot = Some(snapshot);
        }
        ServerEvent::SpendLoaded(spend) => {
            state.spend_summary = Some(spend);
        }
        ServerEvent::ModelAutoCompactUpdated(map) => {
            state.server_meta.model_auto_compact_at = map;
        }
        ServerEvent::SubagentModelsUpdated(models) => {
            state.server_meta.subagent_models = models;
        }
        ServerEvent::MemoryLoaded {
            conversation_id,
            view,
        } => {
            state.rooms.entry(conversation_id).or_default().memory = Some(view);
        }
        ServerEvent::BackgroundLoaded {
            conversation_id,
            tasks,
        } => {
            state.rooms.entry(conversation_id).or_default().background = tasks;
        }
        ServerEvent::BackgroundOutputLoaded {
            conversation_id,
            task_id,
            output,
        } => {
            let room = state.rooms.entry(conversation_id).or_default();
            room.selected_bg_task = Some(task_id);
            room.selected_bg_output = Some(output.text);
        }
        ServerEvent::ArtifactsLoaded(artifacts) => {
            state.artifacts = artifacts;
        }
        ServerEvent::HooksLoaded(hooks) => {
            state.hooks = Some(hooks);
        }
        ServerEvent::RunningBoardLoaded(board) => {
            state.running_board = Some(board);
        }
        ServerEvent::PiSessionsLoaded(sessions) => {
            state.pi_sessions = sessions;
        }
        ServerEvent::ExtensionsLoaded(ext) => {
            state.guard = ext.guard.clone();
            state.extensions = Some(ext);
        }
        ServerEvent::ExtensionSettingsLoaded { slug, schema } => {
            state.extension_settings.insert(slug, schema);
        }
        ServerEvent::GalleryIndexLoaded(index) => {
            state.gallery_index = Some(index);
        }
        ServerEvent::GalleryReachLoaded(reach) => {
            state.gallery_reach = reach;
        }
        ServerEvent::GalleryUpdatePreviewLoaded(preview) => {
            state.gallery_update_preview = Some(preview);
        }
        ServerEvent::DesktopThemeLoaded(theme) => {
            state.desktop_theme = theme;
        }
        ServerEvent::SessionTagsLoaded(tags) => {
            state.session_tags = tags;
            state.sessions_rev = state.sessions_rev.wrapping_add(1);
        }
        ServerEvent::UpdatesStatusLoaded(status) => {
            state.updates_status = Some(status);
        }
        ServerEvent::SharesLoaded {
            conversation_id,
            shares,
        } => {
            state.shares.insert(conversation_id, shares);
        }
        ServerEvent::InviteCreated(invite) => {
            state.active_invite = Some(invite);
        }
        ServerEvent::HistoryLoaded {
            conversation_id,
            page,
        } => {
            let room = state.rooms.entry(conversation_id).or_default();
            room.history_entries = page.entries;
            room.history_has_more = page.has_more;
            room.history_next_before = page.next_before;
        }
        ServerEvent::WorktreePreviewLoaded {
            conversation_id,
            preview,
        } => {
            if let Some(cid) = conversation_id {
                state.rooms.entry(cid).or_default().worktree_preview = Some(preview);
            }
        }
        ServerEvent::AgyRunsLoaded {
            conversation_id,
            runs,
        } => {
            ext::apply_agy_runs_loaded(state, conversation_id, runs);
        }
        ServerEvent::AskSomeoneLoaded {
            conversation_id,
            questions,
        } => {
            ext::apply_ask_someone_loaded(state, conversation_id, questions);
        }
        ServerEvent::ActionError(err) => {
            state.push_notice("error", err);
        }
    }
}
