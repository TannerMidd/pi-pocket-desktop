use std::collections::HashMap;
use std::ops::Range;

use pp_protocol::types::{ChangesResponse, ClientEntry, ConversationId, ServerEvent};
use pp_state::{
    AppAction, AppState, RoomState, SendMode, WidgetShortcut, filter_slash_commands,
};
use rune::{
    Align, Color, Cursor, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, row, text,
};
use rune_kit::{
    Badge, BadgeVariant, Kit,
};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::worker::BackendCommand;

use super::has_blocking_attachments;

/// Minimum interval (logical `now_secs`) before a new `@` mention re-checks the folder file list
/// (`RECHECK_MS = 5_000` in `pi-pocket/web/files.js`).
const FILES_RECHECK_SECS: f64 = 5.0;

#[derive(Debug, Default)]
struct RoomFilesRefresh {
    files_known: bool,
    last_cwd: String,
    last_branch: Option<String>,
    last_changes_sig: Option<u64>,
    last_mutating_entry_id: u64,
    last_requested_at: Option<f64>,
}

/// Tracks per-room file-list staleness and mention-triggered background refreshes (P-137).
#[derive(Debug, Default)]
pub(crate) struct AutocompleteFilesState {
    rooms: HashMap<ConversationId, RoomFilesRefresh>,
    last_mention_key: Option<(ConversationId, usize)>,
}

impl AutocompleteFilesState {
    pub(super) fn clear_mention_key(&mut self) {
        self.last_mention_key = None;
    }
}

pub(crate) enum FilesEventSnapshot {
    None,
    Hello,
    FilesLoaded(ConversationId),
    ChangesLoaded(ConversationId),
    View {
        conv_id: ConversationId,
        full: bool,
        before_order_empty: bool,
        before_cwd: String,
        before_branch: Option<String>,
        before_mutating_id: u64,
    },
}

fn is_readonly_tool_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "read" | "read_file" | "view" | "grep" | "find" | "ls" | "glob" | "search" | "list_files"
    )
}

