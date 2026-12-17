use std::collections::{HashMap, HashSet};

use pp_protocol::types::{
    ClientBlock, ClientEntry, ClientToolSlot, ConversationId, ExtensionSettingsSchema,
    LiveBlockItem, LiveMessagePayload, ServerEvent, SessionListItem, UpdatesStatus, UsageSnapshot,
    ViewPayload,
};
use serde_json::Value;

use crate::state::{AppState, ConnectionStatus, RoomState, SidebarTab};

/// Converts a UTF-16 code unit offset (as emitted by JS/Node servers) into a valid
/// UTF-8 byte boundary inside `s`, clamping cleanly to `s.len()`.
fn utf16_offset_to_byte_index(s: &str, utf16_offset: usize) -> usize {
    if s.is_ascii() {
        return utf16_offset.min(s.len());
    }
    let mut utf16_seen = 0usize;
    for (byte_idx, ch) in s.char_indices() {
        if utf16_seen >= utf16_offset {
            return byte_idx;
        }
        utf16_seen += ch.len_utf16();
    }
    s.len()
}

/// Replaces the tail of `existing` starting at offset `from` with `delta`.
fn splice_text(existing: &mut String, from: usize, delta: &str) {
    let byte_idx = utf16_offset_to_byte_index(existing, from);
    existing.truncate(byte_idx);
    existing.push_str(delta);
}

fn live_item_to_client_block(item: &LiveBlockItem) -> ClientBlock {
    match item {
        LiveBlockItem::Text { text, .. } => ClientBlock::Text { text: text.clone() },
        LiveBlockItem::Thinking {
            text,
            redacted,
            partial,
            ..
        } => ClientBlock::Thinking {
            text: text.clone(),
            redacted: *redacted,
            partial: *partial,
        },
        LiveBlockItem::ToolCall {
            id,
            name,
            args,
            clipped,
            partial,
        } => ClientBlock::ToolCall {
            id: id.clone(),
            name: name.clone(),
            args: args.clone(),
            clipped: clipped.clone(),
            partial: *partial,
        },
        LiveBlockItem::Unknown => ClientBlock::Unknown,
    }
}

/// Applies either a full block replacement (`keep: None`) or an incremental delta
/// (`keep: Some(k)`, splicing `from`-offset `Text` / `Thinking` updates) to `blocks`.
pub fn apply_live_message_delta(blocks: &mut Vec<ClientBlock>, payload: &LiveMessagePayload) {
    let Some(keep) = payload.keep else {
        blocks.clear();
        blocks.reserve(payload.blocks.len());
        for item in &payload.blocks {
            blocks.push(live_item_to_client_block(item));
        }
        return;
    };

    let base = keep.min(blocks.len());
    for (offset, item) in payload.blocks.iter().enumerate() {
        let idx = base + offset;
        match item {
            LiveBlockItem::Text {
                from: Some(from),
                text,
            } => {
                if let Some(ClientBlock::Text { text: existing }) = blocks.get_mut(idx) {
                    splice_text(existing, *from, text);
                } else {
                    let block = ClientBlock::Text { text: text.clone() };
                    if idx < blocks.len() {
                        blocks[idx] = block;
                    } else {
                        blocks.push(block);
                    }
                }
            }
            LiveBlockItem::Thinking {
                from: Some(from),
                text,
                redacted,
                partial,
            } => {
                if let Some(ClientBlock::Thinking {
                    text: existing,
                    redacted: existing_redacted,
                    partial: existing_partial,
                }) = blocks.get_mut(idx)
                {
                    splice_text(existing, *from, text);
                    *existing_redacted = *redacted;
                    *existing_partial = *partial;
                } else {
                    let block = ClientBlock::Thinking {
                        text: text.clone(),
                        redacted: *redacted,
                        partial: *partial,
                    };
                    if idx < blocks.len() {
                        blocks[idx] = block;
                    } else {
                        blocks.push(block);
                    }
                }
            }
            other => {
                let block = live_item_to_client_block(other);
                if idx < blocks.len() {
                    blocks[idx] = block;
                } else {
                    blocks.push(block);
                }
            }
        }
    }

    let final_len = base + payload.blocks.len();
    if blocks.len() > final_len {
        blocks.truncate(final_len);
    }
}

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

