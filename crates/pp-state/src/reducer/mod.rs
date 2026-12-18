use pp_protocol::types::{ConversationId, ServerEvent, UsageSnapshot};
use serde_json::Value;

use crate::state::{AppState, ConnectionStatus, RoomState};

mod ext;
mod paging;
mod segments;
mod sessions;
mod view;

pub use paging::{
    EARLIER_CONTEXT_ROWS, HISTORY_REQUEST_KEY, apply_context_page, apply_history_page,
    earlier_anchor, loaded_from, loaded_segments, tag_history_page,
};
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
        // Lanes: a package appends new items only at the end of its own lane.
        // ── lane: sessions.list ───────────────────────────────────────────
        //    sessions.list: add new items at the end of this lane.
        // ── end of sessions.list lane header ──
        ServerEvent::Sessions(sessions) => {
            state.sessions = sessions;
            state.sessions_rev = state.sessions_rev.wrapping_add(1);
        }
        // `switched` only acknowledges a switch that this tab asked for (TR-09, as web
        // `store.js`): the server sends it only as the answer to `/api/switch`. The session on
        // screen stays the person's choice, set by `select_session`, which also swaps the drafts
        // and loads the panels. A late echo for an older click must not move it back.
        ServerEvent::Switched(switched) => {
            if switched.seq >= state.switch_seq {
                state.switch_seq = switched.seq;
                if let Some(id) = switched.conversation_id {
                    state.mark_session_seen(id);
                }
            }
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
        ServerEvent::FsLoaded(fs) => {
            state.fs_browse = Some(fs);
        }
        // ── lane: sessions.actions ────────────────────────────────────────
        //    sessions.actions: add new items at the end of this lane.
        // ── end of sessions.actions lane header ──
        ServerEvent::SessionTagsLoaded(tags) => {
            state.session_tags = tags;
            state.sessions_rev = state.sessions_rev.wrapping_add(1);
        }
        // ── lane: sessions.find ───────────────────────────────────────────
        //    sessions.find: add new items at the end of this lane.
        // ── end of sessions.find lane header ──
        ServerEvent::HistoryLoaded {
            conversation_id,
            page,
        } => {
            let room = state.rooms.entry(conversation_id).or_default();
            apply_history_page(room, page);
        }
        // ── lane: conversation ────────────────────────────────────────────
        //    conversation: add new items at the end of this lane.
        // ── end of conversation lane header ──
        ServerEvent::View(view) => {
            let view = *view;
            let conv_id = view.conversation.id;
            let room = state.rooms.entry(conv_id).or_default();
            apply_view_payload(room, view);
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
        ServerEvent::WorktreePreviewLoaded {
            conversation_id,
            preview,
        } => {
            if let Some(cid) = conversation_id {
                state.rooms.entry(cid).or_default().worktree_preview = Some(preview);
            }
        }
        // ── lane: composer.send ───────────────────────────────────────────
        //    composer.send: add new items at the end of this lane.
        // ── end of composer.send lane header ──
        // ── lane: composer.queue ──────────────────────────────────────────
        //    composer.queue: add new items at the end of this lane.
        // ── end of composer.queue lane header ──
        // ── lane: composer.input ──────────────────────────────────────────
        //    composer.input: add new items at the end of this lane.
        // ── end of composer.input lane header ──
        // ── lane: composer.slash ──────────────────────────────────────────
        //    composer.slash: add new items at the end of this lane.
        // ── end of composer.slash lane header ──
        // ── lane: transcript.view ─────────────────────────────────────────
        //    transcript.view: add new items at the end of this lane.
        // ── end of transcript.view lane header ──
        // ── lane: transcript.tools ────────────────────────────────────────
        //    transcript.tools: add new items at the end of this lane.
        // ── end of transcript.tools lane header ──
        // ── lane: transcript.cards ────────────────────────────────────────
        //    transcript.cards: add new items at the end of this lane.
        // ── end of transcript.cards lane header ──
        ServerEvent::ArtifactsLoaded(artifacts) => {
            state.artifacts = artifacts;
        }
        ServerEvent::SharesLoaded {
            conversation_id,
            shares,
        } => {
            state.shares.insert(conversation_id, shares);
        }
        ServerEvent::AskSomeoneLoaded {
            conversation_id,
            questions,
        } => {
            ext::apply_ask_someone_loaded(state, conversation_id, questions);
        }
        // ── lane: transcript.live ─────────────────────────────────────────
        //    transcript.live: add new items at the end of this lane.
        // ── end of transcript.live lane header ──
        // ── lane: settings.providers ──────────────────────────────────────
        //    settings.providers: add new items at the end of this lane.
        // ── end of settings.providers lane header ──
        ServerEvent::Models(models) => {
            state.models = models;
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
        ServerEvent::ProvidersLoaded(providers) => {
            state.providers = providers;
        }
        ServerEvent::CustomProvidersLoaded(custom) => {
            state.custom_providers = custom;
        }
        // ── lane: settings.server ─────────────────────────────────────────
        //    settings.server: add new items at the end of this lane.
        // ── end of settings.server lane header ──
        ServerEvent::ClassifierModelsLoaded(models) => {
            state.classifier_models = models;
        }
        ServerEvent::ModelAutoCompactUpdated(map) => {
            state.server_meta.model_auto_compact_at = map;
        }
        ServerEvent::SubagentModelsUpdated(models) => {
            state.server_meta.subagent_models = models;
        }
        ServerEvent::UpdatesStatusLoaded(status) => {
            state.updates_status = Some(status);
        }
        // ── lane: settings.usage ──────────────────────────────────────────
        //    settings.usage: add new items at the end of this lane.
        // ── end of settings.usage lane header ──
        ServerEvent::Usage(val) => {
            state.usage_summary = format_usage_value(&val);
            if val.get("providers").is_some()
                && let Ok(snap) = serde_json::from_value::<UsageSnapshot>(val)
            {
                state.usage_snapshot = Some(snap);
            }
        }
        ServerEvent::UsageSnapshotLoaded(snapshot) => {
            state.usage_snapshot = Some(snapshot);
        }
        ServerEvent::SpendLoaded(spend) => {
            state.spend_summary = Some(spend);
        }
        // ── lane: tools.memory_schedules ──────────────────────────────────
        //    tools.memory_schedules: add new items at the end of this lane.
        // ── end of tools.memory_schedules lane header ──
        ServerEvent::MemoryChanged => {}
        ServerEvent::MemoryLoaded {
            conversation_id,
            view,
        } => {
            state.rooms.entry(conversation_id).or_default().memory = Some(view);
        }
        // ── lane: tools.hooks_background ──────────────────────────────────
        //    tools.hooks_background: add new items at the end of this lane.
        // ── end of tools.hooks_background lane header ──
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
        ServerEvent::HooksLoaded(hooks) => {
            state.hooks = Some(hooks);
        }
        ServerEvent::PiSessionsLoaded(sessions) => {
            state.pi_sessions = sessions;
        }
        // ── lane: boards.running ──────────────────────────────────────────
        //    boards.running: add new items at the end of this lane.
        // ── end of boards.running lane header ──
        ServerEvent::RunningBoardLoaded(board) => {
            state.running_board = Some(board);
        }
        // ── lane: boards.team ─────────────────────────────────────────────
        //    boards.team: add new items at the end of this lane.
        // ── end of boards.team lane header ──
        ServerEvent::Peek(peek) => {
            state.peeks.insert(peek.conversation_id, peek);
        }
        ServerEvent::SubagentsBoardLoaded(entries) => {
            state.subagents_board = entries;
        }
        // ── lane: panels.changes ──────────────────────────────────────────
        //    panels.changes: add new items at the end of this lane.
        // ── end of panels.changes lane header ──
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
        // ── lane: panels.files_browser ────────────────────────────────────
        //    panels.files_browser: add new items at the end of this lane.
        // ── end of panels.files_browser lane header ──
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
        // ── lane: people ──────────────────────────────────────────────────
        //    people: add new items at the end of this lane.
        // ── end of people lane header ──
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
        ServerEvent::Users(users) => {
            state.users = users;
        }
        ServerEvent::InviteCreated(invite) => {
            state.active_invite = Some(invite);
        }
        // ── lane: appearance ──────────────────────────────────────────────
        //    appearance: add new items at the end of this lane.
        // ── end of appearance lane header ──
        ServerEvent::DesktopThemeLoaded(theme) => {
            state.desktop_theme = theme;
        }
        // The server's theme list (WP-03 type). The SSE parser does not emit it yet (WP-10); the state
        // keeps no server themes yet (WP-29).
        ServerEvent::Themes(_) => {}
        // ── lane: extensions.ui ───────────────────────────────────────────
        //    extensions.ui: add new items at the end of this lane.
        // ── end of extensions.ui lane header ──
        ServerEvent::ExtEvent(ext) => {
            ext::apply_ext_event(state, ext);
        }
        ServerEvent::ExtensionsLoaded(ext) => {
            state.guard = ext.guard.clone();
            state.extensions = Some(ext);
        }
        ServerEvent::ExtensionSettingsLoaded { slug, schema } => {
            state.extension_settings.insert(slug, schema);
        }
        // ── lane: extensions.gallery ──────────────────────────────────────
        //    extensions.gallery: add new items at the end of this lane.
        // ── end of extensions.gallery lane header ──
        ServerEvent::GalleryIndexLoaded(index) => {
            state.gallery_index = Some(index);
        }
        ServerEvent::GalleryReachLoaded(reach) => {
            state.gallery_reach = reach;
        }
        ServerEvent::GalleryUpdatePreviewLoaded(preview) => {
            state.gallery_update_preview = Some(preview);
        }
        // ── lane: extensions.relay ────────────────────────────────────────
        //    extensions.relay: add new items at the end of this lane.
        // ── end of extensions.relay lane header ──
        // ── lane: extensions.sandbox ──────────────────────────────────────
        //    extensions.sandbox: add new items at the end of this lane.
        // ── end of extensions.sandbox lane header ──
        // ── lane: design ──────────────────────────────────────────────────
        //    design: add new items at the end of this lane.
        // ── end of design lane header ──
        // ── lane: agy ─────────────────────────────────────────────────────
        //    agy: add new items at the end of this lane.
        // ── end of agy lane header ──
        ServerEvent::AgyRunsLoaded {
            conversation_id,
            runs,
        } => {
            ext::apply_agy_runs_loaded(state, conversation_id, runs);
        }
        // ── lane: pip_voice ───────────────────────────────────────────────
        //    pip_voice: add new items at the end of this lane.
        // ── end of pip_voice lane header ──
        ServerEvent::PipUpdated(status) => {
            state.pip_status = status;
        }
        ServerEvent::PipView(view) => {
            let pip_room = state.pip_room.get_or_insert_with(RoomState::default);
            apply_view_payload(pip_room, *view);
        }
        // ── lane: notify ──────────────────────────────────────────────────
        //    notify: add new items at the end of this lane.
        // ── end of notify lane header ──
        ServerEvent::Notice(notice) => {
            let level = if notice.level.trim().is_empty() {
                "info".to_string()
            } else {
                notice.level
            };
            if !notice.message.trim().is_empty() {
                // ST-22 follow-up: pass `notice.link` once `NoticeEvent.link` is added with the
                // worker struct initializers (see issues/INBOX.md).
                state.push_server_notice(level, notice.message, None);
            }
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
                state.push_server_notice(level, msg, None);
            }
        }
        // ── lane: protocol ────────────────────────────────────────────────
        //    protocol: add new items at the end of this lane.
        // ── end of protocol lane header ──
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
        ServerEvent::Closing => {
            state.connection = ConnectionStatus::Disconnected;
            state.push_notice("info", "Server is shutting down");
        }
        ServerEvent::ActionError(err) => {
            state.push_notice("error", err);
        }
    }
}