fn max_mutating_entry_id(room: &RoomState) -> u64 {
    room.entries
        .values()
        .filter_map(|entry| match entry {
            ClientEntry::ToolResult { id, name, .. } if !is_readonly_tool_name(name) => Some(*id),
            ClientEntry::Shell { id, .. } => Some(*id),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

fn changes_signature(changes: &ChangesResponse) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut h = DefaultHasher::new();
    if let Some(repo) = &changes.repo {
        repo.root.hash(&mut h);
        repo.branch.hash(&mut h);
        repo.head.hash(&mut h);
    }
    changes.files.len().hash(&mut h);
    for f in &changes.files {
        f.path.hash(&mut h);
        f.kind.hash(&mut h);
        f.version.hash(&mut h);
    }
    changes.pi_only.len().hash(&mut h);
    for p in &changes.pi_only {
        p.path.hash(&mut h);
        p.entry_id.hash(&mut h);
    }
    h.finish()
}

fn is_deleted_change_kind(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "d" | "deleted" | "delete" | "removed"
    )
}

fn changes_disagrees_with_room_files(room: &RoomState, changes: &ChangesResponse) -> bool {
    for f in &changes.files {
        let present = room.files.iter().any(|p| p == &f.path);
        if is_deleted_change_kind(&f.kind) {
            if present {
                return true;
            }
        } else if !present {
            return true;
        }
    }
    for p in &changes.pi_only {
        if !room.files.iter().any(|path| path == &p.path) {
            return true;
        }
    }
    false
}

/// Captures pre-event room file metadata before `apply_server_event` runs (P-137).
pub(crate) fn capture_files_event(app: &AppState, ev: &ServerEvent) -> FilesEventSnapshot {
    match ev {
        ServerEvent::Hello(_) => FilesEventSnapshot::Hello,
        ServerEvent::FilesLoaded {
            conversation_id, ..
        } => FilesEventSnapshot::FilesLoaded(*conversation_id),
        ServerEvent::ChangesLoaded {
            conversation_id, ..
        } => FilesEventSnapshot::ChangesLoaded(*conversation_id),
        ServerEvent::View(v) => {
            let conv_id = v.conversation.id;
            let room = app.rooms.get(&conv_id);
            FilesEventSnapshot::View {
                conv_id,
                full: v.full,
                before_order_empty: room.is_none_or(|r| r.order.is_empty()),
                before_cwd: room
                    .map(|r| crate::app_state::effective_room_cwd(r).to_string())
                    .unwrap_or_default(),
                before_branch: room
                    .and_then(|r| r.branch.as_ref())
                    .map(|b| b.label().to_string()),
                before_mutating_id: room.map_or(0, max_mutating_entry_id),
            }
        }
        _ => FilesEventSnapshot::None,
    }
}

/// Refreshes a session's file list at most once per observed file change (P-137).
pub(crate) fn handle_files_event(s: &mut DesktopState, snapshot: FilesEventSnapshot) {
    match snapshot {
        FilesEventSnapshot::None => {}
        FilesEventSnapshot::Hello => {
            s.autocomplete_files.clear_mention_key();
        }
        FilesEventSnapshot::FilesLoaded(conv_id) => {
            let cwd = s
                .app
                .rooms
                .get(&conv_id)
                .map(|r| crate::app_state::effective_room_cwd(r).to_string())
                .unwrap_or_default();
            let entry = s.autocomplete_files.rooms.entry(conv_id).or_default();
            entry.files_known = true;
            entry.last_requested_at = Some(s.now_secs);
            if !cwd.is_empty() {
                entry.last_cwd = cwd;
            }
        }
        FilesEventSnapshot::ChangesLoaded(conv_id) => {
            if s.cmd_tx.is_none() || s.app.demo_mode {
                return;
            }
            let Some(room) = s.app.rooms.get(&conv_id) else {
                return;
            };
            let Some(changes) = room.changes.as_ref() else {
                return;
            };
            let sig = changes_signature(changes);
            let files_known = !room.files.is_empty()
                || s.autocomplete_files
                    .rooms
                    .get(&conv_id)
                    .is_some_and(|e| e.files_known);
            let disagrees = files_known && changes_disagrees_with_room_files(room, changes);
            let cwd = crate::app_state::effective_room_cwd(room).to_string();

            let entry = s.autocomplete_files.rooms.entry(conv_id).or_default();
            if entry.last_changes_sig == Some(sig) {
                return;
            }
            let had_prev = entry.last_changes_sig.is_some();
            entry.last_changes_sig = Some(sig);
            if !cwd.is_empty() {
                entry.last_cwd = cwd;
            }
            if had_prev || disagrees {
                entry.last_requested_at = Some(s.now_secs);
                s.send_command(BackendCommand::App(AppAction::LoadFiles(conv_id)));
            }
        }
        FilesEventSnapshot::View {
            conv_id,
            full,
            before_order_empty,
            before_cwd,
            before_branch,
            before_mutating_id,
        } => {
            if s.app.active_session != Some(conv_id) || s.cmd_tx.is_none() || s.app.demo_mode {
                return;
            }
            let Some(room) = s.app.rooms.get(&conv_id) else {
                return;
            };
            let after_cwd = crate::app_state::effective_room_cwd(room).to_string();
            let after_branch = room.branch.as_ref().map(|b| b.label().to_string());
            let after_mutating_id = max_mutating_entry_id(room);

            let entry = s.autocomplete_files.rooms.entry(conv_id).or_default();
            let cwd_changed = !before_cwd.is_empty()
                && !after_cwd.is_empty()
                && before_cwd != after_cwd
                && entry.last_cwd != after_cwd;
            let branch_changed = before_branch.is_some()
                && after_branch.is_some()
                && before_branch != after_branch
                && entry.last_branch != after_branch;
            let is_initial_full_load = full && before_order_empty;
            let tool_changed = !is_initial_full_load
                && after_mutating_id > before_mutating_id
                && after_mutating_id > entry.last_mutating_entry_id;

            if !after_cwd.is_empty() {
                entry.last_cwd = after_cwd;
            }
            if after_branch.is_some() {
                entry.last_branch = after_branch;
            }
            entry.last_mutating_entry_id = entry.last_mutating_entry_id.max(after_mutating_id);

            if cwd_changed || branch_changed || tool_changed {
                entry.last_requested_at = Some(s.now_secs);
                s.send_command(BackendCommand::App(AppAction::LoadFiles(conv_id)));
            }
        }
    }
}

fn maybe_refresh_files_for_mention(s: &mut DesktopState) {
    if s.cmd_tx.is_none() || s.app.demo_mode || s.composer_edit.text.trim_start().starts_with('!') {
        return;
    }
    let Some(conv_id) = s.app.active_session else {
        s.autocomplete_files.clear_mention_key();
        return;
    };
    let Some((token_range, _)) = find_at_token_at_caret(&s.composer_edit) else {
        s.autocomplete_files.clear_mention_key();
        return;
    };
    if s.autocomplete_hidden_mention == Some(token_range.start) {
        return;
    }
    let mention_key = (conv_id, token_range.start);
    if s.autocomplete_files.last_mention_key == Some(mention_key) {
        return;
    }
    s.autocomplete_files.last_mention_key = Some(mention_key);
    s.load_widget_index(false);

    let Some(room) = s.app.rooms.get(&conv_id) else {
        return;
    };
    let cwd = crate::app_state::effective_room_cwd(room).to_string();
    let files_empty = room.files.is_empty();
    let now = s.now_secs;

    let entry = s.autocomplete_files.rooms.entry(conv_id).or_default();
    let cwd_changed = !cwd.is_empty() && !entry.last_cwd.is_empty() && entry.last_cwd != cwd;
    let stale = entry
        .last_requested_at
        .is_none_or(|at| now - at >= FILES_RECHECK_SECS || now < at);

    if cwd_changed || stale || (files_empty && !entry.files_known) {
        entry.last_requested_at = Some(now);
        if !cwd.is_empty() {
            entry.last_cwd = cwd;
        }
        s.send_command(BackendCommand::App(AppAction::LoadFiles(conv_id)));
    }
}

// ---------------------------------------------------------------------------
// Inline Floating Autocomplete Popup (`/` commands & `@` files)
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(super) enum AutocompleteKind {
    Slash(Vec<SlashCandidate>),
    Mention {
        token_range: Range<usize>,
        items: Vec<Mention>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Mention {
    File(String),
    Widget(WidgetShortcut),
}

#[derive(Clone)]
pub(super) struct SlashCandidate {
    name: String,
    args_hint: String,
    description: String,
    badge: Option<&'static str>,
}

pub(super) fn sync_autocomplete_dismissal(s: &mut DesktopState) {
    let text = s.composer_edit.text.as_str();
    if !text.starts_with('/') || text == "/" {
        s.autocomplete_hide_slash = false;
    }
    let mention_start = find_at_token_at_caret(&s.composer_edit).map(|(r, _)| r.start);
    if s.autocomplete_hidden_mention.is_some()
        && s.autocomplete_hidden_mention != mention_start
    {
        s.autocomplete_hidden_mention = None;
    }
    maybe_refresh_files_for_mention(s);
}

pub(super) fn resolve_autocomplete_for_state(
    s: &DesktopState,
    room: &RoomState,
) -> Option<AutocompleteKind> {
    let mut ac = resolve_autocomplete(s, room)?;
    if let AutocompleteKind::Slash(ref mut items) = ac {
        let owner = crate::ui::overlays::is_owner(s);
        let cleanup_available = owner
            && crate::ui::server_compat::server_feature_available(
                s,
                crate::ui::server_compat::ServerFeature::SessionCleanup,
            );
        items.retain(|item| {
            if item.name.eq_ignore_ascii_case("cleanup") {
                cleanup_available
            } else if item.name.eq_ignore_ascii_case("updates") {
                owner
            } else {
                true
            }
        });
        if items.is_empty() {
            return None;
        }
    }
    match &ac {
        AutocompleteKind::Slash(_) if s.autocomplete_hide_slash => None,
        AutocompleteKind::Mention { token_range, .. }
            if s.autocomplete_hidden_mention == Some(token_range.start) =>
        {
            None
        }
        _ => Some(ac),
    }
}

impl AutocompleteKind {
    fn len(&self) -> usize {
        match self {
            Self::Slash(items) => items.len(),
            Self::Mention { items, .. } => items.len(),
        }
    }

    pub(super) fn dismiss(&self, s: &mut DesktopState) {
        match self {
            Self::Slash(_) => s.autocomplete_hide_slash = true,
            Self::Mention { token_range, .. } => {
                s.autocomplete_hidden_mention = Some(token_range.start);
            }
        }
        s.autocomplete_idx = 0;
    }

    pub(super) fn scroll_key(&self) -> &'static str {
        match self {
            Self::Slash(_) => "ac-slash-scroll",
            Self::Mention { .. } => "ac-file-scroll",
        }
    }

    pub(super) fn option_key(&self, index: usize) -> String {
        let active = index.min(self.len() - 1);
        match self {
            Self::Slash(items) => format!("ac-slash-{}", items[active].name),
            Self::Mention { .. } => format!("ac-file-{active}"),
        }
    }
}

fn resolve_autocomplete(s: &DesktopState, room: &RoomState) -> Option<AutocompleteKind> {
    let app = &s.app;
    let edit = &s.composer_edit;
    let text = edit.text.as_str();
    if text.is_empty() {
        return None;
    }

    // Slash commands: starts with '/' and contains no whitespace yet
    if text.starts_with('/') && !text.contains(char::is_whitespace) {
        let needle = text.strip_prefix('/').unwrap_or("").to_ascii_lowercase();
        let mut items: Vec<SlashCandidate> = Vec::new();
        let mut seen_names: Vec<String> = Vec::new();

        for cmd in filter_slash_commands(text) {
            if app.off_feature(cmd.name).is_some() {
                continue;
            }
            seen_names.push(cmd.name.to_ascii_lowercase());
            items.push(SlashCandidate {
                name: cmd.name.to_string(),
                args_hint: cmd.args_hint.to_string(),
                description: cmd.description.to_string(),
                badge: None,
            });
        }

        // Room custom prompt templates / skills
        let mut prompt_matches: Vec<(i32, SlashCandidate)> = Vec::new();
        for p in &room.prompts {
            let lower_name = p.name.to_ascii_lowercase();
            if seen_names.iter().any(|n| n == &lower_name) {
                continue;
            }
            let score = if needle.is_empty() {
                Some(0)
            } else if lower_name.starts_with(&needle) {
                Some(200)
            } else if lower_name.contains(&needle) {
                Some(100)
            } else if p.description.to_ascii_lowercase().contains(&needle) {
                Some(50)
            } else {
                None
            };
            if let Some(sc) = score {
                let badge = if p.skill == Some(true) {
                    Some("skill")
                } else {
                    Some("prompt")
                };
                prompt_matches.push((
                    sc,
                    SlashCandidate {
                        name: p.name.clone(),
                        args_hint: p.argument_hint.clone().unwrap_or_default(),
                        description: p.description.clone(),
                        badge,
                    },
                ));
            }
        }
        // Server-registered extension slash commands
        for ec in &app.server_meta.extension_commands {
            let lower_name = ec.name.to_ascii_lowercase();
            if seen_names.iter().any(|n| n == &lower_name) {
                continue;
            }
            let score = if needle.is_empty() {
                Some(-1)
            } else if lower_name.starts_with(&needle) {
                Some(180)
            } else if lower_name.contains(&needle) {
                Some(90)
            } else if ec.description.to_ascii_lowercase().contains(&needle) {
                Some(40)
            } else {
                None
            };
            if let Some(sc) = score {
                seen_names.push(lower_name);
                prompt_matches.push((
                    sc,
                    SlashCandidate {
                        name: ec.name.clone(),
                        args_hint: ec.args.clone().unwrap_or_default(),
                        description: ec.description.clone(),
                        badge: Some("ext"),
                    },
                ));
            }
        }
        prompt_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        items.extend(prompt_matches.into_iter().map(|(_, c)| c));
        items.truncate(24);

        if items.is_empty() {
            return None;
        }
        return Some(AutocompleteKind::Slash(items));
    }

    // Shell commands (`!` / `!!`) do not offer `@` file suggestions (matches web `composer.js`).
    if text.trim_start().starts_with('!') {
        return None;
    }

    // Web composer.js: up to 3 word-prefix matches before files. Bare @ stays about files.
    if let Some((token_range, query)) = find_at_token_at_caret(edit) {
        let mut items = Vec::new();
        if !query.is_empty() {
            let needle = format!(" {}", query.to_lowercase());
            items.extend(s.widget_shortcuts()
                .filter(|(it, _)| format!(" {}", it.name.to_lowercase()).contains(&needle))
                .take(3)
                .map(|(it, _)| Mention::Widget(it.clone())));
        }
        items.extend(match_room_files(&room.files, query, 24).into_iter().map(Mention::File));
        if items.is_empty() {
            return None;
        }
        return Some(AutocompleteKind::Mention { token_range, items });
    }

    None
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn is_mention_boundary(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '(' | '[' | '{')
}

fn matching_close_delim(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// Finds the `@path` (or `@"path`) mention under the caret, matching `mentionAt` in
/// `pi-pocket/web/files.js`: `token_range` covers from `@` through the end of the word past the
/// caret, and the returned slice is the query typed before the caret.
fn find_at_token_at_caret(edit: &TextEdit) -> Option<(Range<usize>, &str)> {
    let text = edit.text.as_str();
    let caret = clamp_char_boundary(text, edit.focus);
    if text.is_empty() || caret == 0 {
        return None;
    }
    let before = &text[..caret];
    if crate::app_state::quoted_line(before.rsplit('\n').next().unwrap_or("")) {
        return None;
    }
    let after = &text[caret..];

    // 1. Quoted mention: `(?:^|[\s([{])@"([^"\n]*)$`
    let quoted_hit = before
        .char_indices()
        .rev()
        .find(|&(_, ch)| ch == '"' || ch == '\n')
        .and_then(|(quote_idx, ch)| {
            if ch != '"' || quote_idx == 0 || before.as_bytes()[quote_idx - 1] != b'@' {
                return None;
            }
            let at_idx = quote_idx - 1;
            let boundary_ok = at_idx == 0
                || before[..at_idx]
                    .chars()
                    .next_back()
                    .is_some_and(is_mention_boundary);
            if !boundary_ok {
                return None;
            }
            let query = &before[quote_idx + 1..caret];
            let mut rest_len = after
                .char_indices()
                .find(|&(_, c)| c == '"' || c == '\n')
                .map_or(after.len(), |(i, _)| i);
            if after[rest_len..].starts_with('"') {
                rest_len += 1;
            }
            Some((at_idx..caret + rest_len, query))
        });

    let (token_range, query) = if let Some(hit) = quoted_hit {
        hit
    } else {
        // 2. Unquoted mention: `(?:^|[\s([{])@([^\s"]*)$`
        let seg_start = before
            .char_indices()
            .rev()
            .find(|&(_, ch)| ch.is_whitespace() || ch == '"')
            .map_or(0, |(idx, ch)| idx + ch.len_utf8());
        let segment = &before[seg_start..];
        let at_idx = segment.char_indices().find_map(|(rel, ch)| {
            if ch != '@' {
                return None;
            }
            let abs = seg_start + rel;
            let boundary_ok = abs == 0
                || before[..abs]
                    .chars()
                    .next_back()
                    .is_some_and(is_mention_boundary);
            boundary_ok.then_some(abs)
        })?;
        let query = &before[at_idx + 1..caret];
        let close_delim = (at_idx > 0)
            .then(|| before[..at_idx].chars().next_back())
            .flatten()
            .and_then(matching_close_delim);
        let rest_len = after
            .char_indices()
            .find(|&(_, ch)| ch.is_whitespace() || close_delim == Some(ch))
            .map_or(after.len(), |(i, _)| i);
        (at_idx..caret + rest_len, query)
    };

    // Do not re-trigger autocomplete on a token that is already a native Rune pill
    if edit
        .pills()
        .any(|(r, _)| r.start < token_range.end && r.end > token_range.start)
    {
        return None;
    }

    Some((token_range, query))
}

fn match_room_files(files: &[String], query: &str, limit: usize) -> Vec<String> {
    if files.is_empty() {
        return Vec::new();
    }
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return files.iter().take(limit).cloned().collect();
    }

    let mut scored: Vec<(i32, &str)> = files
        .iter()
        .filter_map(|path| {
            let score = file_match_score(path, &q)?;
            Some((score, path.as_str()))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, p)| p.to_string())
        .collect()
}

fn file_match_score(path: &str, q_lower: &str) -> Option<i32> {
    let lower = path.to_ascii_lowercase();
    let basename = lower.rsplit('/').next().unwrap_or(&lower);

    if basename == q_lower {
        return Some(1000);
    }
    if basename.starts_with(q_lower) {
        return Some(850 - (basename.len() as i32).min(150));
    }
    if lower.starts_with(q_lower) {
        return Some(750 - (lower.len() as i32).min(150));
    }
    if let Some(pos) = basename.find(q_lower) {
        return Some(650 - (pos as i32).min(120));
    }
    if let Some(pos) = lower.find(q_lower) {
        let boundary = pos > 0 && matches!(lower.as_bytes()[pos - 1], b'/' | b'_' | b'-' | b'.');
        return Some(480 + if boundary { 60 } else { 0 } - (pos as i32).min(150));
    }

    // Subsequence fuzzy fallback
    let mut score = 120i32;
    let mut prev: Option<usize> = None;
    let mut iter = lower.char_indices();
    for qc in q_lower.chars() {
        let mut found = None;
        for (idx, hc) in iter.by_ref() {
            if hc == qc {
                found = Some(idx);
                break;
            }
        }
        let idx = found?;
        if let Some(p) = prev {
            if idx == p + 1 {
                score += 20;
            } else {
                score -= ((idx - p) as i32).min(12);
            }
        }
        prev = Some(idx);
    }
    Some(score.max(1))
}

fn apply_slash_candidate(s: &mut DesktopState, cmd: &SlashCandidate) {
    s.autocomplete_hide_slash = false;
    s.autocomplete_hidden_mention = None;
    if cmd.args_hint.trim().is_empty() {
        s.composer_edit.replace_text(format!("/{}", cmd.name));
        s.autocomplete_idx = 0;
        s.submit_composer();
    } else {
        s.composer_edit.replace_text(format!("/{} ", cmd.name));
        s.save_current_draft();
        s.autocomplete_idx = 0;
    }
}

fn format_mention_label(path: &str) -> String {
    if path.chars().any(|c| c.is_whitespace() || c == '"') {
        format!("@\"{path}\"")
    } else {
        format!("@{path}")
    }
}

fn apply_mention(s: &mut DesktopState, token_range: Range<usize>, item: &Mention) {
    let end = clamp_char_boundary(&s.composer_edit.text, token_range.end);
    let start = clamp_char_boundary(&s.composer_edit.text, token_range.start).min(end);
    let next_ch = s.composer_edit.text[end..].chars().next();
    match item {
        Mention::File(path) => {
            let label = format_mention_label(path);
            s.composer_edit.replace_with_pill(start..end, format!("file:{path}"), &label);
        }
        Mention::Widget(widget) => {
            // Insert a plain Markdown link. The name must not break out of its
            // label or trigger Send @files along.
            let name = widget.name.replace(['[', ']', '\\', '\r', '\n'], "").replace('@', "&#64;");
            s.composer_edit.set_selection(start, end);
            s.composer_edit.insert(&format!("[{name}](/?widget={})", widget.id));
        }
    }
    match next_ch {
        Some(' ') => {
            let after_pill = s.composer_edit.focus;
            s.composer_edit.set_caret(after_pill + 1);
        }
        Some(ch) if ch.is_whitespace() || matches!(ch, ')' | ']' | '}') => {}
        _ => {
            s.composer_edit.insert(" ");
        }
    }
    s.save_current_draft();
    s.autocomplete_idx = 0;
    s.autocomplete_hidden_mention = None;
    s.autocomplete_files.clear_mention_key();
}

pub(super) fn handle_composer_key_preview(s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // Mod+Enter submits with alternate delivery mode while busy (Steer <-> FollowUp)
    if matches!(ev.key, Key::Enter) && ev.mods.primary() && !ev.mods.shift {
        if !has_blocking_attachments(s) {
            let alt_mode = match s.app.send_mode {
                SendMode::Steer => SendMode::FollowUp,
                SendMode::FollowUp => SendMode::Steer,
                SendMode::Interrupt => SendMode::Steer,
            };
            s.submit_composer_with_mode(alt_mode);
        }
        return true;
    }

    // Up/Down history recall when composer is empty or already browsing sent history (P-139)
    if s.handle_history_recall_key(ev) {
        return true;
    }

    let Some(room) = s.app.active_room() else {
        return false;
    };
    let Some(ac) = resolve_autocomplete_for_state(s, room) else {
        return false;
    };

    let count = ac.len();
    let current = s.autocomplete_idx.min(count - 1);

    match ev.key {
        Key::Escape if !ev.mods.primary() && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.shift => {
            ac.dismiss(s);
            true
        }
        Key::Down | Key::Up => {
            let step = if ev.key == Key::Down { 1 } else { count - 1 };
            s.autocomplete_idx = (current + step) % count;
            tx.scroll_center_unless_visible_in_instant(
                ac.scroll_key(),
                ac.option_key(s.autocomplete_idx),
            );
            true
        }
        Key::Enter if ev.mods.shift || ev.mods.cmd || ev.mods.ctrl || ev.mods.alt => false,
        Key::Tab | Key::Enter => {
            match ac {
                AutocompleteKind::Slash(items) => apply_slash_candidate(s, &items[current]),
                AutocompleteKind::Mention { token_range, items } => {
                    apply_mention(s, token_range, &items[current]);
                }
            }
            true
        }
        _ => false,
    }
}

pub(super) fn render_autocomplete_popup(
    s: &DesktopState,
    ac: AutocompleteKind,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let scroll_key = ac.scroll_key();

    let (title, list_el) = match ac {
        AutocompleteKind::Slash(items) => {
            let active = s.autocomplete_idx.min(items.len().saturating_sub(1));
            let mut rows = col()
                .key("ac-slash-rows")
                .role("listbox")
                .label("Slash commands")
                .w_full()
                .gap(2.0);
            for (idx, item) in items.into_iter().enumerate() {
                let selected = idx == active;
                let cmd_clone = item.clone();

                let mut row_el = row()
                    .key(format!("ac-slash-{}", item.name))
                    .role("option")
                    .a11y_selected(selected)
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(if selected { t.brand_soft } else { Color::TRANSPARENT })
                    .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .preserve_focus_on_press(true)
                    .on_press(move |s: &mut DesktopState| {
                        apply_slash_candidate(s, &cmd_clone);
                    })
                    .child(
                        text(format!("/{}", item.name))
                            .font(k.ty.ui_medium.mono())
                            .color(if selected { t.brand } else { t.text })
                            .truncate(),
                    );

                if !item.args_hint.is_empty() {
                    row_el = row_el.child(
                        text(item.args_hint)
                            .font(k.ty.small.mono())
                            .color(t.muted)
                            .truncate(),
                    );
                }

                if let Some(badge_label) = item.badge {
                    row_el = row_el.child(
                        Badge::new(badge_label)
                            .variant(BadgeVariant::Accent)
                            .non_live()
                            .build(k),
                    );
                }

                row_el = row_el.child(
                    text(item.description)
                        .font(k.ty.text_xsmall)
                        .color(t.muted)
                        .truncate()
                        .grow(1.0),
                );

                rows = rows.child(row_el);
            }
            ("Slash commands", rows)
        }
        AutocompleteKind::Mention { token_range, items } => {
            let active = s.autocomplete_idx.min(items.len().saturating_sub(1));
            let label = if matches!(items.first(), Some(Mention::Widget(_))) {
                "Mention widget or workspace file"
            } else {
                "Attach workspace file"
            };
            let mut rows = col()
                .key("ac-file-rows")
                .role("listbox")
                .label(label)
                .w_full()
                .gap(2.0);
            for (idx, item) in items.into_iter().enumerate() {
                let selected = idx == active;
                let range_clone = token_range.clone();
                let ink = if selected { t.brand } else { t.link };
                let (dir_part, file_name, icon) = match &item {
                    Mention::File(path) => {
                        let (dir, name) = path.rsplit_once('/').map_or((None, path.as_str()), |(d, f)| (Some(d.to_owned()), f));
                        (dir, name.to_owned(), text("@").font(k.ty.small_medium.mono()).color(ink))
                    }
                    Mention::Widget(widget) => (
                        Some("widget".to_owned()), widget.name.clone(),
                        crate::ui::icons::svg(&crate::ui::icons::WIDGET, 14., ink).a11y_hidden(),
                    ),
                };

                let mut row_el = row()
                    .key(format!("ac-file-{idx}"))
                    .role("option")
                    .a11y_selected(selected)
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(if selected { t.brand_soft } else { Color::TRANSPARENT })
                    .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .preserve_focus_on_press(true)
                    .on_press(move |s: &mut DesktopState| {
                        apply_mention(s, range_clone.clone(), &item);
                    })
                    .child(icon)
                    .child(
                        text(file_name)
                            .font(k.ty.ui_medium.mono())
                            .color(if selected { t.text } else { t.body })
                            .truncate(),
                    );

                if let Some(dir) = dir_part {
                    row_el = row_el.child(
                        text(dir)
                            .font(k.ty.small.mono())
                            .color(t.muted)
                            .truncate_middle()
                            .grow(1.0),
                    );
                }

                rows = rows.child(row_el);
            }
            (label, rows)
        }
    };

    let scrollable_list = col()
        .key(scroll_key)
        .shrink()
        .w_full()
        .min_h(0.0)
        .max_h(260.0)
        .scroll(ScrollSpec::default())
        .child(list_el)
        .pocket_scroll_bar(k);

    crate::ui::motion::menu(
        col()
            .key("composer-autocomplete-popup")
            .anchored_fit("composer-card", Side::Top, Align::Start, 6.0)
            .instant_changes()
            .shrink()
            .w_full()
            .min_h(0.0)
            .padding(6.0)
            .gap(4.0)
            .radius(t.r_card)
            .fill(t.card_raised)
            .border(1.0, t.hair_strong)
            .box_shadow(t.overlay_shadow(-3.0))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .px(8.0)
                    .py(2.0)
                    .gap(8.0)
                    .child(text(title).font(k.ty.small_medium).color(t.muted).truncate())
                    .child(
                        text("↑↓ select · Tab / ↵ insert")
                            .font(k.ty.small)
                            .color(t.muted)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .justify_between(),
            )
            .child(scrollable_list),
        5.0,
    )
}

#[cfg(test)]
mod tests {
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use crate::app_state::DesktopState;
    use crate::worker::LaunchConfig;

    fn chat_runtime() -> Runtime<DesktopState> {
        let cfg = LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        };
        let mut rt = crate::build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        // Ensure active room has files so `@` produces popup rows, and is idle for blur test.
        rt.update(|s, _| {
            if let Some(room) = s.app.active_room_mut() {
                room.live.busy = false;
                if room.files.is_empty() {
                    room.files = vec![
                        "README.md".into(),
                        "Cargo.toml".into(),
                        "src/main.rs".into(),
                        "src/lib.rs".into(),
                        "docs/guide.md".into(),
                        "package.json".into(),
                    ];
                }
            }
        });
        rt.frame(0.016);
        rt
    }

    fn focus_composer(rt: &mut Runtime<DesktopState>) {
        let placeholder = if rt.state.app.active_room().is_some_and(|r| r.is_busy()) {
            "Steer or queue a follow-up…"
        } else {
            "Ask Pi anything…"
        };
        rt.click_by_role_in("composer-card", "textbox", placeholder);
        rt.frame(0.032);
        assert!(
            rt.state.composer_edit.focused,
            "composer textarea must be focused"
        );
    }

    fn popup_open(rt: &Runtime<DesktopState>) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("composer-autocomplete-popup"))
    }

    fn popup_a11y_issues(rt: &Runtime<DesktopState>, prefix: &str) -> Vec<String> {
        rt.a11y_audit()
            .into_iter()
            .filter(|issue| {
                matches!(
                    issue.rule.as_str(),
                    "focus-role-mismatch" | "unnamed-control" | "duplicate-sibling-name"
                ) && issue.key.as_deref().is_some_and(|k| {
                    k.starts_with(prefix) || k == "composer-autocomplete-popup"
                })
            })
            .map(|issue| format!("{issue:?}"))
            .collect()
    }

    #[test]
    fn suggestions_float_above_the_card_and_reveal_the_keyboard_selection() {
        use crate::text_flow::check::rect_of;

        for (query, scroll) in [("/", "ac-slash-scroll"), ("@", "ac-file-scroll")] {
            let mut rt = chat_runtime();
            rt.update(|s, _| {
                s.app.active_room_mut().unwrap().files =
                    (0..24).map(|n| format!("src/file-{n}.rs")).collect();
            });
            rt.frame(0.02);
            focus_composer(&mut rt);
            let transcript = rect_of(&rt, "primary-scroll");
            let offset = rt.scroll_offset_f64("primary-scroll");
            rt.key(KeyEvent { key: Key::Text(query.into()), mods: Mods::NONE });
            rt.frame(0.3);
            assert_eq!(rect_of(&rt, "primary-scroll"), transcript, "{query}");
            assert_eq!(rt.scroll_offset_f64("primary-scroll"), offset);

            rt.set_viewport((760.0, 410.0), 1.0);
            rt.frame(0.5);
            let card = rect_of(&rt, "composer-card");
            let popup = rect_of(&rt, "composer-autocomplete-popup");
            assert!((popup[0] - card[0]).abs() <= 1.0 && (popup[2] - card[2]).abs() <= 1.0,
                "{query}: {popup:?} vs {card:?}");
            assert!(popup[1] >= 7.0 && (popup[1] + popup[3] + 6.0 - card[1]).abs() <= 1.0,
                "{query}: {popup:?} vs {card:?}");
            let viewport = rect_of(&rt, scroll);
            assert!(viewport[3] > 32.0 && viewport[1] + viewport[3] <= card[1]);
            for (key, frame) in [(Key::Up, 0.6), (Key::Down, 0.7)] {
                rt.key(KeyEvent { key, mods: Mods::NONE });
                rt.frame(frame);
                let s = &rt.state;
                let list = super::resolve_autocomplete_for_state(s, s.app.active_room().unwrap()).unwrap();
                let active = rect_of(&rt, &list.option_key(s.autocomplete_idx));
                assert!(active[1] >= viewport[1] - 1.0
                    && active[1] + active[3] <= viewport[1] + viewport[3] + 1.0,
                    "{query}: {active:?} outside {viewport:?}");
                assert!(s.composer_edit.focused);
            }
            let hint = rt.elements().into_iter().find(|e| {
                e.text.as_deref() == Some("↑↓ select · Tab / ↵ insert")
            }).unwrap();
            let k = crate::theme_kit::build_kit_cached_for_state(&rt.state);
            let bg = k.ext::<crate::theme_kit::PocketTokens>().card_raised;
            assert!(crate::theme_kit::contrast_ratio(hint.text_color.unwrap(), bg) >= 4.5);

            rt.update(|_, tx| tx.blur());
            rt.frame(0.9);
            assert!(!popup_open(&rt), "{query} must not obscure the transcript after blur");
            assert_eq!(rt.state.composer_edit.text, query);
        }
    }

    #[test]
    fn filtering_mentions_resets_the_list_and_pointer_selection_keeps_focus() {
        let mut rt = chat_runtime();
        rt.update(|s, _| {
            s.app.active_room_mut().unwrap().files =
                (0..24).map(|n| format!("src/file-{n}.rs")).collect();
        });
        rt.frame(0.02);
        focus_composer(&mut rt);
        rt.key(KeyEvent { key: Key::Text("@".into()), mods: Mods::NONE });
        rt.frame(0.3);
        rt.key(KeyEvent { key: Key::Up, mods: Mods::NONE });
        rt.frame(0.4);
        assert!(rt.scroll_offset_f64("ac-file-scroll").unwrap().1 > 0.0);
        rt.key(KeyEvent { key: Key::Text("s".into()), mods: Mods::NONE });
        rt.frame(0.5);
        assert_eq!(rt.scroll_offset_f64("ac-file-scroll").unwrap().1, 0.0);
        rt.click("ac-file-0");
        rt.frame(0.8);
        assert_eq!(rt.state.composer_edit.text, "@src/file-0.rs ");
        assert!(rt.state.composer_edit.focused);
        assert!(!popup_open(&rt));
    }

    #[test]
    fn sb01_escape_closes_at_popup_keeps_focus_and_fixes_a11y() {
        let mut rt = chat_runtime();
        focus_composer(&mut rt);

        rt.key(KeyEvent {
            key: Key::Text("@".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.048);
        assert!(popup_open(&rt), "`@` must open autocomplete popup");

        let issues = popup_a11y_issues(&rt, "ac-file-");
        assert!(
            issues.is_empty(),
            "`@` popup rows must have 0 role/name a11y issues, got {}: {issues:?}",
            issues.len()
        );

        // First Escape dismisses popup and keeps focus in composer.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.064);
        assert!(
            !popup_open(&rt),
            "Escape with `@` popup open must close the popup"
        );
        assert!(
            rt.state.composer_edit.focused,
            "Escape closing `@` popup must keep focus in the composer"
        );

        // Typing continues into the focused composer and does not immediately re-open the hidden `@`.
        rt.key(KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.080);
        assert_eq!(rt.state.composer_edit.text, "@a");
        assert!(
            !popup_open(&rt),
            "typing onto a dismissed `@` mention must keep popup closed"
        );

        // Second Escape (popup already closed) does what Escape did before (blurs idle composer).
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.096);
        assert!(
            !rt.state.composer_edit.focused,
            "second Escape with popup closed must blur idle composer as before"
        );
    }

    #[test]
    fn sb01_escape_closes_slash_popup_keeps_focus_and_fixes_a11y() {
        let mut rt = chat_runtime();
        // Make room busy so we also verify first Escape does not arm double-Esc abort,
        // while second Escape does.
        rt.update(|s, _| {
            if let Some(room) = s.app.active_room_mut() {
                room.live.busy = true;
            }
        });
        rt.frame(0.032);
        focus_composer(&mut rt);

        rt.key(KeyEvent {
            key: Key::Text("/".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.048);
        assert!(popup_open(&rt), "`/` must open slash autocomplete popup");

        let issues = popup_a11y_issues(&rt, "ac-slash-");
        assert!(
            issues.is_empty(),
            "`/` popup rows must have 0 role/name a11y issues, got {}: {issues:?}",
            issues.len()
        );

        // First Escape dismisses slash popup, keeps focus, and does NOT arm double-Esc abort.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.064);
        assert!(
            !popup_open(&rt),
            "Escape with `/` popup open must close the popup"
        );
        assert!(
            rt.state.composer_edit.focused,
            "Escape closing `/` popup must keep focus in the composer"
        );
        assert!(
            rt.state.app.esc_pressed_at.is_none(),
            "first Escape closing `/` popup must not arm double-Esc abort"
        );

        // Typing onto the dismissed `/` keeps it hidden; deleting back to `/` re-opens it.
        rt.key(KeyEvent {
            key: Key::Text("m".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.080);
        assert_eq!(rt.state.composer_edit.text, "/m");
        assert!(
            !popup_open(&rt),
            "typing after dismissing `/` must keep popup hidden"
        );
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::NONE,
        });
        rt.frame(0.096);
        assert_eq!(rt.state.composer_edit.text, "/");
        assert!(
            popup_open(&rt),
            "deleting back to `/` must allow slash popup to re-open"
        );

        // Dismiss again, then second Escape does what Escape did before (blurs composer).
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.112);
        assert!(!popup_open(&rt));
        assert!(rt.state.composer_edit.focused);

        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.128);
        assert!(
            !rt.state.composer_edit.focused,
            "second Escape with popup closed must blur composer as before"
        );

        // Next Escape with composer unfocused while busy arms double-Esc abort.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.144);
        assert!(
            rt.state.app.esc_pressed_at.is_some(),
            "Escape after composer blurs while busy must arm double-Esc abort"
        );
    }

    #[test]
    fn inline_quote_mentions_do_not_offer_files_or_trigger_send_along() {
        let mut edit = rune::TextEdit::new("   > @src/private.rs");
        assert!(super::find_at_token_at_caret(&edit).is_none());
        assert!(!crate::app_state::mentions_files(&edit));
        edit.insert("\n@src/public.rs");
        assert!(crate::app_state::mentions_files(&edit));
        assert_eq!(
            super::find_at_token_at_caret(&edit).unwrap().1,
            "src/public.rs"
        );
    }

    #[test]
    fn b224b_p137_mention_at_caret_in_middle() {
        let mut rt = chat_runtime();
        rt.update(|s, _| {
            if let Some(room) = s.app.active_room_mut() {
                room.files = vec![
                    "README.md".into(),
                    "Cargo.toml".into(),
                    "src/main.rs".into(),
                    "src/lib.rs".into(),
                    "docs/my guide.md".into(),
                ];
            }
        });
        rt.frame(0.024);
        focus_composer(&mut rt);

        // Type text with surrounding words, move caret into the middle, and type `@ma`.
        rt.key(KeyEvent {
            key: Key::Text("Check  please".into()),
            mods: Mods::NONE,
        });
        for _ in 0..7 {
            rt.key(KeyEvent {
                key: Key::Left,
                mods: Mods::NONE,
            });
        }
        rt.key(KeyEvent {
            key: Key::Text("@ma".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.048);

        assert_eq!(rt.state.composer_edit.text, "Check @ma please");
        assert_eq!(rt.state.composer_edit.focus, 9);
        assert!(
            popup_open(&rt),
            "P-137: `@ma` at the caret in the middle of text must open file suggestions"
        );

        // Picking with Tab replaces only `@ma` and preserves surrounding text without double spaces.
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(0.064);

        assert_eq!(
            rt.state.composer_edit.text, "Check @src/main.rs please",
            "P-137: picking a file mention in the middle must replace only that word"
        );
        assert!(
            !popup_open(&rt),
            "P-137: popup must close after picking a file mention"
        );
        let pills: Vec<(std::ops::Range<usize>, String)> = rt
            .state
            .composer_edit
            .pills()
            .map(|(r, id)| (r, id.to_string()))
            .collect();
        assert_eq!(pills, vec![(6..18, "file:src/main.rs".to_string())]);
        assert_eq!(
            rt.state.composer_edit.focus, 19,
            "P-137: caret must land after the existing space following the inserted mention"
        );

        // Caret inside an existing `@` word replaces the entire word (not just the prefix before caret).
        rt.update(|s, _| {
            s.composer_edit.replace_text("See @sr_old now");
            s.composer_edit.set_caret(7); // "See @sr|_old now"
            super::sync_autocomplete_dismissal(s);
        });
        rt.frame(0.080);
        assert!(
            popup_open(&rt),
            "P-137: caret inside `@sr_old` must open suggestions for prefix `sr`"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(0.096);
        assert!(
            rt.state.composer_edit.text == "See @src/lib.rs now"
                || rt.state.composer_edit.text == "See @src/main.rs now",
            "P-137: picking with caret mid-word must replace the entire `@sr_old` token, got {:?}",
            rt.state.composer_edit.text
        );
        assert!(
            !rt.state.composer_edit.text.contains("_old"),
            "P-137: trailing suffix of replaced `@` token must not remain"
        );

        // Email address in middle of text must NOT open file suggestions.
        rt.update(|s, _| {
            s.composer_edit.replace_text("email user@main.rs now");
            s.composer_edit.set_caret(15); // "email user@main|.rs now"
            super::sync_autocomplete_dismissal(s);
        });
        rt.frame(0.112);
        assert!(
            !popup_open(&rt),
            "P-137: `@` embedded inside an email word must not trigger file suggestions"
        );

        // Mention directly after opening delimiter `(` in middle of text DOES open suggestions,
        // and picking preserves the closing `)`.
        rt.update(|s, _| {
            s.composer_edit.replace_text("see (@ma) later");
            s.composer_edit.set_caret(8); // "see (@ma|) later"
            super::sync_autocomplete_dismissal(s);
        });
        rt.frame(0.128);
        assert!(
            popup_open(&rt),
            "P-137: `(@ma` at the caret in the middle of text must open file suggestions"
        );
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(0.144);
        assert_eq!(
            rt.state.composer_edit.text, "see (@src/main.rs) later",
            "P-137: picking inside `(@ma)` must keep the closing `)`"
        );

        // Quoted mention with space in middle of text matches and quotes the inserted path.
        rt.update(|s, _| {
            s.composer_edit.replace_text("read @\"my gui\" next");
            s.composer_edit.set_caret(13); // read @"my gui|" next
            super::sync_autocomplete_dismissal(s);
        });
        rt.frame(0.160);
        assert!(
            popup_open(&rt),
            "P-137: quoted `@\"my gui` at the caret must open file suggestions"
        );
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(0.176);
        assert_eq!(
            rt.state.composer_edit.text, "read @\"docs/my guide.md\" next",
            "P-137: picking a spaced path must quote it and replace the whole quoted token"
        );

        // Shell mode (`!`) must not trigger `@` file suggestions.
        rt.update(|s, _| {
            s.composer_edit.replace_text("!echo @ma now");
            s.composer_edit.set_caret(9);
            super::sync_autocomplete_dismissal(s);
        });
        rt.frame(0.192);
        assert!(
            !popup_open(&rt),
            "P-137: shell mode (`!`) must not trigger `@` file suggestions"
        );
    }

    #[test]
    fn b224b_p137_file_list_refreshes_after_files_change() {
        use pp_protocol::types::{
            ChangedFile, ChangesResponse, ClientEntry, ConversationHeader, ServerEvent,
            ViewPayload,
        };
        use pp_state::AppAction;

        use crate::worker::{BackendCommand, BackendEvent};

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.now_secs = 10.0;
        let conv_id = st.app.active_session.expect("chat scene has active session");
        {
            let room = st.app.rooms.get_mut(&conv_id).expect("active room");
            room.files = vec!["README.md".into(), "src/main.rs".into()];
            room.changes = None;
            if room.header.cwd.is_empty() {
                room.header.cwd = "/tmp/workspace".into();
            }
            if room.agent.cwd.is_empty() {
                room.agent.cwd = room.header.cwd.clone();
            }
        }
        while rx.try_recv().is_ok() {}

        let drain_load_files =
            |rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>| -> Vec<u64> {
                let mut ids = Vec::new();
                while let Ok(cmd) = rx.try_recv() {
                    if let BackendCommand::App(AppAction::LoadFiles(id)) = cmd {
                        ids.push(id);
                    }
                }
                ids
            };

        // 1. ChangesLoaded introduces a newly added file -> refreshes LoadFiles once.
        let added_changes = ChangesResponse {
            repo: None,
            files: vec![ChangedFile {
                path: "src/fresh.rs".into(),
                kind: "added".into(),
                added: Some(12),
                removed: Some(0),
                by_pi: true,
                version: Some("v1".into()),
            }],
            more: 0,
            pi_only: Vec::new(),
        };
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ChangesLoaded {
            conversation_id: conv_id,
            changes: added_changes.clone(),
        }));
        assert_eq!(
            drain_load_files(&mut rx),
            vec![conv_id],
            "P-137: ChangesLoaded with a new file must trigger one LoadFiles refresh"
        );

        // Re-delivering the exact same ChangesLoaded must NOT trigger a second refresh.
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ChangesLoaded {
            conversation_id: conv_id,
            changes: added_changes,
        }));
        assert!(
            drain_load_files(&mut rx).is_empty(),
            "P-137: repeated identical ChangesLoaded must refresh at most once per change"
        );

        // Once FilesLoaded arrives with the refreshed list, `@fresh` at the caret suggests it.
        st.apply_backend_event(BackendEvent::Server(ServerEvent::FilesLoaded {
            conversation_id: conv_id,
            files: vec![
                "README.md".into(),
                "src/main.rs".into(),
                "src/fresh.rs".into(),
            ],
        }));
        assert!(drain_load_files(&mut rx).is_empty());

        st.composer_edit.replace_text("open @fresh please");
        st.composer_edit.set_caret(11);
        let room = st.app.rooms.get(&conv_id).expect("room");
        match super::resolve_autocomplete_for_state(&st, room) {
            Some(super::AutocompleteKind::Mention { token_range, items }) => {
                assert_eq!(token_range, 5..11);
                assert_eq!(items, vec![super::Mention::File("src/fresh.rs".into())]);
            }
            _ => panic!("P-137: refreshed file list must immediately feed `@` suggestions"),
        }

        // 2. View event carrying a new file-writing ToolResult refreshes LoadFiles once.
        let mut header = ConversationHeader::default();
        header.id = conv_id;
        header.cwd = room.header.cwd.clone();
        let write_view = ViewPayload {
            full: false,
            conversation: header.clone(),
            entries: vec![ClientEntry::ToolResult {
                id: 9001,
                call_id: "call-write-1".into(),
                name: "write".into(),
                text: "Wrote src/generated.rs".into(),
                is_error: false,
                at: Some(1_700_000_000),
                details: None,
                clipped: None,
                images: None,
                partial: None,
            }],
            ..Default::default()
        };
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
            write_view.clone(),
        ))));
        assert_eq!(
            drain_load_files(&mut rx),
            vec![conv_id],
            "P-137: View with a new mutating ToolResult must refresh LoadFiles once"
        );

        // Replaying the same View must NOT trigger another LoadFiles.
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(write_view))));
        assert!(
            drain_load_files(&mut rx).is_empty(),
            "P-137: unchanged View must not re-request LoadFiles"
        );

        // 2b. View event changing the session's folder (`cwd`) refreshes LoadFiles once.
        let mut moved_header = header;
        moved_header.cwd = "/tmp/other-workspace".into();
        let mut moved_view = ViewPayload {
            full: false,
            conversation: moved_header,
            ..Default::default()
        };
        moved_view.agent.cwd = "/tmp/other-workspace".into();
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
            moved_view.clone(),
        ))));
        assert_eq!(
            drain_load_files(&mut rx),
            vec![conv_id],
            "P-137: View changing session cwd must refresh LoadFiles once"
        );
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(moved_view))));
        assert!(
            drain_load_files(&mut rx).is_empty(),
            "P-137: repeated View with same cwd must not re-request LoadFiles"
        );

        // 3. Starting a new `@` mention after the recheck window refreshes once, not per keystroke.
        st.now_secs = 20.0;
        st.composer_edit.replace_text("check @g");
        st.composer_edit.set_caret(8);
        super::sync_autocomplete_dismissal(&mut st);
        assert_eq!(
            drain_load_files(&mut rx),
            vec![conv_id],
            "P-137: starting a new `@` mention after the recheck interval must refresh LoadFiles"
        );
        st.composer_edit.replace_text("check @ge");
        st.composer_edit.set_caret(9);
        super::sync_autocomplete_dismissal(&mut st);
        assert!(
            drain_load_files(&mut rx).is_empty(),
            "P-137: continuing the same `@` mention must not re-request LoadFiles"
        );
    }
}