fn apply_view_payload(room: &mut RoomState, view: ViewPayload) {
    room.header = view.conversation;

    if view.full {
        room.entries.clear();
        room.entry_revs.clear();
        room.order.clear();
        room.live_blocks.clear();
        room.entries_rev = room.entries_rev.wrapping_add(1);

        room.inbox = view.inbox.unwrap_or_default();
        room.held = view.held.unwrap_or_default();
        room.subagents = view.subagents.unwrap_or_default();
        room.subagents_held = view.subagents_held.unwrap_or(false);
        room.linked_reports_held = view.linked_reports_held.unwrap_or(false);
        room.artifacts = view.artifacts.unwrap_or_default();
        room.trust = view.trust;
        room.authors = view.authors.unwrap_or_default();
        room.reactions = view.reactions.unwrap_or_default();
        room.pins = view.pins.unwrap_or_default();
        room.turns = view.turns.unwrap_or_default();
        room.plan = view.plan;
        room.branch = view.branch.flatten();
        room.workspace_unavailable = view.workspace_unavailable.flatten();
        room.goal = view.goal.flatten();
        room.watch = view.watch.flatten();
        room.schedules = view.schedules.unwrap_or_default();
        room.surfaces = view.surfaces.unwrap_or_default();
        if let Some(gone) = view.surfaces_gone {
            for sid in gone {
                room.surfaces.remove(&sid);
            }
        }
    } else {
        // Incremental frame: retain slow-changing optional fields when omitted (None).
        if let Some(v) = view.inbox {
            room.inbox = v;
        }
        if let Some(v) = view.held {
            room.held = v;
        }
        if let Some(v) = view.subagents {
            room.subagents = v;
        }
        if let Some(v) = view.subagents_held {
            room.subagents_held = v;
        }
        if let Some(v) = view.linked_reports_held {
            room.linked_reports_held = v;
        }
        if let Some(v) = view.artifacts {
            room.artifacts = v;
        }
        if let Some(v) = view.trust {
            room.trust = Some(v);
        }
        if let Some(v) = view.authors {
            room.authors = v;
        }
        if let Some(v) = view.reactions {
            room.reactions = v;
        }
        if let Some(v) = view.pins {
            room.pins = v;
        }
        if let Some(v) = view.turns {
            room.turns = v;
        }
        if let Some(v) = view.plan {
            room.plan = Some(v);
        }
        if let Some(v) = view.branch {
            room.branch = v;
        }
        if let Some(v) = view.workspace_unavailable {
            room.workspace_unavailable = v;
        }
        if let Some(v) = view.goal {
            room.goal = v;
        }
        if let Some(v) = view.watch {
            room.watch = v;
        }
        if let Some(v) = view.schedules {
            room.schedules = v;
        }
        if let Some(v) = view.surfaces {
            room.surfaces.extend(v);
        }
        if let Some(gone) = view.surfaces_gone {
            for sid in gone {
                room.surfaces.remove(&sid);
            }
        }
    }

    if !view.entries.is_empty() {
        room.entries_rev = room.entries_rev.wrapping_add(1);
        for entry in view.entries {
            let eid = entry.id();
            let rev = room.entry_revs.entry(eid).or_insert(0);
            *rev = rev.wrapping_add(1);
            room.entries.insert(eid, entry);
        }
    }

    if let Some(order_slice) = view.order {
        if let Some(from) = view.order_from {
            let start = from.min(room.order.len());
            room.order.truncate(start);
            room.order.extend(order_slice);
        } else {
            room.order = order_slice;
        }
    } else if view.full && room.order.is_empty() && !room.entries.is_empty() {
        let mut ids: Vec<u64> = room.entries.keys().copied().collect();
        ids.sort_unstable();
        room.order = ids;
    }

    if let Some(generation) = &view.live.generation {
        if let Some(msg) = &generation.message {
            apply_live_message_delta(&mut room.live_blocks, msg);
        }
    } else {
        room.live_blocks.clear();
    }

    room.live = view.live;
    room.agent = view.agent;
    room.stats = view.stats;
    room.clients = view.clients;
    room.viewers = view.viewers;
    room.approvals = view.approvals;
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
                "status" if ext.module == "updates" => {
                    if let Ok(status) = serde_json::from_value::<UpdatesStatus>(ext.data.clone()) {
                        state.updates_status = Some(status);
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
            let room = state.rooms.entry(conversation_id).or_default();
            room.agy_runs = runs;
            room.agy_eligible = Some(true);
            room.agy_error = None;
        }
        ServerEvent::AskSomeoneLoaded {
            conversation_id,
            questions,
        } => {
            let room = state.rooms.entry(conversation_id).or_default();
            room.ask_someone_questions = questions;
            room.ask_someone_error = None;
        }
        ServerEvent::ActionError(err) => {
            state.push_notice("error", err);
        }
    }
}

