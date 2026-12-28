use pp_protocol::types::{ConversationId, ServerEvent, UsageSnapshot};
use serde_json::Value;

use crate::state::{ActiveModal, AppState, ConnectionStatus, InspectorTab};
#[cfg(test)]
use crate::state::RoomState;

mod connection;
mod ext;
mod paging;
mod segments;
mod sessions;
mod view;

pub use connection::{
    CANNOT_REACH_SERVER, CONNECTION_DROPPED, CONNECTION_FAILED, CONNECTION_REFUSED, ConnectFailure,
    INVALID_SERVER_ADDRESS, NO_SUCH_HOST, REQUEST_TIMED_OUT, SERVER_CLOSED_CONNECTION,
    SERVER_STOPPED_ANSWERING, connect_failure, readable_connection_error, server_host_label,
};
pub use paging::{
    EARLIER_CONTEXT_ROWS, HISTORY_REQUEST_KEY, apply_context_page, apply_history_page,
    earlier_anchor, loaded_from, loaded_segments, tag_history_page,
};
pub use segments::{
    ActivityItem, TranscriptPart, TranscriptSegment, build_transcript_parts,
    build_transcript_segments,
};
pub use sessions::{PriorityBuckets, filter_sessions, group_sessions_priority};
use view::apply_view_payload;
pub use view::{LiveMisfit, apply_live_message_delta, merge_context_page};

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
        ServerEvent::Workspaces(workspaces) => state.set_workspaces(Some(workspaces)),
        ServerEvent::Seen(seen_map) => {
            let mut changed = false;
            for (k, ts) in seen_map {
                if let Ok(id) = k.parse::<ConversationId>() {
                    match state.seen_at.get_mut(&id) {
                        Some(existing) => {
                            if ts > *existing {
                                *existing = ts;
                                changed = true;
                            }
                        }
                        None => {
                            state.seen_at.insert(id, ts);
                            changed = true;
                        }
                    }
                }
            }
            // A read on another device must reach the sidebar memo (X-149).
            if changed {
                state.sessions_rev = state.sessions_rev.wrapping_add(1);
            }
        }
        ServerEvent::Missing(missing) => {
            state.rooms.remove(&missing.conversation_id);
            if state.active_session == Some(missing.conversation_id) {
                let message = if missing.message.trim().is_empty() {
                    "This session is gone".to_string()
                } else {
                    missing.message.trim().to_string()
                };
                let mut room = crate::state::RoomState::default();
                room.header.id = missing.conversation_id;
                room.missing = Some(message);
                state.rooms.insert(missing.conversation_id, room);
            }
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
            if apply_view_payload(room, view).is_err() {
                state.resync_needed = true;
            }
            view::note_room_shown(state, conv_id);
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
            cwd,
            preview,
        } => {
            let folder_cwd = cwd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    preview
                        .extra
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .or_else(|| preview.path.as_deref().map(str::trim).filter(|s| !s.is_empty()))
                .or_else(|| {
                    conversation_id.and_then(|cid| {
                        state
                            .rooms
                            .get(&cid)
                            .map(|r| r.header.cwd.trim())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                state
                                    .sessions
                                    .iter()
                                    .find(|s| s.id == cid)
                                    .map(|s| s.cwd.trim())
                                    .filter(|s| !s.is_empty())
                            })
                    })
                })
                .or_else(|| {
                    if conversation_id.is_some() {
                        return None;
                    }
                    let cwd = state.new_session_cwd.trim();
                    (!cwd.is_empty()).then_some(cwd)
                })
                .map(str::to_string);

            if let Some(cwd) = folder_cwd {
                state.worktree_previews.insert(cwd, preview.clone());
            }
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
            state.apply_auth_event(auth);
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
            state.updates_status = Some(Box::new(status));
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
        ServerEvent::MemoryChanged => {
            state.memory_rev = state.memory_rev.wrapping_add(1);
        }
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
            state.background_rev = state.background_rev.wrapping_add(1);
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
            state.background_rev = state.background_rev.wrapping_add(1);
        }
        // ── lane: boards.team ─────────────────────────────────────────────
        //    boards.team: add new items at the end of this lane.
        // ── end of boards.team lane header ──
        ServerEvent::Peek(peek) => {
            state.peeks.insert(peek.conversation_id, peek);
            state.peeks_rev = state.peeks_rev.wrapping_add(1);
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
            state.prune_viewed_diffs_for_changes(conversation_id, &changes);
            let room = state.rooms.entry(conversation_id).or_default();
            room.changes_error = None;
            room.changes = Some(changes);
        }
        ServerEvent::DiffLoaded {
            conversation_id,
            path,
            patch,
        } => {
            state.record_diff_patch_loaded(conversation_id, &path, &patch);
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
            request_id,
            result,
        } => {
            if let Some(room) = state.rooms.get_mut(&conversation_id)
                && room.file_view_request == Some(request_id)
            {
                room.file_view_request = None;
                match result {
                    Ok(view) => {
                        // The server resolves aliases like `./src/a.rs`. Its display path
                        // matches the session tree; the viewer keeps the absolute path.
                        room.selected_file_path = Some(if view.display.is_empty() {
                            view.path.clone()
                        } else {
                            view.display.clone()
                        });
                        room.selected_file_view = Some(view);
                        room.file_view_error = None;
                    }
                    Err(error) => {
                        room.selected_file_view = None;
                        room.file_view_error = Some(error);
                    }
                }
            }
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
            view::cap_chat(&mut room.chat);
        }
        ServerEvent::Notes(notes_ev) => {
            let room = state.rooms.entry(notes_ev.conversation_id).or_default();
            if room
                .notes
                .as_ref()
                .is_none_or(|kept| notes_ev.rev > kept.rev)
            {
                room.notes = Some(notes_ev);
            }
        }
        ServerEvent::Presence(pres_ev) => {
            let room = state.rooms.entry(pres_ev.conversation_id).or_default();
            room.presence = pres_ev.people;
        }
        ServerEvent::Users(users) => {
            if !state.user.id.is_empty()
                && let Some(me) = users.iter().find(|u| u.id == state.user.id)
            {
                state.user.name = me.name.clone();
                state.user.role = me.role.clone();
                state.user.sessions = me.sessions.clone();
            }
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
        // The server's theme list: a theme came, changed, or went (P-051). The stylesheet tokens read
        // before stay for each theme whose files did not change.
        ServerEvent::Themes(list) => {
            state.server_themes = Some(crate::themes::server_themes_from_wire(
                state.server_themes.take(),
                &list,
            ));
        }
        // ── lane: extensions.ui ───────────────────────────────────────────
        //    extensions.ui: add new items at the end of this lane.
        // ── end of extensions.ui lane header ──
        ServerEvent::ExtEvent(ext) => {
            ext::apply_ext_event(state, ext);
        }
        // The window reads the list again, in order (`DesktopState::load_features`).
        ServerEvent::ExtensionsChanged | ServerEvent::Widget(_) => {}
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
            let pip_room = state.pip_room.get_or_insert_with(Box::default);
            if apply_view_payload(pip_room, *view).is_err() {
                state.resync_needed = true;
            }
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
                if let Some(origin) = notice
                    .server_origin
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let matches_current = match (
                        normalize_origin(origin),
                        normalize_origin(&state.server_url),
                    ) {
                        (Some(a), Some(b)) => a == b,
                        _ => {
                            !state.server_url.trim().is_empty()
                                && normalize_server_url(origin)
                                    == normalize_server_url(&state.server_url)
                        }
                    };
                    if matches_current {
                        // Tagged with a server origin (X-162): belongs to that server, never a
                        // connection notice, so a switch to another server clears it even if it
                        // arrived while the stream was reconnecting.
                        state.push_server_notice(level, notice.message, notice.link);
                    }
                } else if notice.link.is_none() && !state.connection.is_connected() {
                    // No server origin and no server stream is open: the worker tells about the
                    // connection (SC-01).
                    state.push_connection_notice(level, notice.message);
                } else {
                    state.push_server_notice(level, notice.message, notice.link);
                }
            }
        }
        // The desktop drops an `embedder-notify` that is old news (its session is archived, or
        // what it reports happened before this app connected) before it gets here, by the rule
        // of its OS notifications (`pp-desktop` `notify::notify_verdict`, L-018). What is left
        // shows as a notice that opens its session (P-047).
        ServerEvent::Notify(notify) => {
            let link = notify.session_link();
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
                state.push_server_notice(level, msg, link);
            }
        }
        // ── lane: protocol ────────────────────────────────────────────────
        //    protocol: add new items at the end of this lane.
        // ── end of protocol lane header ──
        ServerEvent::Connected { url } => {
            if starts_other_server(state, &url) {
                reset_server_scope(state);
            }
            let origin = normalize_origin(&url);
            if state.connect_keeps_current {
                // SF-01: the working connection connected again while a Connect try waits for
                // the new address. The key of the try is not confirmed by this connection.
            } else if let Some((pending_origin, token)) = state.pending_connect_token.take() {
                let found = std::mem::take(&mut state.pending_token_found);
                if origin.as_deref() == Some(pending_origin.as_str()) {
                    if token.is_empty() {
                        state.server_tokens.remove(&pending_origin);
                        state.found_token_origins.remove(&pending_origin);
                    } else {
                        // SF-02: every key that connects is kept for its origin; a key that the
                        // app found itself is never shown in the Connect dialog.
                        if found {
                            state.found_token_origins.insert(pending_origin.clone());
                        } else {
                            state.found_token_origins.remove(&pending_origin);
                        }
                        state.server_tokens.insert(pending_origin, token.clone());
                    }
                    state.server_token = token;
                } else {
                    state.server_token = origin
                        .as_deref()
                        .and_then(|o| state.server_tokens.get(o))
                        .cloned()
                        .unwrap_or_default();
                }
            } else if origin != normalize_origin(&state.server_url) {
                state.server_token = origin
                    .as_deref()
                    .and_then(|o| state.server_tokens.get(o))
                    .cloned()
                    .unwrap_or_default();
            }
            // Any connection ends the first try of a submitted address; the try of this
            // address closes its Connect dialog (SB-04). A try that keeps the working
            // connection waits for its own answer (SF-01).
            if !state.connect_keeps_current
                && let Some(trial) = state.connect_trial.take()
            {
                state.connect_error = None;
                if normalize_server_url(&trial) == normalize_server_url(&url)
                    && state.active_modal == Some(ActiveModal::Connect)
                {
                    state.active_modal = None;
                }
            }
            state.server_url = url.clone();
            state.connection = ConnectionStatus::Connected { url };
        }
        ServerEvent::Reconnecting { attempt, reason } => {
            let reason = readable_connection_error(&reason);
            note_connect_failure(state, &reason);
            state.connection = ConnectionStatus::Reconnecting {
                url: state.server_url.clone(),
                attempt,
                reason,
            };
        }
        ServerEvent::Disconnected { reason } => {
            let reason = readable_connection_error(&reason);
            if reason.is_empty() {
                state.connection = ConnectionStatus::Disconnected;
            } else {
                note_connect_failure(state, &reason);
                state.connection = ConnectionStatus::Error { message: reason };
            }
        }
        ServerEvent::Hello(hello) => {
            let hello = *hello;
            if is_other_person(state, &hello.user.id) {
                reset_server_scope(state);
            }
            let server_now = crate::priority::hello_now(&hello.server);
            state.seen_clock.on_hello(server_now, crate::priority::local_now_ms());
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
            *state.server_meta = hello.server;
            // The Browser panel of a feature that is off now has nothing to show.
            if state.inspector == InspectorTab::Browser && !state.feature_on("browser") {
                state.inspector = InspectorTab::None;
            }
            // Nor have the tags: a filter by one would hide sessions, with no control to clear it.
            if !state.ui_module_on("session-tags") {
                state.session_tags.clear();
                state.tag_filter.clear();
            }
            state.folder_favorites = hello.folder_favorites;
            state.set_workspaces(hello.workspaces);
            state.server_themes = Some(crate::themes::server_themes_from_wire(
                state.server_themes.take(),
                &hello.themes,
            ));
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

/// Notes a failure of the first connection to the address that the person submitted in the
/// Connect dialog: the dialog shows the readable `reason`, and the first failure opens the
/// dialog again if the person closed it. A connection that worked before has no try, and keeps
/// its quiet retry in the status line (SB-04).
fn note_connect_failure(state: &mut AppState, reason: &str) {
    // A failure of the working connection is not the answer of a try that keeps it (SF-01).
    if state.connect_trial.is_none() || state.connect_keeps_current {
        return;
    }
    let first = state.connect_error.is_none();
    state.connect_error = Some(reason.to_string());
    if first {
        state.active_modal = Some(ActiveModal::Connect);
    }
}

// ── Server change (ST-14, TR-12) ─────────────────────────────────────────────

/// `url` in the form that two addresses of one server share: no space, no trailing `/`, and the
/// scheme and host in lower case.
pub fn normalize_server_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            format!(
                "{}://{}{path}",
                scheme.to_ascii_lowercase(),
                host.to_ascii_lowercase()
            )
        }
        None => url.to_ascii_lowercase(),
    }
}