/// Priority-grouped session buckets for the Priority sidebar tab & Home view.
#[derive(Debug, Default)]
pub struct PriorityBuckets<'a> {
    pub needs_you: Vec<&'a SessionListItem>,
    pub ready_to_read: Vec<&'a SessionListItem>,
    pub working: Vec<&'a SessionListItem>,
    pub quiet: Vec<&'a SessionListItem>,
}

fn session_matches_query(session: &SessionListItem, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if session
        .display_title()
        .to_ascii_lowercase()
        .contains(query_lower)
    {
        return true;
    }
    if session.cwd.to_ascii_lowercase().contains(query_lower) {
        return true;
    }
    if session
        .model
        .as_deref()
        .is_some_and(|m| m.to_ascii_lowercase().contains(query_lower))
    {
        return true;
    }
    if session
        .worktree
        .as_ref()
        .is_some_and(|w| w.branch.to_ascii_lowercase().contains(query_lower))
    {
        return true;
    }
    if session
        .step
        .as_ref()
        .is_some_and(|st| st.text.to_ascii_lowercase().contains(query_lower))
    {
        return true;
    }
    if format!("#{}", session.id).contains(query_lower) {
        return true;
    }
    false
}

/// Filters sessions according to the active `sidebar_tab` (archived vs non-archived)
/// and `sidebar_search`, sorted by most recent activity first.
pub fn filter_sessions(state: &AppState) -> Vec<&SessionListItem> {
    let want_archived = state.sidebar_tab == SidebarTab::Archived;
    let query_lower = state.sidebar_search.trim().to_ascii_lowercase();

    let mut list: Vec<&SessionListItem> = state
        .sessions
        .iter()
        .filter(|s| s.is_archived() == want_archived && session_matches_query(s, &query_lower))
        .collect();

    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    list
}

/// Groups non-archived sessions (respecting `sidebar_search`) into the four Pi Pocket
/// priority buckets: `needs_you`, `ready_to_read`, `working`, and `quiet`.
pub fn group_sessions_priority(state: &AppState) -> PriorityBuckets<'_> {
    let query_lower = state.sidebar_search.trim().to_ascii_lowercase();
    let mut buckets = PriorityBuckets::default();

    for session in &state.sessions {
        if session.is_archived() || !session_matches_query(session, &query_lower) {
            continue;
        }

        let needs_attention = session.approval.is_some()
            || session.is_failed()
            || session.has_failed_agents()
            || session.limited.is_some();

        if needs_attention {
            buckets.needs_you.push(session);
            continue;
        }

        let is_working =
            session.busy || session.waiting || session.background.unwrap_or(0) > 0;
        if is_working {
            buckets.working.push(session);
            continue;
        }

        let seen = state.seen_at.get(&session.id).copied().unwrap_or(0);
        let has_unread_finish = session
            .ended_at
            .is_some_and(|ended| ended.max(session.updated_at) > seen);
        let has_unread_chat = session.chat_at.is_some_and(|chat_ts| chat_ts > seen);

        if has_unread_finish || has_unread_chat {
            buckets.ready_to_read.push(session);
        } else {
            buckets.quiet.push(session);
        }
    }

    let sort_desc = |v: &mut Vec<&SessionListItem>| {
        v.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.cmp(&a.id))
        });
    };

    sort_desc(&mut buckets.needs_you);
    sort_desc(&mut buckets.ready_to_read);
    sort_desc(&mut buckets.working);
    sort_desc(&mut buckets.quiet);

    buckets
}

/// A single thinking block or tool execution inside a collapsible `ActivityGroup`.
#[derive(Debug, Clone)]
pub enum ActivityItem<'a> {
    Thinking {
        entry_id: u64,
        block_index: usize,
        text: &'a str,
        redacted: bool,
        partial: bool,
    },
    Tool {
        entry_id: u64,
        call_id: &'a str,
        name: &'a str,
        args: &'a Value,
        result: Option<&'a ClientEntry>,
        live_slot: Option<&'a ClientToolSlot>,
        is_error: bool,
        is_running: bool,
    },
    OrphanToolResult {
        entry: &'a ClientEntry,
    },
}

/// High-level segmented transcript items for clean rendering in the conversation pane.
#[derive(Debug, Clone)]
pub enum TranscriptSegment<'a> {
    Entry(&'a ClientEntry),
    ActivityGroup {
        id: String,
        items: Vec<ActivityItem<'a>>,
        total_tools: usize,
        has_error: bool,
        has_running: bool,
    },
}

struct PendingGroup<'a> {
    id: Option<String>,
    items: Vec<ActivityItem<'a>>,
    total_tools: usize,
    has_error: bool,
    has_running: bool,
}

impl<'a> PendingGroup<'a> {
    fn new() -> Self {
        Self {
            id: None,
            items: Vec::new(),
            total_tools: 0,
            has_error: false,
            has_running: false,
        }
    }

    fn ensure_id(&mut self, entry_id: u64) {
        if self.id.is_none() {
            self.id = Some(format!("group-{entry_id}"));
        }
    }

    fn flush(&mut self, out: &mut Vec<TranscriptSegment<'a>>) {
        if self.items.is_empty() {
            return;
        }
        out.push(TranscriptSegment::ActivityGroup {
            id: self.id.take().unwrap_or_else(|| "group-0".to_string()),
            items: std::mem::take(&mut self.items),
            total_tools: self.total_tools,
            has_error: self.has_error,
            has_running: self.has_running,
        });
        self.total_tools = 0;
        self.has_error = false;
        self.has_running = false;
    }
}