/// Normalized origin (`scheme://host:port`, lower case) for an `http` or `https` server URL.
///
/// Default ports (`80` for `http`, `443` for `https`) are made explicit so equivalent spellings
/// share one key, and paths, queries, fragments, and userinfo are stripped (SEC-05).
pub fn normalize_origin(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    let default_port: u16 = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };

    let auth_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let host_port = match authority.rsplit_once('@') {
        Some((_, hp)) => hp,
        None => authority,
    };
    if host_port.is_empty() {
        return None;
    }

    let (host, port) = if let Some(after_open) = host_port.strip_prefix('[') {
        let close = after_open.find(']')?;
        let inner = &after_open[..close];
        if inner.is_empty() || inner.bytes().any(|b| b.is_ascii_whitespace() || b < 0x20) {
            return None;
        }
        let after_close = &after_open[close + 1..];
        let port = if after_close.is_empty() {
            default_port
        } else {
            let port_str = after_close.strip_prefix(':')?;
            if port_str.is_empty() {
                default_port
            } else {
                port_str.parse::<u16>().ok()?
            }
        };
        (format!("[{}]", inner.to_ascii_lowercase()), port)
    } else {
        let (h, port) = match host_port.split_once(':') {
            Some((h, port_str)) => {
                if port_str.contains(':') {
                    return None;
                }
                let port = if port_str.is_empty() {
                    default_port
                } else {
                    port_str.parse::<u16>().ok()?
                };
                (h, port)
            }
            None => (host_port, default_port),
        };
        if h.is_empty()
            || h.bytes()
                .any(|b| b.is_ascii_whitespace() || b < 0x20 || b == b'[' || b == b']')
        {
            return None;
        }
        (h.to_ascii_lowercase(), port)
    };

    Some(format!("{scheme}://{host}:{port}"))
}

/// `true` when a new connection to `url` goes to another server than the one whose state this
/// app shows. Only after a `hello` (a connection id): before it, the state holds no server data.
pub fn starts_other_server(state: &AppState, url: &str) -> bool {
    state.connection_id.is_some()
        && normalize_server_url(url) != normalize_server_url(&state.server_url)
}

/// `true` when a `hello` names another person than the one whose state this app shows (web
/// `store.js` `accountChanged` and `forgetKept`).
pub fn is_other_person(state: &AppState, user_id: &str) -> bool {
    state.connection_id.is_some() && state.user.id != user_id
}

/// Forgets the state that belongs to one server and one person: sessions, rooms, the open
/// session, seen marks, peeks, shares, tags, boards, PiP, extension and provider lists, and
/// the server clock (`seen_clock`), so the next `hello` sets it from the new server.
///
/// Keeps the connection fields (`connection`, `server_url`, `server_token`, `tab_id`,
/// `switch_seq`, `connect_trial`, `connect_error`, `connect_keeps_current`, the in-memory keys
/// `server_tokens` and `found_token_origins`), the notices about the connection itself,
/// the look, and the local prefs (pins, drafts, sent history, favorite models, cleared work,
/// tag filter). Viewed marks and sidebar fold state (`closed_groups`, X-329) move with the
/// server scope on the desktop (`forget_server_scope` -> `stash_kept_scope`) and come back at
/// the next `hello` of that scope. The other notices (with their Undo and links) belonged to
/// the old server and go (SC-01).
pub fn reset_server_scope(state: &mut AppState) {
    state.notices.retain(|n| n.connection);
    state.connection_id = None;
    state.users.clear();
    state.models.clear();
    state.guard = Default::default();
    *state.server_meta = Default::default();
    state.folder_favorites.clear();
    state.workspaces = None;
    state.workspace = None;
    state.workspace_followed = None;
    state.usage_summary = None;

    state.sessions.clear();
    state.sessions_rev = state.sessions_rev.wrapping_add(1);
    state.active_session = None;
    state.rooms.clear();
    state.peeks.clear();
    state.seen_at.clear();
    state.seen_clock = Default::default();
    state.history_idx = None;
    state.quoted_entries.clear();
    state.people_quote = None;
    state.expanded_tools.clear();
    state.expanded_groups.clear();
    state.expanded_thoughts.clear();

    state.active_modal = None;
    state.fs_browse = None;
    state.new_session_cwd.clear();
    state.worktree_previews.clear();

    state.providers.clear();
    state.custom_providers.clear();
    state.classifier_models.clear();
    state.auth_flow = None;
    state.auth_flows_ended.clear();
    state.auth_login_requested = None;
    state.usage_snapshot = None;
    state.spend_summary = None;
    state.extensions = None;
    state.selected_extension_file = None;
    state.extension_settings.clear();
    state.gallery_index = None;
    state.gallery_reach.clear();
    state.gallery_update_preview = None;
    state.artifacts.clear();
    state.hooks = None;
    state.running_board = None;
    state.subagents_board.clear();
    state.pi_sessions.clear();
    state.pip_status = None;
    state.pip_room = None;
    state.session_tags.clear();
    state.updates_status = None;
    state.shares.clear();
    state.active_invite = None;
    state.multi_selected.clear();
    state.expanded_families.clear();
    state.stale_viewed_diffs.clear();
}