/// Collapses consecutive assistant thinking blocks, tool calls, and their corresponding
/// tool results into structured `TranscriptSegment::ActivityGroup`s while leaving
/// user turns, assistant prose responses, shell commands, and notices intact.
pub fn build_transcript_segments(room: &RoomState) -> Vec<TranscriptSegment<'_>> {
    let mut results_by_call_id: HashMap<&str, &ClientEntry> = HashMap::new();
    for entry in room.entries.values() {
        if let ClientEntry::ToolResult { call_id, .. } = entry
            && !call_id.is_empty()
        {
            results_by_call_id.insert(call_id.as_str(), entry);
        }
    }

    let mut live_tools_by_call_id: HashMap<&str, &ClientToolSlot> = HashMap::new();
    for slot in &room.live.tools {
        if !slot.call_id.is_empty() {
            live_tools_by_call_id.insert(slot.call_id.as_str(), slot);
        }
    }

    let mut consumed_results: HashSet<&str> = HashSet::new();
    let mut segments: Vec<TranscriptSegment<'_>> = Vec::new();
    let mut pending = PendingGroup::new();

    for entry_id in &room.order {
        let Some(entry) = room.entries.get(entry_id) else {
            continue;
        };

        match entry {
            ClientEntry::Assistant {
                id, blocks, error, ..
            } => {
                let has_text = blocks
                    .iter()
                    .any(|b| matches!(b, ClientBlock::Text { text } if !text.trim().is_empty()));
                let has_tools = blocks
                    .iter()
                    .any(|b| matches!(b, ClientBlock::ToolCall { .. }));
                let has_activity = blocks
                    .iter()
                    .any(|b| matches!(b, ClientBlock::Thinking { .. } | ClientBlock::ToolCall { .. }));

                if !has_text && error.is_none() && has_activity {
                    // Pure thinking/tool-calling turn: absorb entirely into the current ActivityGroup.
                    pending.ensure_id(*id);
                    for (block_idx, block) in blocks.iter().enumerate() {
                        match block {
                            ClientBlock::Thinking {
                                text,
                                redacted,
                                partial,
                            } => {
                                pending.items.push(ActivityItem::Thinking {
                                    entry_id: *id,
                                    block_index: block_idx,
                                    text: text.as_str(),
                                    redacted: redacted.unwrap_or(false),
                                    partial: partial.unwrap_or(false),
                                });
                            }
                            ClientBlock::ToolCall {
                                id: call_id,
                                name,
                                args,
                                partial,
                                ..
                            } => {
                                let result = results_by_call_id.get(call_id.as_str()).copied();
                                if result.is_some() {
                                    consumed_results.insert(call_id.as_str());
                                }
                                let live_slot =
                                    live_tools_by_call_id.get(call_id.as_str()).copied();
                                let is_error = matches!(
                                    result,
                                    Some(ClientEntry::ToolResult { is_error: true, .. })
                                );
                                let is_running = result.is_none()
                                    && (partial.unwrap_or(false)
                                        || live_slot.is_some_and(|s| {
                                            s.status.is_empty()
                                                || s.status.eq_ignore_ascii_case("running")
                                        }));

                                pending.total_tools += 1;
                                pending.has_error |= is_error;
                                pending.has_running |= is_running;
                                pending.items.push(ActivityItem::Tool {
                                    entry_id: *id,
                                    call_id: call_id.as_str(),
                                    name: name.as_str(),
                                    args,
                                    result,
                                    live_slot,
                                    is_error,
                                    is_running,
                                });
                            }
                            ClientBlock::Text { .. } | ClientBlock::Unknown => {}
                        }
                    }
                } else if has_tools && (has_text || error.is_some()) {
                    // Mixed turn containing both tools and prose: group the tools first, then emit the entry.
                    pending.ensure_id(*id);
                    for (block_idx, block) in blocks.iter().enumerate() {
                        match block {
                            ClientBlock::Thinking {
                                text,
                                redacted,
                                partial,
                            } => {
                                pending.items.push(ActivityItem::Thinking {
                                    entry_id: *id,
                                    block_index: block_idx,
                                    text: text.as_str(),
                                    redacted: redacted.unwrap_or(false),
                                    partial: partial.unwrap_or(false),
                                });
                            }
                            ClientBlock::ToolCall {
                                id: call_id,
                                name,
                                args,
                                partial,
                                ..
                            } => {
                                let result = results_by_call_id.get(call_id.as_str()).copied();
                                if result.is_some() {
                                    consumed_results.insert(call_id.as_str());
                                }
                                let live_slot =
                                    live_tools_by_call_id.get(call_id.as_str()).copied();
                                let is_error = matches!(
                                    result,
                                    Some(ClientEntry::ToolResult { is_error: true, .. })
                                );
                                let is_running = result.is_none()
                                    && (partial.unwrap_or(false)
                                        || live_slot.is_some_and(|s| {
                                            s.status.is_empty()
                                                || s.status.eq_ignore_ascii_case("running")
                                        }));

                                pending.total_tools += 1;
                                pending.has_error |= is_error;
                                pending.has_running |= is_running;
                                pending.items.push(ActivityItem::Tool {
                                    entry_id: *id,
                                    call_id: call_id.as_str(),
                                    name: name.as_str(),
                                    args,
                                    result,
                                    live_slot,
                                    is_error,
                                    is_running,
                                });
                            }
                            ClientBlock::Text { .. } | ClientBlock::Unknown => {}
                        }
                    }
                    pending.flush(&mut segments);
                    segments.push(TranscriptSegment::Entry(entry));
                } else {
                    pending.flush(&mut segments);
                    segments.push(TranscriptSegment::Entry(entry));
                }
            }
            ClientEntry::ToolResult {
                id,
                call_id,
                is_error,
                ..
            } => {
                if !call_id.is_empty() && consumed_results.contains(call_id.as_str()) {
                    // Already paired with its ToolCall inside the ActivityGroup.
                    continue;
                }
                pending.ensure_id(*id);
                pending.total_tools += 1;
                pending.has_error |= *is_error;
                pending
                    .items
                    .push(ActivityItem::OrphanToolResult { entry });
            }
            _ => {
                pending.flush(&mut segments);
                segments.push(TranscriptSegment::Entry(entry));
            }
        }
    }

    pending.flush(&mut segments);
    segments
}