#[cfg(test)]
mod t18_tests {
    use pp_protocol::types::{HelloPayload, ServerEvent, ServerMeta, SessionListItem, UserInfo};
    use serde_json::json;

    use super::*;

    fn hello(user: &str, now: u64) -> ServerEvent {
        let mut server = ServerMeta {
            default_cwd: Some(format!("/home/{user}")),
            ..Default::default()
        };
        server.extra.insert("now".into(), json!(now));
        ServerEvent::Hello(Box::new(HelloPayload {
            connection: format!("conn-{user}"),
            user: UserInfo {
                id: user.into(),
                name: user.into(),
                role: "owner".into(),
                sessions: None,
            },
            users: Vec::new(),
            models: Vec::new(),
            guard: Default::default(),
            server,
            folder_favorites: Vec::new(),
            themes: Vec::new(),
            workspaces: None,
        }))
    }

    /// A state that a `hello` of `user` on server A filled: rooms, an open session, seen marks.
    fn on_server_a(user: &str) -> AppState {
        let mut st = AppState::default();
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4001".into(),
            },
        );
        apply_server_event(&mut st, hello(user, 1_000));
        apply_server_event(
            &mut st,
            ServerEvent::Sessions(vec![SessionListItem {
                id: 7,
                ..Default::default()
            }]),
        );
        st.rooms.insert(7, RoomState::default());
        st.active_session = Some(7);
        st.seen_at.insert(7, 500);
        st.session_tags.insert(7, vec!["a".into()]);
        st.pin_session(7);
        st.drafts.insert(7, "my draft".into());
        st
    }

    #[test]
    fn t18_st14_hello_of_another_person_forgets_rooms_and_open_session() {
        let mut st = on_server_a("alice");
        assert_eq!(st.seen_clock.since, Some(1_000));

        apply_server_event(&mut st, hello("bob", 9_000));

        assert!(st.rooms.is_empty());
        assert_eq!(st.active_session, None);
        assert!(st.sessions.is_empty());
        assert!(st.seen_at.is_empty());
        assert!(st.session_tags.is_empty());
        assert_eq!(st.user.id, "bob");
        assert_eq!(st.connection_id.as_deref(), Some("conn-bob"));
        assert_eq!(st.new_session_cwd, "/home/bob", "the new server's folder");
        assert_eq!(st.seen_clock.since, Some(9_000), "the new server's clock");
        assert!(st.pinned_sessions.contains(&7), "local prefs stay");
        assert_eq!(st.drafts.get(&7).map(String::as_str), Some("my draft"));
    }

    #[test]
    fn a_hello_without_session_tags_ends_the_tag_filter() {
        let mut st = on_server_a("alice");
        st.tag_filter = vec!["a".into()];
        let hello_with = |extension: &str| {
            let ServerEvent::Hello(mut payload) = hello("alice", 9_000) else {
                unreachable!()
            };
            payload.server.extensions = vec![extension.into()];
            ServerEvent::Hello(payload)
        };
        apply_server_event(&mut st, hello_with("pocket-session-tags"));
        assert_eq!((st.tag_filter.len(), st.session_tags.len()), (1, 1));
        apply_server_event(&mut st, hello_with("pocket-prompt"));
        assert!(st.tag_filter.is_empty() && st.session_tags.is_empty());
    }

    #[test]
    fn t18_st14_hello_of_the_same_person_keeps_rooms() {
        let mut st = on_server_a("alice");
        apply_server_event(&mut st, hello("alice", 9_000));
        assert!(st.rooms.contains_key(&7));
        assert_eq!(st.active_session, Some(7));
        assert_eq!(st.seen_clock.since, Some(1_000), "a reconnect keeps since");
    }

    #[test]
    fn t18_st14_connected_to_another_server_forgets_rooms() {
        let mut st = on_server_a("alice");
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4001/".into(),
            },
        );
        assert!(st.rooms.contains_key(&7), "the same server, other spelling");

        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4002".into(),
            },
        );
        assert!(st.rooms.is_empty());
        assert_eq!(st.active_session, None);
        assert_eq!(st.connection_id, None);
        assert_eq!(st.seen_clock, Default::default());
        assert_eq!(st.server_url, "http://127.0.0.1:4002");
        apply_server_event(&mut st, hello("alice", 9_000));
        assert_eq!(st.seen_clock.since, Some(9_000));
    }

    #[test]
    fn t18_st14_first_connection_keeps_what_the_app_had() {
        let mut st = AppState {
            server_url: "http://127.0.0.1:8787".into(),
            active_session: Some(3),
            ..Default::default()
        };
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4001".into(),
            },
        );
        apply_server_event(&mut st, hello("alice", 1_000));
        assert_eq!(st.active_session, Some(3));
    }

    #[test]
    fn t18_st14_normalize_server_url() {
        assert_eq!(
            normalize_server_url(" HTTP://LocalHost:8787/ "),
            "http://localhost:8787"
        );
        assert_eq!(
            normalize_server_url("https://Pocket.Example/base/Path/"),
            "https://pocket.example/base/Path"
        );
    }

    #[test]
    fn t22_sec05_normalize_origin_handles_ports_case_paths_ipv6_and_invalid() {
        assert_eq!(
            normalize_origin("http://127.0.0.1:4001"),
            Some("http://127.0.0.1:4001".into())
        );
        assert_eq!(
            normalize_origin(" HTTP://127.0.0.1:4001/some/path?q=1#frag "),
            Some("http://127.0.0.1:4001".into())
        );
        assert_eq!(
            normalize_origin("http://Example.COM/a/b"),
            Some("http://example.com:80".into())
        );
        assert_eq!(
            normalize_origin("http://example.com:80/other"),
            Some("http://example.com:80".into())
        );
        assert_eq!(
            normalize_origin("HTTPS://Example.COM"),
            Some("https://example.com:443".into())
        );
        assert_eq!(
            normalize_origin("https://example.com:443/x"),
            Some("https://example.com:443".into())
        );
        assert_eq!(
            normalize_origin("https://good.com\\.evil.com/"),
            Some("https://good.com:443".into())
        );
        assert_eq!(
            normalize_origin("http://user:pass@Example.COM:8787/api"),
            Some("http://example.com:8787".into())
        );
        assert_eq!(
            normalize_origin("http://[::1]:8787/foo"),
            Some("http://[::1]:8787".into())
        );
        assert_eq!(
            normalize_origin("http://[::1]/foo"),
            Some("http://[::1]:80".into())
        );
        assert_eq!(normalize_origin(""), None);
        assert_eq!(normalize_origin("http://"), None);
        assert_eq!(normalize_origin("http://:8787"), None);
        assert_eq!(normalize_origin("ftp://example.com"), None);
        assert_eq!(normalize_origin("not-a-url"), None);
        assert_eq!(normalize_origin("http://127.0.0.1:99999"), None);
        assert_eq!(normalize_origin("http://127.0.0.1:abc"), None);
    }

    #[test]
    fn t22_sec05_connected_stores_pending_token_only_for_matching_origin() {
        let mut st = AppState {
            server_url: "http://127.0.0.1:4001".into(),
            server_token: "ta".into(),
            pending_connect_token: Some(("http://127.0.0.1:4001".into(), "ta".into())),
            ..Default::default()
        };

        // Matching origin confirms and stores token.
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4001/".into(),
            },
        );
        assert_eq!(
            st.server_tokens.get("http://127.0.0.1:4001").map(String::as_str),
            Some("ta")
        );
        assert_eq!(st.pending_connect_token, None);

        // Pending token for B must not be copied onto C when C connects instead.
        st.pending_connect_token = Some(("http://127.0.0.1:4002".into(), "tb".into()));
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4003".into(),
            },
        );
        assert!(!st.server_tokens.contains_key("http://127.0.0.1:4002"));
        assert!(!st.server_tokens.contains_key("http://127.0.0.1:4003"));
        assert_eq!(st.server_token, "");
        assert_eq!(
            st.server_tokens.get("http://127.0.0.1:4001").map(String::as_str),
            Some("ta"),
            "previous origin's token remains remembered for its own origin"
        );
    }
}

#[cfg(test)]
mod b111c_tests {
    use pp_protocol::types::{ConversationHeader, ServerEvent, WorktreePreview};
    use serde_json::json;

    use super::*;

    #[test]
    fn b111c_worktree_preview_without_session_is_stored_by_folder() {
        let mut st = AppState::default();
        let preview = WorktreePreview {
            ok: true,
            status: "ready".into(),
            path: Some("/a".into()),
            ..Default::default()
        };

        apply_server_event(
            &mut st,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: None,
                preview,
            },
        );

        let stored = st
            .worktree_previews
            .get("/a")
            .expect("preview for /a must be stored even without a session id");
        assert!(stored.ok);
        assert_eq!(stored.status, "ready");
        assert!(st.rooms.is_empty(), "must not fabricate a room when conversation_id is None");
    }

    #[test]
    fn b111c_worktree_preview_supports_extra_cwd_and_new_session_cwd_fallback() {
        let mut st = AppState::default();

        // Preview carrying `cwd` in extra JSON.
        let mut with_extra_cwd = WorktreePreview {
            ok: true,
            status: "ready".into(),
            ..Default::default()
        };
        with_extra_cwd.extra.insert("cwd".into(), json!("/b"));
        apply_server_event(
            &mut st,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: None,
                preview: with_extra_cwd,
            },
        );
        assert!(st.worktree_previews.get("/b").is_some_and(|p| p.ok));

        // Real server response omits top-level `cwd`/`path`; falls back to `new_session_cwd`.
        st.new_session_cwd = "/c".into();
        let server_shape = WorktreePreview {
            ok: false,
            status: "blocked".into(),
            reason: Some("Not a git repository.".into()),
            ..Default::default()
        };
        apply_server_event(
            &mut st,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: None,
                preview: server_shape,
            },
        );
        let stored_c = st
            .worktree_previews
            .get("/c")
            .expect("preview must fall back to new_session_cwd when server omits cwd/path");
        assert!(!stored_c.ok);
        assert_eq!(stored_c.reason.as_deref(), Some("Not a git repository."));
    }

    #[test]
    fn b111c_worktree_preview_with_session_keeps_room_field_and_indexes_by_folder() {
        let mut st = AppState::default();
        st.rooms.insert(
            7,
            RoomState {
                header: ConversationHeader {
                    id: 7,
                    cwd: "/proj/alpha".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );

        apply_server_event(
            &mut st,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: Some(7),
                cwd: None,
                preview: WorktreePreview {
                    ok: true,
                    status: "ready".into(),
                    ..Default::default()
                },
            },
        );

        assert!(
            st.rooms[&7]
                .worktree_preview
                .as_ref()
                .is_some_and(|p| p.ok && p.status == "ready"),
            "room worktree_preview must remain populated for the session case"
        );
        assert!(
            st.worktree_previews
                .get("/proj/alpha")
                .is_some_and(|p| p.ok && p.status == "ready"),
            "session preview must also be stored under the room's folder"
        );
    }

    #[test]
    fn t59_x138_worktree_preview_loaded_uses_event_cwd_over_new_session_cwd() {
        // User already switched folders to `/proj/second` while the reply for `/proj/first`
        // was still in flight, and the server payload omits `cwd` and `path`.
        let mut st = AppState {
            new_session_cwd: "/proj/second".into(),
            ..Default::default()
        };
        let late_reply = WorktreePreview {
            ok: true,
            status: "ready".into(),
            ..Default::default()
        };

        apply_server_event(
            &mut st,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: Some("/proj/first".into()),
                preview: late_reply,
            },
        );

        assert!(
            st.worktree_previews
                .get("/proj/first")
                .is_some_and(|p| p.ok && p.status == "ready"),
            "late reply must be stored under its requested cwd `/proj/first`"
        );
        assert!(
            !st.worktree_previews.contains_key("/proj/second"),
            "late reply must not overwrite or populate the newly selected folder `/proj/second`"
        );
    }

    #[test]
    fn t77_st23_missing_keeps_active_room_and_ignores_other() {
        let mut st = AppState {
            active_session: Some(7),
            ..Default::default()
        };
        let mut r7 = RoomState {
            header: ConversationHeader {
                id: 7,
                title: "Active".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        r7.order.push(1);
        st.rooms.insert(7, r7);
        st.rooms.insert(
            9,
            RoomState {
                header: ConversationHeader {
                    id: 9,
                    title: "Other".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );

        // Missing for another session drops its cached room silently.
        apply_server_event(
            &mut st,
            ServerEvent::Missing(pp_protocol::types::MissingEvent {
                conversation_id: 9,
                message: "This session is no longer shared with you.".into(),
            }),
        );
        assert_eq!(st.active_session, Some(7));
        assert!(!st.rooms.contains_key(&9));
        assert!(st.notices.is_empty());

        // Missing for the active session keeps active_session, clears old content, sets room.missing, no toast.
        apply_server_event(
            &mut st,
            ServerEvent::Missing(pp_protocol::types::MissingEvent {
                conversation_id: 7,
                message: "This session was removed.".into(),
            }),
        );
        assert_eq!(st.active_session, Some(7));
        assert!(st.notices.is_empty());
        let room = st.rooms.get(&7).expect("missing room kept for active route");
        assert_eq!(room.header.id, 7);
        assert!(room.order.is_empty());
        assert!(room.entries.is_empty());
        assert_eq!(room.missing.as_deref(), Some("This session was removed."));

        // Empty message falls back to "This session is gone".
        apply_server_event(
            &mut st,
            ServerEvent::Missing(pp_protocol::types::MissingEvent {
                conversation_id: 7,
                message: "  ".into(),
            }),
        );
        assert_eq!(
            st.rooms[&7].missing.as_deref(),
            Some("This session is gone")
        );
        assert!(st.notices.is_empty());

        // A later View for the session clears `missing`.
        apply_server_event(
            &mut st,
            ServerEvent::View(Box::new(pp_protocol::types::ViewPayload {
                conversation: ConversationHeader {
                    id: 7,
                    title: "Restored".into(),
                    ..Default::default()
                },
                full: true,
                ..Default::default()
            })),
        );
        assert_eq!(st.rooms[&7].missing, None);
    }
}

#[cfg(test)]
mod t10_tests {
    use std::collections::HashMap;

    use pp_protocol::types::{NotesEvent, ServerEvent};

    use super::*;

    #[test]
    fn t10_st21_seen_event_never_lowers_local_mark() {
        let mut st = AppState::default();
        st.seen_at.insert(7, 100);
        let rev_before = st.sessions_rev;

        // An older server seen mark must not lower the local mark or bump sessions_rev.
        apply_server_event(
            &mut st,
            ServerEvent::Seen(HashMap::from([("7".to_string(), 50_u64)])),
        );
        assert_eq!(st.seen_at.get(&7), Some(&100));
        assert_eq!(st.sessions_rev, rev_before);

        // An equal mark changes nothing.
        apply_server_event(
            &mut st,
            ServerEvent::Seen(HashMap::from([("7".to_string(), 100_u64)])),
        );
        assert_eq!(st.seen_at.get(&7), Some(&100));
        assert_eq!(st.sessions_rev, rev_before);

        // A newer mark (and a brand-new session mark) applies and bumps sessions_rev (T-57).
        apply_server_event(
            &mut st,
            ServerEvent::Seen(HashMap::from([
                ("7".to_string(), 150_u64),
                ("8".to_string(), 40_u64),
            ])),
        );
        assert_eq!(st.seen_at.get(&7), Some(&150));
        assert_eq!(st.seen_at.get(&8), Some(&40));
        assert_eq!(st.sessions_rev, rev_before.wrapping_add(1));

        // Mixed batch: older entry stays at max, newer entry advances and bumps sessions_rev.
        let rev_mid = st.sessions_rev;
        apply_server_event(
            &mut st,
            ServerEvent::Seen(HashMap::from([
                ("7".to_string(), 120_u64),
                ("8".to_string(), 90_u64),
            ])),
        );
        assert_eq!(st.seen_at.get(&7), Some(&150));
        assert_eq!(st.seen_at.get(&8), Some(&90));
        assert_eq!(st.sessions_rev, rev_mid.wrapping_add(1));
    }

    #[test]
    fn t10_tr15_older_notes_rev_is_ignored() {
        let mut st = AppState::default();

        // Initial notes at rev 0 apply when the room has no notes yet.
        apply_server_event(
            &mut st,
            ServerEvent::Notes(NotesEvent {
                conversation_id: 7,
                text: String::new(),
                rev: 0,
                by: None,
                at: None,
            }),
        );
        let initial = st.rooms[&7].notes.as_ref().expect("initial notes stored");
        assert_eq!(initial.rev, 0);
        assert_eq!(initial.text, "");

        // Newer rev applies.
        apply_server_event(
            &mut st,
            ServerEvent::Notes(NotesEvent {
                conversation_id: 7,
                text: "newer".into(),
                rev: 6,
                by: Some("bob".into()),
                at: Some(600),
            }),
        );
        let kept = st.rooms[&7].notes.as_ref().expect("rev 6 stored");
        assert_eq!(kept.rev, 6);
        assert_eq!(kept.text, "newer");

        // Older rev (for example a late REST SaveNotes answer) must be ignored.
        apply_server_event(
            &mut st,
            ServerEvent::Notes(NotesEvent {
                conversation_id: 7,
                text: "older".into(),
                rev: 5,
                by: Some("alice".into()),
                at: Some(500),
            }),
        );
        let after_older = st.rooms[&7].notes.as_ref().expect("rev 6 kept");
        assert_eq!(after_older.rev, 6);
        assert_eq!(after_older.text, "newer");
        assert_eq!(after_older.by.as_deref(), Some("bob"));

        // Equal rev is not newer and must also be ignored.
        apply_server_event(
            &mut st,
            ServerEvent::Notes(NotesEvent {
                conversation_id: 7,
                text: "same rev".into(),
                rev: 6,
                by: Some("alice".into()),
                at: Some(550),
            }),
        );
        let after_same = st.rooms[&7].notes.as_ref().expect("rev 6 still kept");
        assert_eq!(after_same.rev, 6);
        assert_eq!(after_same.text, "newer");
        assert_eq!(after_same.by.as_deref(), Some("bob"));

        // Strictly newer rev replaces the kept notes.
        apply_server_event(
            &mut st,
            ServerEvent::Notes(NotesEvent {
                conversation_id: 7,
                text: "newest".into(),
                rev: 7,
                by: Some("alice".into()),
                at: Some(700),
            }),
        );
        let after_newer = st.rooms[&7].notes.as_ref().expect("rev 7 stored");
        assert_eq!(after_newer.rev, 7);
        assert_eq!(after_newer.text, "newest");
        assert_eq!(after_newer.by.as_deref(), Some("alice"));
    }
}
