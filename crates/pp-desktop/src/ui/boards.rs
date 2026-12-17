use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, SessionListItem, SubagentBoardEntry, SubagentRunsOn};
use pp_state::family::{FamilyIndex, at_work, relative_age};
use pp_state::{AppAction, ColumnWidth, RoomState, folder_color_hex};
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

const SUBAGENTS_SEARCH_KEY: &str = "__board:subagents-search";
const SUBAGENTS_EXPAND_SCOPE: &str = "__board:subagents-expand";
const FAMILY_PAGE_SIZE: usize = 30;
const TEAM_BAR_FINISHED_WINDOW_MS: u64 = 86_400_000;
const TEAM_BAR_ACTIVE_LIMIT: usize = 8;
const TEAM_BAR_FINISHED_LIMIT: usize = 5;
const SUBAGENTS_CELL_LIMIT: usize = 32;
const SUBAGENTS_TILE_LIMIT: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum WorkState {
    Waiting = 0,
    Working = 1,
    Queued = 2,
    Failed = 3,
    Stopped = 4,
    Done = 5,
}

impl WorkState {
    fn from_str_state(state: &str) -> Self {
        match state {
            "waiting" => Self::Waiting,
            "working" | "running" => Self::Working,
            "queued" | "pending" => Self::Queued,
            "failed" | "error" => Self::Failed,
            "stopped" | "aborted" => Self::Stopped,
            _ => Self::Done,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Working => "working",
            Self::Queued => "queued",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Done => "done",
        }
    }

    fn colors(self, t: &PocketTokens) -> (Color, Color) {
        match self {
            Self::Waiting => (t.warn, t.warn_soft),
            Self::Working => (t.brand, t.brand_soft),
            Self::Queued => (t.muted, t.well),
            Self::Failed => (t.err, t.err_soft),
            Self::Stopped => (t.muted, t.well),
            Self::Done => (t.ok, t.ok_soft),
        }
    }

    fn dot_color(self, t: &PocketTokens) -> Color {
        match self {
            Self::Waiting => t.warn,
            Self::Working => t.brand,
            Self::Queued => t.muted,
            Self::Failed => t.err,
            Self::Stopped => t.faint,
            Self::Done => t.ok,
        }
    }
}

fn work_state_icon(state: WorkState, size: f32, t: &PocketTokens) -> El {
    match state {
        WorkState::Waiting => icons::svg(&icons::ALERT, size, t.warn),
        WorkState::Working => el()
            .size(size, size)
            .center()
            .child(
                el().size((size * 0.92).max(12.0), (size * 0.92).max(12.0))
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .center()
                    .child(el().size(7.5, 7.5).radius(t.r_pill).fill(t.brand)),
            ),
        WorkState::Queued => icons::svg(&icons::CLOCK, (size - 0.5).max(11.0), t.muted),
        WorkState::Failed => icons::svg(&icons::CLOSE, size, t.err),
        WorkState::Stopped => icons::svg(&icons::STOP, (size - 1.5).max(10.0), t.muted),
        WorkState::Done => icons::svg(&icons::CHECK, size, t.ok),
    }
}

/// Strips raw markdown formatting (`**`, `__`, `` ` ``, `#`, links, blockquotes, list markers)
/// and collapses whitespace into a calm single-line plain-text preview.
fn strip_markdown_preview(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(512));
    let mut prev_space = true;

    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Skip bare fence lines like ```rust
        if line.starts_with("```") {
            continue;
        }
        // Strip leading blockquote / heading / bullet prefixes
        loop {
            let before = line;
            line = line.trim_start_matches('#').trim_start();
            line = line.trim_start_matches('>').trim_start();
            if let Some(rest) = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("+ "))
            {
                line = rest.trim_start();
            }
            if line == before {
                break;
            }
        }
        if line.is_empty() {
            continue;
        }
        if !cleaned.is_empty() && !prev_space {
            cleaned.push(' ');
            prev_space = true;
        }

        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            // Markdown link [label](url) -> label
            if bytes[i] == b'['
                && let Some(close_bracket) = line[i + 1..].find(']')
            {
                let after_bracket = i + 1 + close_bracket + 1;
                if bytes.get(after_bracket) == Some(&b'(')
                    && let Some(close_paren) = line[after_bracket + 1..].find(')')
                {
                    let label = &line[i + 1..i + 1 + close_bracket];
                    for ch in label.chars() {
                        if matches!(ch, '*' | '_' | '`' | '~') {
                            continue;
                        }
                        if ch.is_whitespace() {
                            if !prev_space {
                                cleaned.push(' ');
                                prev_space = true;
                            }
                        } else {
                            cleaned.push(ch);
                            prev_space = false;
                        }
                    }
                    i = after_bracket + 1 + close_paren + 1;
                    continue;
                }
            }

            // Strip paired markdown tokens: **, __, ~~, ```, `
            if line[i..].starts_with("```") {
                i += 3;
                continue;
            }
            if line[i..].starts_with("**")
                || line[i..].starts_with("__")
                || line[i..].starts_with("~~")
            {
                i += 2;
                continue;
            }
            if bytes[i] == b'`' {
                i += 1;
                continue;
            }

            let Some(ch) = line[i..].chars().next() else {
                break;
            };
            let ch_len = ch.len_utf8();
            // Strip stray standalone emphasis asterisks surrounding words
            if ch == '*' {
                let left_ws = i == 0 || bytes[i - 1].is_ascii_whitespace();
                let right_ws = i + ch_len >= bytes.len()
                    || bytes[i + ch_len].is_ascii_whitespace()
                    || matches!(bytes[i + ch_len], b'.' | b',' | b':' | b';' | b')');
                if left_ws || right_ws {
                    i += ch_len;
                    continue;
                }
            }
            if ch.is_whitespace() {
                if !prev_space {
                    cleaned.push(' ');
                    prev_space = true;
                }
            } else {
                cleaned.push(ch);
                prev_space = false;
            }
            i += ch_len;
        }
    }

    cleaned.trim().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TeamKind {
    Subagent,
    LinkedWorker,
}

#[derive(Debug, Clone)]
struct TeamItem {
    conv_id: ConversationId,
    kind: TeamKind,
    name: String,
    state: WorkState,
    runs_on: Option<SubagentRunsOn>,
    model_fallback: Option<String>,
    snippet: String,
    approval_id: Option<String>,
    unresolved_failure: bool,
    dismiss_at: u64,
    timestamp: u64,
    spend: f64,
}

impl TeamItem {
    fn model_display(&self) -> Option<(String, bool)> {
        if let Some(ro) = &self.runs_on
            && !ro.name.trim().is_empty()
        {
            return Some((ro.name.clone(), ro.other));
        }
        self.model_fallback
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .map(|m| (m.to_string(), false))
    }
}

/// Deterministic reference timestamp in milliseconds (never reads `s.now_secs`).
fn reference_now_ms(s: &DesktopState, room: Option<&RoomState>) -> u64 {
    let mut best = s.app.running_board.as_ref().map_or(0, |rb| rb.now);
    for sess in &s.app.sessions {
        best = best.max(sess.updated_at.max(sess.ended_at.unwrap_or(0)));
    }
    if let Some(r) = room {
        for sub in &r.subagents {
            best = best.max(sub.answered_at.unwrap_or(0).max(sub.asked_at.unwrap_or(0)));
        }
    }
    best
}

fn format_future_delta(target_ms: u64, now_ms: u64) -> String {
    if target_ms == 0 {
        return "unscheduled".to_string();
    }
    if now_ms == 0 || target_ms <= now_ms {
        return "due now".to_string();
    }
    let diff_secs = (target_ms - now_ms) / 1000;
    if diff_secs < 60 {
        "in <1m".to_string()
    } else if diff_secs < 3600 {
        format!("in {}m", diff_secs / 60)
    } else if diff_secs < 86_400 {
        format!("in {}h", diff_secs / 3600)
    } else {
        format!("in {}d", diff_secs / 86_400)
    }
}

fn peek_snippet(s: &DesktopState, conv_id: ConversationId) -> Option<String> {
    let peek = s.app.peeks.get(&conv_id)?;
    for line in peek.lines.iter().rev() {
        if let Some(st) = line.as_str().filter(|x| !x.trim().is_empty()) {
            let clean = strip_markdown_preview(st);
            if !clean.is_empty() {
                return Some(clean);
            }
        }
        if let Some(st) = line
            .get("text")
            .and_then(|v| v.as_str())
            .filter(|x| !x.trim().is_empty())
        {
            let clean = strip_markdown_preview(st);
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

fn lookup_approval_id(
    s: &DesktopState,
    room: Option<&RoomState>,
    conv_id: ConversationId,
) -> Option<(String, String)> {
    if let Some(r) = room
        && let Some(a) = r.approvals.iter().find(|a| a.conversation_id == Some(conv_id))
    {
        let label = if !a.subject.trim().is_empty() {
            format!("{} · {}", a.tool, a.subject)
        } else {
            a.tool.clone()
        };
        return Some((a.id.clone(), label));
    }
    if let Some(sess) = s.app.session_by_id(conv_id)
        && let Some(a) = &sess.approval
    {
        let label = if !a.subject.trim().is_empty() {
            format!("{} · {}", a.tool, a.subject)
        } else {
            a.tool.clone()
        };
        return Some((a.id.clone(), label));
    }
    for r in s.app.rooms.values() {
        if let Some(a) = r.approvals.iter().find(|a| a.conversation_id == Some(conv_id)) {
            let label = if !a.subject.trim().is_empty() {
                format!("{} · {}", a.tool, a.subject)
            } else {
                a.tool.clone()
            };
            return Some((a.id.clone(), label));
        }
    }
    None
}

fn small_pill(label: String, fg: Color, bg: Color, border: Color, t: &PocketTokens) -> El {
    el().px(6.5)
        .py(1.5)
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, border)
        .fluid()
        .child(
            text(label)
                .font(TextStyle::new(10.0, 560.0).mono().lh(12.5))
                .color(fg)
                .truncate(),
        )
}

fn model_badge(name: String, other: bool, t: &PocketTokens) -> El {
    let mut badge = row()
        .px(6.0)
        .py(1.5)
        .gap(3.5)
        .items_center()
        .radius(5.0)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            text(name)
                .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                .color(t.muted)
                .truncate()
                .max_w(160.0),
        );
    if other {
        badge = badge.child(icons::svg(&icons::ARROW_UP_RIGHT, 10.0, t.faint));
    }
    badge
}

#[allow(clippy::too_many_arguments)]
fn action_chip(
    key: String,
    label: &str,
    fg: Color,
    bg: Color,
    border: Color,
    hover: Color,
    t: &PocketTokens,
    k: &Kit,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    el().key(key)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .on_press(on_click)
        .child(text(label).font(k.ty.small_medium).color(fg))
}

#[allow(clippy::too_many_arguments)]
fn icon_action_chip(
    key: String,
    leading: Option<&'static Icon>,
    label: &str,
    trailing: Option<&'static Icon>,
    fg: Color,
    bg: Color,
    border: Color,
    hover: Color,
    t: &PocketTokens,
    k: &Kit,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut btn = row()
        .key(key)
        .h(24.0)
        .px(8.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .on_press(on_click);

    if let Some(ic) = leading {
        btn = btn.child(icons::svg(ic, 12.5, fg));
    }
    btn = btn.child(text(label).font(k.ty.small_medium).color(fg));
    if let Some(ic) = trailing {
        btn = btn.child(icons::svg(ic, 12.0, fg));
    }
    btn
}

fn is_board_expanded(s: &DesktopState, key: &str) -> bool {
    s.surface_pending
        .get(SUBAGENTS_EXPAND_SCOPE)
        .and_then(|m| m.get(key))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn toggle_board_expanded(s: &mut DesktopState, key: String) {
    let entry = s
        .surface_pending
        .entry(SUBAGENTS_EXPAND_SCOPE.to_string())
        .or_default();
    let cur = entry
        .get(&key)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    entry.insert(key, serde_json::Value::Bool(!cur));
}

// ===========================================================================
// 1. In-Session Work / Team Bar (mounted directly above Composer)
// ===========================================================================

fn collect_team_bar_items(
    s: &DesktopState,
    room: &RoomState,
    ref_now_ms: u64,
) -> (Vec<TeamItem>, Vec<TeamItem>) {
    let conv_id = room.header.id;
    let cleared_at = s.app.work_cleared_at.get(&conv_id).copied().unwrap_or(0);

    let mut active_items: Vec<TeamItem> = Vec::new();
    let mut finished_items: Vec<TeamItem> = Vec::new();
    let mut seen_ids: HashSet<ConversationId> = HashSet::new();

    // 1) Collect room.subagents
    for sub in &room.subagents {
        let state = WorkState::from_str_state(sub.derived_state());
        let unresolved = sub.is_unresolved_failure();
        let active = matches!(
            state,
            WorkState::Waiting | WorkState::Working | WorkState::Queued
        ) || unresolved;
        let ts = sub.answered_at.or(sub.asked_at).unwrap_or(0);

        if !active {
            if sub.hidden || (cleared_at > 0 && ts <= cleared_at) {
                continue;
            }
            let within_24h = ref_now_ms == 0
                || (ts > 0 && ref_now_ms.saturating_sub(ts) <= TEAM_BAR_FINISHED_WINDOW_MS);
            if !within_24h {
                continue;
            }
        }

        let approval_hit = lookup_approval_id(s, Some(room), sub.conversation_id);
        let snippet = if let Some(err) = sub.error.as_deref().filter(|e| !e.trim().is_empty()) {
            strip_markdown_preview(err)
        } else if let Some((_, ref alabel)) = approval_hit {
            strip_markdown_preview(alabel)
        } else if let Some(ab) = &sub.approval {
            if !ab.subject.trim().is_empty() {
                strip_markdown_preview(&format!("{} · {}", ab.tool, ab.subject))
            } else {
                ab.tool.clone()
            }
        } else if let Some(asked) = sub
            .asked
            .as_deref()
            .or(sub.task.as_deref())
            .filter(|a| !a.trim().is_empty())
        {
            strip_markdown_preview(asked)
        } else {
            peek_snippet(s, sub.conversation_id).unwrap_or_default()
        };

        let spend = s
            .app
            .session_by_id(sub.conversation_id)
            .and_then(|x| x.spend)
            .unwrap_or(0.0);

        seen_ids.insert(sub.conversation_id);
        let item = TeamItem {
            conv_id: sub.conversation_id,
            kind: TeamKind::Subagent,
            name: if sub.name.trim().is_empty() {
                format!("agent-{}", sub.conversation_id)
            } else {
                sub.name.clone()
            },
            state,
            runs_on: sub.runs_on.clone(),
            model_fallback: sub.model.clone(),
            snippet,
            approval_id: approval_hit.map(|(id, _)| id),
            unresolved_failure: unresolved,
            dismiss_at: ts,
            timestamp: ts,
            spend,
        };
        if active {
            active_items.push(item);
        } else {
            finished_items.push(item);
        }
    }

    // 2) Collect direct linked worker sessions not already covered by room.subagents
    for sess in &s.app.sessions {
        if sess.is_archived() {
            continue;
        }
        if sess.linked_from.as_ref().map(|l| l.id) != Some(conv_id) {
            continue;
        }
        if !seen_ids.insert(sess.id) {
            continue;
        }

        let has_bg = sess.background.unwrap_or(0) > 0;
        let state = if sess.approval.is_some() || sess.waiting {
            WorkState::Waiting
        } else if sess.busy || sess.limited.is_some() || has_bg {
            WorkState::Working
        } else if sess.queued.unwrap_or(0) > 0 {
            WorkState::Queued
        } else if sess.is_failed() || sess.has_failed_agents() {
            WorkState::Failed
        } else if sess.stopped.is_some() {
            WorkState::Stopped
        } else {
            WorkState::Done
        };

        let ts = sess.ended_at.unwrap_or(sess.updated_at);
        let unresolved = state == WorkState::Failed && (cleared_at == 0 || ts > cleared_at);
        let active = matches!(
            state,
            WorkState::Waiting | WorkState::Working | WorkState::Queued
        ) || unresolved
            || has_bg;

        if !active {
            if cleared_at > 0 && ts <= cleared_at {
                continue;
            }
            let within_24h = ref_now_ms == 0
                || (ts > 0 && ref_now_ms.saturating_sub(ts) <= TEAM_BAR_FINISHED_WINDOW_MS);
            if !within_24h {
                continue;
            }
        }

        let approval_hit = lookup_approval_id(s, Some(room), sess.id);
        let snippet = if let Some(fail) = sess.failure.as_deref().filter(|f| !f.trim().is_empty())
        {
            strip_markdown_preview(fail)
        } else if let Some((_, ref alabel)) = approval_hit {
            strip_markdown_preview(alabel)
        } else if let Some(step) = sess
            .step
            .as_ref()
            .map(|st| st.text.as_str())
            .filter(|st| !st.trim().is_empty())
        {
            strip_markdown_preview(step)
        } else {
            peek_snippet(s, sess.id).unwrap_or_default()
        };

        let item = TeamItem {
            conv_id: sess.id,
            kind: TeamKind::LinkedWorker,
            name: sess.display_title().to_string(),
            state,
            runs_on: None,
            model_fallback: sess.model.clone(),
            snippet,
            approval_id: approval_hit.map(|(id, _)| id),
            unresolved_failure: unresolved,
            dismiss_at: ts,
            timestamp: ts,
            spend: sess.spend.unwrap_or(0.0),
        };
        if active {
            active_items.push(item);
        } else {
            finished_items.push(item);
        }
    }

    active_items.sort_by(|a, b| {
        a.state
            .cmp(&b.state)
            .then_with(|| b.timestamp.cmp(&a.timestamp))
            .then_with(|| a.name.cmp(&b.name))
    });
    finished_items.sort_by(|a, b| {
        b.timestamp
            .cmp(&a.timestamp)
            .then_with(|| a.state.cmp(&b.state))
            .then_with(|| a.name.cmp(&b.name))
    });

    (active_items, finished_items)
}

/// Renders the in-session Team / Work Bar above the composer.
/// Hidden only when there are no active items, no recent (<24h, uncleared) finished items,
/// and no spend-hold active.
pub fn render_team_bar(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let conv_id = room.header.id;
    let ref_now_ms = reference_now_ms(s, Some(room));
    let (active_items, finished_items) = collect_team_bar_items(s, room, ref_now_ms);
    let held = room.subagents_held || room.linked_reports_held;

    if active_items.is_empty() && finished_items.is_empty() && !held {
        return el().key("team-bar-hidden").h(0.0);
    }

    let t = k.ext::<PocketTokens>();
    let is_finished_only = active_items.is_empty() && !held;

    let mut c_waiting = 0usize;
    let mut c_working = 0usize;
    let mut c_queued = 0usize;
    let mut c_failed_active = 0usize;
    let mut total_spend = 0.0f64;
    let mut max_item_ts = 0u64;

    for it in &active_items {
        match it.state {
            WorkState::Waiting => c_waiting += 1,
            WorkState::Working => c_working += 1,
            WorkState::Queued => c_queued += 1,
            WorkState::Failed => c_failed_active += 1,
            _ => {}
        }
        total_spend += it.spend;
        max_item_ts = max_item_ts.max(it.timestamp);
    }

    let mut c_done = 0usize;
    let mut c_stopped = 0usize;
    let mut c_failed_fin = 0usize;
    for it in &finished_items {
        match it.state {
            WorkState::Done => c_done += 1,
            WorkState::Stopped => c_stopped += 1,
            WorkState::Failed => c_failed_fin += 1,
            _ => {}
        }
        total_spend += it.spend;
        max_item_ts = max_item_ts.max(it.timestamp);
    }

    let mut finished_parts = Vec::new();
    if c_done > 0 {
        finished_parts.push(format!("{c_done} done"));
    }
    if c_stopped > 0 {
        finished_parts.push(format!("{c_stopped} stopped"));
    }
    if c_failed_fin > 0 {
        finished_parts.push(format!("{c_failed_fin} failed"));
    }
    let finished_summary = finished_parts.join(" · ");

    let default_open = c_waiting > 0 || c_failed_active > 0;
    let is_open = s
        .team_bar_open
        .get(&conv_id)
        .copied()
        .unwrap_or(default_open);
    let show_finished = s
        .team_bar_show_finished
        .get(&conv_id)
        .copied()
        .unwrap_or(false);

    let summary_bar = if is_finished_only {
        // Sleek, ultra-compact 1-line folded Team Bar for recent (<24h, uncleared) finished work
        let mut toggle_area = row()
            .key(format!("team-bar-toggle-{conv_id}"))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .py(2.0)
            .gap(7.0)
            .items_center()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut DesktopState| {
                let cur = s
                    .team_bar_open
                    .get(&conv_id)
                    .copied()
                    .unwrap_or(default_open);
                s.team_bar_open.insert(conv_id, !cur);
            })
            .child(icons::svg(&icons::FORK, 13.0, t.muted))
            .child(text("Team").font(k.ty.small_medium).color(t.text))
            .child(
                text(&finished_summary)
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            );

        if total_spend >= 0.01 {
            toggle_area = toggle_area.child(
                text(format!("${total_spend:.2}"))
                    .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                    .color(t.faint),
            );
        }

        let clear_ghost = el()
            .key(format!("team-bar-clear-ghost-{conv_id}"))
            .h(22.0)
            .px(7.0)
            .center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.well)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut DesktopState| {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                let cutoff = now_ms
                    .max(ref_now_ms)
                    .max(max_item_ts.saturating_add(1));
                s.app.work_cleared_at.insert(conv_id, cutoff);
                s.team_bar_open.remove(&conv_id);
                s.save_prefs();
            })
            .child(text("Clear").font(k.ty.small_medium).color(t.muted));

        let chevron_btn = row()
            .key(format!("team-bar-chevron-{conv_id}"))
            .size(22.0, 22.0)
            .center()
            .radius(t.r_row)
            .hover_fill(t.well)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut DesktopState| {
                let cur = s
                    .team_bar_open
                    .get(&conv_id)
                    .copied()
                    .unwrap_or(default_open);
                s.team_bar_open.insert(conv_id, !cur);
            })
            .child(icons::svg(
                if is_open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                },
                14.0,
                t.muted,
            ));

        row()
            .key(format!("team-bar-summary-{conv_id}"))
            .w_full()
            .min_h(32.0)
            .px(10.0)
            .py(4.0)
            .gap(6.0)
            .items_center()
            .fill(t.card)
            .hover_fill(t.card_raised)
            .child(toggle_area)
            .child(clear_ghost)
            .child(chevron_btn)
    } else {
        // Folded header (BarSummary): up to 6 clean 7px status dots + natural counts + lead snippet
        let mut dots = row().gap(4.0).items_center();
        for it in active_items.iter().take(6) {
            dots = dots.child(
                el().size(7.0, 7.0)
                    .radius(t.r_pill)
                    .fill(it.state.dot_color(&t)),
            );
        }
        if active_items.len() > 6 {
            dots = dots.child(
                el().px(5.0)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(format!("+{}", active_items.len() - 6))
                            .font(TextStyle::new(9.5, 580.0).mono().lh(11.0))
                            .color(t.muted),
                    ),
            );
        }

        let mut count_segments: Vec<(String, Color)> = Vec::new();
        if c_waiting > 0 {
            let lbl = if c_waiting == 1 {
                "1 waits for you".to_string()
            } else {
                format!("{c_waiting} wait for you")
            };
            count_segments.push((lbl, t.warn));
        }
        if c_working > 0 {
            count_segments.push((format!("{c_working} working"), t.brand));
        }
        if c_queued > 0 {
            count_segments.push((format!("{c_queued} queued"), t.muted));
        }
        if c_failed_active > 0 {
            count_segments.push((format!("{c_failed_active} failed"), t.err));
        }
        if count_segments.is_empty() && held {
            count_segments.push(("Reports held".to_string(), t.warn));
        }

        let mut counts_row = row().gap(5.0).items_center();
        for (idx, (lbl, colr)) in count_segments.into_iter().enumerate() {
            if idx > 0 {
                counts_row = counts_row.child(text("·").font(k.ty.small).color(t.faint));
            }
            counts_row = counts_row.child(text(lbl).font(k.ty.small_medium).color(colr));
        }

        let lead_snippet = active_items
            .first()
            .and_then(|it| {
                if it.snippet.is_empty() {
                    None
                } else {
                    Some(format!("{}: {}", it.name, it.snippet))
                }
            })
            .or_else(|| {
                room.live
                    .tools
                    .first()
                    .map(|tool| format!("Lead running {}", tool.name))
            })
            .unwrap_or_default();

        let mut bar = row()
            .key(format!("team-bar-summary-{conv_id}"))
            .w_full()
            .min_h(34.0)
            .px(12.0)
            .py(6.0)
            .gap(9.0)
            .items_center()
            .fill(t.card)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut DesktopState| {
                let cur = s
                    .team_bar_open
                    .get(&conv_id)
                    .copied()
                    .unwrap_or(default_open);
                s.team_bar_open.insert(conv_id, !cur);
            });

        if !active_items.is_empty() {
            bar = bar.child(dots);
        }
        bar = bar.child(counts_row);

        if !lead_snippet.is_empty() {
            bar = bar.child(
                text(lead_snippet)
                    .font(k.ty.small)
                    .color(t.faint)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            );
        } else {
            bar = bar.child(el().grow(1.0));
        }

        if total_spend >= 0.01 {
            bar = bar.child(
                text(format!("${total_spend:.2}"))
                    .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                    .color(t.muted),
            );
        }

        bar.child(icons::svg(
            if is_open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            14.0,
            t.muted,
        ))
    };

    let border_color = if c_waiting > 0 {
        t.warn.alpha(0.42)
    } else if c_failed_active > 0 {
        t.err.alpha(0.40)
    } else if is_finished_only {
        t.hair
    } else {
        t.hair_strong
    };

    let mut card = col()
        .key(format!("team-bar-{conv_id}"))
        .w_full()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, border_color)
        .clip_rounded(10.0);

    match s.app.column_width {
        ColumnWidth::Comfortable => card = card.max_w(860.0),
        ColumnWidth::Wide => card = card.max_w(1200.0),
        ColumnWidth::Full => {}
    }

    // Held banner (if subagents_held or linked_reports_held)
    if held {
        let held_banner = row()
            .key(format!("team-bar-held-{conv_id}"))
            .w_full()
            .px(12.0)
            .py(7.0)
            .gap(8.0)
            .items_center()
            .fill(t.warn_soft)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.warn.alpha(0.32))
            .child(icons::svg(&icons::ALERT, 14.0, t.warn))
            .child(
                text("Reports held by spend limit")
                    .font(k.ty.small_medium)
                    .color(t.warn)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(icon_action_chip(
                format!("team-bar-raise-limit-{conv_id}"),
                None,
                "Raise limit",
                Some(&icons::ARROW_RIGHT),
                t.warn,
                t.card,
                t.warn.alpha(0.42),
                t.warn.alpha(0.20),
                &t,
                k,
                |s: &mut DesktopState| s.run_named_action("usage-spend"),
            ));
        card = card.child(held_banner);
    }

    card = card.child(summary_bar);

    if is_open {
        let mut rows_col = col()
            .key(format!("team-bar-list-{conv_id}"))
            .w_full()
            .max_h(260.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default());

        if is_finished_only {
            for (idx, item) in finished_items.iter().take(TEAM_BAR_FINISHED_LIMIT).enumerate() {
                if idx > 0 {
                    rows_col = rows_col.child(el().w_full().h(1.0).fill(t.hair));
                }
                rows_col = rows_col.child(render_team_item_row(s, item, &t, k));
            }

            let footer = if finished_items.len() > TEAM_BAR_FINISHED_LIMIT {
                let extra = finished_items.len() - TEAM_BAR_FINISHED_LIMIT;
                row()
                    .key(format!("team-bar-more-finished-{conv_id}"))
                    .w_full()
                    .px(12.0)
                    .py(7.0)
                    .gap(5.0)
                    .items_center()
                    .fill(t.well)
                    .hover_fill(t.card_raised)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut DesktopState| {
                        s.open_workspace_board(WorkspaceBoard::Subagents);
                    })
                    .child(
                        text(format!("{extra} more · Open Subagents Board"))
                            .font(k.ty.small_medium)
                            .color(t.link),
                    )
                    .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link))
            } else {
                row()
                    .key(format!("team-bar-footer-{conv_id}"))
                    .w_full()
                    .px(12.0)
                    .py(7.0)
                    .gap(8.0)
                    .items_center()
                    .fill(t.well)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                    .child(text("Last 24h").font(k.ty.small).color(t.faint))
                    .child(el().grow(1.0))
                    .child(
                        row()
                            .key(format!("team-bar-board-link-{conv_id}"))
                            .px(7.0)
                            .py(3.0)
                            .gap(4.0)
                            .items_center()
                            .radius(t.r_row)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .on_press(|s: &mut DesktopState| {
                                s.open_workspace_board(WorkspaceBoard::Subagents);
                            })
                            .child(
                                text("Open Subagents Board")
                                    .font(k.ty.small_medium)
                                    .color(t.link),
                            )
                            .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link)),
                    )
            };

            card = card
                .child(el().w_full().h(1.0).fill(t.hair))
                .child(rows_col.scroll_bar(k))
                .child(footer);
        } else {
            let mut rendered_any = false;
            for item in active_items.iter().take(TEAM_BAR_ACTIVE_LIMIT) {
                if rendered_any {
                    rows_col = rows_col.child(el().w_full().h(1.0).fill(t.hair));
                }
                rows_col = rows_col.child(render_team_item_row(s, item, &t, k));
                rendered_any = true;
            }

            if active_items.len() > TEAM_BAR_ACTIVE_LIMIT {
                if rendered_any {
                    rows_col = rows_col.child(el().w_full().h(1.0).fill(t.hair));
                }
                rows_col = rows_col.child(
                    row()
                        .key(format!("team-bar-more-active-{conv_id}"))
                        .w_full()
                        .px(12.0)
                        .py(8.0)
                        .gap(6.0)
                        .items_center()
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut DesktopState| {
                            s.open_workspace_board(WorkspaceBoard::Subagents);
                        })
                        .child(
                            text(format!("Show all {} active", active_items.len()))
                                .font(k.ty.small_medium)
                                .color(t.link),
                        )
                        .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link)),
                );
                rendered_any = true;
            }

            if show_finished && !finished_items.is_empty() {
                for item in finished_items.iter().take(TEAM_BAR_FINISHED_LIMIT) {
                    if rendered_any {
                        rows_col = rows_col.child(el().w_full().h(1.0).fill(t.hair));
                    }
                    rows_col = rows_col.child(render_team_item_row(s, item, &t, k));
                    rendered_any = true;
                }

                if finished_items.len() > TEAM_BAR_FINISHED_LIMIT {
                    let extra = finished_items.len() - TEAM_BAR_FINISHED_LIMIT;
                    rows_col = rows_col
                        .child(el().w_full().h(1.0).fill(t.hair))
                        .child(
                            row()
                                .key(format!("team-bar-more-finished-{conv_id}"))
                                .w_full()
                                .px(12.0)
                                .py(8.0)
                                .gap(6.0)
                                .items_center()
                                .hover_fill(t.card_raised)
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut DesktopState| {
                                    s.open_workspace_board(WorkspaceBoard::Subagents);
                                })
                                .child(
                                    text(format!("{extra} more · Open Subagents Board"))
                                        .font(k.ty.small_medium)
                                        .color(t.link),
                                )
                                .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link)),
                        );
                }
            }

            // Footer bar
            let mut footer = row()
                .key(format!("team-bar-footer-{conv_id}"))
                .w_full()
                .px(12.0)
                .py(7.0)
                .gap(8.0)
                .items_center()
                .fill(t.well)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

            if !finished_items.is_empty() {
                let summary_txt = format!("Recent (24h): {finished_summary}");

                footer = footer
                    .child(text(summary_txt).font(k.ty.small).color(t.muted).truncate())
                    .child(action_chip(
                        format!("team-bar-toggle-fin-{conv_id}"),
                        if show_finished { "Hide" } else { "Show" },
                        t.muted,
                        t.card,
                        t.hair,
                        t.card_raised,
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            let cur = s
                                .team_bar_show_finished
                                .get(&conv_id)
                                .copied()
                                .unwrap_or(false);
                            s.team_bar_show_finished.insert(conv_id, !cur);
                        },
                    ))
                    .child(action_chip(
                        format!("team-bar-clear-fin-{conv_id}"),
                        "Clear",
                        t.muted,
                        t.card,
                        t.hair,
                        t.card_raised,
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            let now_ms = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map_or(0, |d| d.as_millis() as u64);
                            let cutoff = now_ms
                                .max(ref_now_ms)
                                .max(max_item_ts.saturating_add(1));
                            s.app.work_cleared_at.insert(conv_id, cutoff);
                            s.save_prefs();
                        },
                    ));
            }

            footer = footer.child(el().grow(1.0)).child(
                row()
                    .key(format!("team-bar-board-link-{conv_id}"))
                    .px(7.0)
                    .py(3.0)
                    .gap(4.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut DesktopState| {
                        s.open_workspace_board(WorkspaceBoard::Subagents);
                    })
                    .child(
                        text("Subagents board")
                            .font(k.ty.small_medium)
                            .color(t.link),
                    )
                    .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link)),
            );

            card = card
                .child(el().w_full().h(1.0).fill(t.hair))
                .child(rows_col.scroll_bar(k))
                .child(footer);
        }
    }

    col()
        .key(format!("team-bar-wrap-{conv_id}"))
        .w_full()
        .items_center()
        .px(16.0)
        .pb(6.0)
        .child(card)
}

fn render_team_item_row(s: &DesktopState, item: &TeamItem, t: &PocketTokens, k: &Kit) -> El {
    let item_id = item.conv_id;
    let kind = item.kind;
    let stop_armed = s.team_bar_stop_confirm == Some(item_id);

    // Line 1: crisp status icon + optional fork icon + bold name + model badge + right actions
    let mut title_click = row()
        .key(format!("team-row-open-{item_id}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut DesktopState| match kind {
            TeamKind::Subagent => s.open_subagent(item_id),
            TeamKind::LinkedWorker => s.switch_to_session(item_id),
        })
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(work_state_icon(item.state, 14.0, t)),
        );

    if kind == TeamKind::LinkedWorker {
        title_click = title_click.child(icons::svg(&icons::FORK, 12.0, t.muted));
    }

    title_click = title_click.child(
        text(&item.name)
            .font(TextStyle::new(12.5, 600.0).lh(16.0))
            .color(t.text)
            .truncate()
            .shrink()
            .min_w(0.0),
    );

    if let Some((model_name, other)) = item.model_display() {
        title_click = title_click.child(model_badge(model_name, other, t));
    }

    let mut actions = row().gap(5.0).items_center();

    // Inline approval Allow / Deny
    if let Some(aid) = &item.approval_id {
        let aid_allow = aid.clone();
        let aid_deny = aid.clone();
        actions = actions
            .child(action_chip(
                format!("team-allow-{item_id}"),
                "Allow",
                t.ok,
                t.ok_soft,
                t.ok.alpha(0.45),
                t.ok.alpha(0.22),
                t,
                k,
                move |s: &mut DesktopState| {
                    s.send_command(BackendCommand::RespondApprovalWithValues {
                        id: aid_allow.clone(),
                        allow: true,
                        values: None,
                    });
                },
            ))
            .child(action_chip(
                format!("team-deny-{item_id}"),
                "Deny",
                t.err,
                t.err_soft,
                t.err.alpha(0.45),
                t.err.alpha(0.22),
                t,
                k,
                move |s: &mut DesktopState| {
                    s.send_command(BackendCommand::RespondApprovalWithValues {
                        id: aid_deny.clone(),
                        allow: false,
                        values: None,
                    });
                },
            ));
    }

    // Stop button with inline Confirm / Keep
    if matches!(
        item.state,
        WorkState::Waiting | WorkState::Working | WorkState::Queued
    ) {
        if stop_armed {
            actions = actions
                .child(action_chip(
                    format!("team-stop-confirm-{item_id}"),
                    "Confirm",
                    t.ink_on(t.err),
                    t.err,
                    t.err,
                    t.err.alpha(0.85),
                    t,
                    k,
                    move |s: &mut DesktopState| {
                        s.team_bar_stop_confirm = None;
                        s.dispatch(AppAction::Abort(item_id));
                    },
                ))
                .child(action_chip(
                    format!("team-stop-cancel-{item_id}"),
                    "Keep",
                    t.muted,
                    t.well,
                    t.hair,
                    t.card_raised,
                    t,
                    k,
                    |s: &mut DesktopState| {
                        s.team_bar_stop_confirm = None;
                    },
                ));
        } else {
            actions = actions.child(action_chip(
                format!("team-stop-{item_id}"),
                "Stop",
                t.err,
                Color::TRANSPARENT,
                t.hair,
                t.err_soft,
                t,
                k,
                move |s: &mut DesktopState| {
                    s.team_bar_stop_confirm = Some(item_id);
                },
            ));
        }
    }

    // Dismiss button for unresolved failure
    if item.unresolved_failure {
        let dismiss_at = item.dismiss_at;
        actions = actions.child(action_chip(
            format!("team-dismiss-{item_id}"),
            "Dismiss",
            t.muted,
            Color::TRANSPARENT,
            t.hair,
            t.card_raised,
            t,
            k,
            move |s: &mut DesktopState| {
                s.send_command(BackendCommand::DismissSubagent {
                    conv_id: item_id,
                    at: dismiss_at,
                });
            },
        ));
    }

    // Subtle Open action with vector arrow
    actions = actions.child(icon_action_chip(
        format!("team-open-btn-{item_id}"),
        None,
        "Open",
        Some(&icons::ARROW_UP_RIGHT),
        t.muted,
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        t.well,
        t,
        k,
        move |s: &mut DesktopState| match kind {
            TeamKind::Subagent => s.open_subagent(item_id),
            TeamKind::LinkedWorker => s.switch_to_session(item_id),
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(title_click)
        .child(actions);

    let mut item_col = col()
        .key(format!("team-row-{item_id}"))
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(9.0)
        .gap(3.5)
        .hover_fill(t.card_raised)
        .child(line_one);

    // Line 2: indented 22px cleanly under the title
    if !item.snippet.is_empty() {
        let snippet_color = if item.state == WorkState::Failed {
            t.err
        } else if item.state == WorkState::Waiting {
            t.warn
        } else {
            t.muted
        };
        item_col = item_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| match kind {
                    TeamKind::Subagent => s.open_subagent(item_id),
                    TeamKind::LinkedWorker => s.switch_to_session(item_id),
                })
                .child(
                    text(&item.snippet)
                        .font(TextStyle::new(12.0, 420.0).lh(16.0))
                        .color(snippet_color)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    item_col
}

// ===========================================================================
// 2. Full-Pane Workspace Boards (Subagents / Running / Family)
// ===========================================================================

/// Renders the active full-pane workspace board inside `main_pane`.
pub fn render_workspace_board(s: &DesktopState, board: &WorkspaceBoard, k: &Kit) -> El {
    match board {
        WorkspaceBoard::Subagents => render_subagents_board(s, k),
        WorkspaceBoard::Running => render_running_board(s, k),
        WorkspaceBoard::Family {
            root_id,
            filter,
            page,
        } => render_family_board(s, *root_id, filter, *page, k),
    }
}

// ---------------------------------------------------------------------------
// 2A. Subagents Board
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct BoardAgent {
    conv_id: ConversationId,
    parent_id: ConversationId,
    parent_title: String,
    parent_folder: String,
    name: String,
    state: WorkState,
    runs_on: Option<SubagentRunsOn>,
    asked: Option<String>,
    error: Option<String>,
    unresolved_failure: bool,
    dismiss_at: u64,
    timestamp: u64,
    approval_id: Option<String>,
    approval_label: Option<String>,
}

impl BoardAgent {
    fn model_label(&self) -> Option<(String, Option<String>, bool)> {
        self.runs_on.as_ref().and_then(|ro| {
            if ro.name.trim().is_empty() {
                None
            } else {
                Some((ro.name.clone(), ro.thinking.clone(), ro.other))
            }
        })
    }
}

fn collect_subagents_board_items(s: &DesktopState) -> Vec<BoardAgent> {
    let family = FamilyIndex::build(&s.app.sessions);
    let mut out: Vec<BoardAgent> = Vec::new();
    let mut seen: HashSet<ConversationId> = HashSet::new();

    let resolve_parent =
        |raw_parent: ConversationId, sub_id: ConversationId| -> (ConversationId, String, String) {
            let pid = if raw_parent != 0 && raw_parent != sub_id {
                raw_parent
            } else {
                family.parent_of(sub_id).unwrap_or(raw_parent)
            };
            if let Some(sess) = s.app.session_by_id(pid) {
                (
                    pid,
                    sess.display_title().to_string(),
                    sess.folder_basename().to_string(),
                )
            } else if let Some(room) = s.app.rooms.get(&pid) {
                let folder = room
                    .header
                    .cwd
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .to_string();
                (pid, room.display_title().to_string(), folder)
            } else {
                (pid, format!("Session #{pid}"), String::new())
            }
        };

    let push_entry = |entry: &SubagentBoardEntry,
                      out: &mut Vec<BoardAgent>,
                      seen: &mut HashSet<ConversationId>| {
        let sub_id = if entry.conversation_id != 0 {
            entry.conversation_id
        } else {
            entry.id
        };
        if !seen.insert(sub_id) {
            return;
        }
        let (parent_id, parent_title, parent_folder) = resolve_parent(entry.id, sub_id);
        let approval_hit = lookup_approval_id(s, s.app.rooms.get(&parent_id), sub_id);
        let approval_label = approval_hit.as_ref().map(|(_, l)| l.clone()).or_else(|| {
            entry.approval.as_ref().map(|ab| {
                if !ab.subject.trim().is_empty() {
                    format!("{} · {}", ab.tool, ab.subject)
                } else {
                    ab.tool.clone()
                }
            })
        });
        let ts = entry.answered_at.or(entry.asked_at).unwrap_or(0);
        out.push(BoardAgent {
            conv_id: sub_id,
            parent_id,
            parent_title,
            parent_folder,
            name: if entry.name.trim().is_empty() {
                format!("agent-{sub_id}")
            } else {
                entry.name.clone()
            },
            state: WorkState::from_str_state(entry.derived_state()),
            runs_on: entry.runs_on.clone(),
            asked: entry.asked.clone(),
            error: entry.error.clone(),
            unresolved_failure: entry.is_unresolved_failure(),
            dismiss_at: ts,
            timestamp: ts,
            approval_id: approval_hit.map(|(id, _)| id),
            approval_label,
        });
    };

    for entry in &s.app.subagents_board {
        push_entry(entry, &mut out, &mut seen);
    }

    // Also include any loaded room.subagents not yet in s.app.subagents_board
    for (&pid, room) in &s.app.rooms {
        for sub in &room.subagents {
            if !seen.insert(sub.conversation_id) {
                continue;
            }
            let (parent_id, parent_title, parent_folder) = resolve_parent(pid, sub.conversation_id);
            let approval_hit = lookup_approval_id(s, Some(room), sub.conversation_id);
            let approval_label = approval_hit.as_ref().map(|(_, l)| l.clone()).or_else(|| {
                sub.approval.as_ref().map(|ab| {
                    if !ab.subject.trim().is_empty() {
                        format!("{} · {}", ab.tool, ab.subject)
                    } else {
                        ab.tool.clone()
                    }
                })
            });
            let ts = sub.answered_at.or(sub.asked_at).unwrap_or(0);
            out.push(BoardAgent {
                conv_id: sub.conversation_id,
                parent_id,
                parent_title,
                parent_folder,
                name: if sub.name.trim().is_empty() {
                    format!("agent-{}", sub.conversation_id)
                } else {
                    sub.name.clone()
                },
                state: WorkState::from_str_state(sub.derived_state()),
                runs_on: sub.runs_on.clone(),
                asked: sub.asked.clone().or_else(|| sub.task.clone()),
                error: sub.error.clone(),
                unresolved_failure: sub.is_unresolved_failure(),
                dismiss_at: ts,
                timestamp: ts,
                approval_id: approval_hit.map(|(id, _)| id),
                approval_label,
            });
        }
    }

    // Sort active/attention states first, then newest first within each state
    out.sort_by(|a, b| {
        a.state
            .cmp(&b.state)
            .then_with(|| b.timestamp.cmp(&a.timestamp))
            .then_with(|| a.parent_title.cmp(&b.parent_title))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

fn render_subagents_board(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let all_agents = collect_subagents_board_items(s);

    let mut c_waiting = 0usize;
    let mut c_failed = 0usize;
    let mut c_working = 0usize;
    let mut c_queued = 0usize;
    let mut c_stopped = 0usize;
    let mut c_done = 0usize;
    let mut unique_parents: HashSet<ConversationId> = HashSet::new();

    for ag in &all_agents {
        unique_parents.insert(ag.parent_id);
        match ag.state {
            WorkState::Waiting => c_waiting += 1,
            WorkState::Working => c_working += 1,
            WorkState::Queued => c_queued += 1,
            WorkState::Failed => c_failed += 1,
            WorkState::Stopped => c_stopped += 1,
            WorkState::Done => c_done += 1,
        }
    }

    let filter = s.subagents_board_filter.as_str();
    let needle = s.subagents_board_search.trim().to_ascii_lowercase();

    let filtered_agents: Vec<&BoardAgent> = all_agents
        .iter()
        .filter(|ag| {
            let state_ok = match filter {
                "" | "all" => true,
                other => ag.state.label() == other,
            };
            if !state_ok {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            ag.name.to_ascii_lowercase().contains(&needle)
                || ag.parent_title.to_ascii_lowercase().contains(&needle)
                || ag
                    .asked
                    .as_deref()
                    .is_some_and(|q| q.to_ascii_lowercase().contains(&needle))
                || ag
                    .runs_on
                    .as_ref()
                    .is_some_and(|ro| ro.name.to_ascii_lowercase().contains(&needle))
                || ag
                    .error
                    .as_deref()
                    .is_some_and(|e| e.to_ascii_lowercase().contains(&needle))
        })
        .collect();

    // Header: Title, totals, Search input, Refresh, Close
    let fallback_edit = TextEdit::new(&s.subagents_board_search);
    let edit_ref = s
        .surface_text_edits
        .get(SUBAGENTS_SEARCH_KEY)
        .unwrap_or(&fallback_edit);
    let init_search = s.subagents_board_search.clone();
    let mut search_input = TextInput::new(edit_ref)
        .placeholder("Search agents, sessions, models…")
        .leading_icon(k.glyph.search)
        .width(Some(248.0))
        .height(28.0)
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(SUBAGENTS_SEARCH_KEY.to_string())
                .or_insert_with(|| TextEdit::new(&init_search))
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(ed) = st.surface_text_edits.get(SUBAGENTS_SEARCH_KEY) {
                st.subagents_board_search = ed.text.clone();
            }
        });
    if !s.subagents_board_search.is_empty() {
        search_input = search_input
            .clear_button()
            .on_action(|st: &mut DesktopState, _tx: &mut Tx| {
                st.subagents_board_search.clear();
                if let Some(ed) = st.surface_text_edits.get_mut(SUBAGENTS_SEARCH_KEY) {
                    ed.clear();
                }
            });
    }

    let header = row()
        .key("subagents-board-header")
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(
                    el().size(30.0, 30.0)
                        .center()
                        .radius(8.0)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(icons::svg(&icons::LAYERS, 15.0, t.brand)),
                )
                .child(
                    col()
                        .gap(1.0)
                        .child(
                            text("Subagents Board")
                                .font(TextStyle::new(14.5, 640.0).lh(18.0))
                                .color(t.text),
                        )
                        .child(
                            text(format!(
                                "{} agents across {} sessions",
                                all_agents.len(),
                                unique_parents.len()
                            ))
                            .font(k.ty.small)
                            .color(t.muted),
                        ),
                ),
        )
        .child(el().grow(1.0))
        .child(search_input.build(k).key("subagents-board-search-input"))
        .child(icon_action_chip(
            "subagents-board-refresh".to_string(),
            Some(&icons::RELOAD),
            "Refresh",
            None,
            t.text,
            t.card,
            t.hair,
            t.card_raised,
            &t,
            k,
            |s: &mut DesktopState| {
                s.send_command(BackendCommand::LoadSubagentsBoard);
            },
        ))
        .child(
            icon_action_chip(
                "subagents-board-close".to_string(),
                Some(&icons::CLOSE),
                "Close",
                None,
                t.muted,
                t.card,
                t.hair,
                t.card_raised,
                &t,
                k,
                |s: &mut DesktopState| {
                    s.close_workspace_board();
                },
            )
            .help("Close Subagents Board (Esc)"),
        );

    // Filter bar: proportional status bar + filter pills
    let total_f = all_agents.len().max(1) as f32;
    let mut prop_bar = row()
        .key("subagents-prop-bar")
        .w_full()
        .h(5.0)
        .radius(t.r_pill)
        .fill(t.well)
        .clip_rounded(t.r_pill);
    for (count, color) in [
        (c_waiting, t.warn),
        (c_failed, t.err),
        (c_working, t.brand),
        (c_queued, t.faint),
        (c_stopped, t.muted),
        (c_done, t.ok),
    ] {
        if count > 0 {
            prop_bar = prop_bar.child(el().grow(count as f32 / total_f).h_full().fill(color));
        }
    }

    let mut filter_defs: Vec<(&str, &str, usize, Color)> = vec![
        ("", "All", all_agents.len(), t.text),
        ("waiting", "Waiting", c_waiting, t.warn),
        ("failed", "Failed", c_failed, t.err),
        ("working", "Working", c_working, t.brand),
    ];
    if c_queued > 0 {
        filter_defs.push(("queued", "Queued", c_queued, t.muted));
    }
    filter_defs.push(("stopped", "Stopped", c_stopped, t.muted));
    filter_defs.push(("done", "Done", c_done, t.ok));

    let mut pills = row().gap(6.0).items_center();
    for (val, label, count, accent) in filter_defs {
        let active = filter == val || (val.is_empty() && filter == "all");
        let val_owned = val.to_string();
        pills = pills.child(
            row()
                .key(format!("sub-filter-{label}"))
                .h(26.0)
                .px(10.0)
                .gap(5.5)
                .items_center()
                .radius(t.r_pill)
                .fill(if active { t.card_raised } else { t.card })
                .border(1.0, if active { accent.alpha(0.55) } else { t.hair })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.subagents_board_filter = val_owned.clone();
                })
                .child(
                    text(label)
                        .font(if active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if active { accent } else { t.muted }),
                )
                .child(
                    text(count.to_string())
                        .font(TextStyle::new(10.0, 560.0).mono().lh(12.0))
                        .color(if active { t.text } else { t.faint }),
                ),
        );
    }

    let filter_bar = col()
        .key("subagents-filter-bar")
        .w_full()
        .px(20.0)
        .py(12.0)
        .gap(9.0)
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(prop_bar)
        .child(pills);

    // Group filtered agents by parent_id
    struct ParentGroup<'a> {
        parent_id: ConversationId,
        parent_title: String,
        parent_folder: String,
        agents: Vec<&'a BoardAgent>,
        waiting: usize,
        failed: usize,
        working: usize,
    }
    let mut group_map: HashMap<ConversationId, ParentGroup<'_>> = HashMap::new();
    for ag in &filtered_agents {
        let entry = group_map
            .entry(ag.parent_id)
            .or_insert_with(|| ParentGroup {
                parent_id: ag.parent_id,
                parent_title: ag.parent_title.clone(),
                parent_folder: ag.parent_folder.clone(),
                agents: Vec::new(),
                waiting: 0,
                failed: 0,
                working: 0,
            });
        match ag.state {
            WorkState::Waiting => entry.waiting += 1,
            WorkState::Failed => entry.failed += 1,
            WorkState::Working => entry.working += 1,
            _ => {}
        }
        entry.agents.push(*ag);
    }
    let mut groups: Vec<ParentGroup<'_>> = group_map.into_values().collect();
    groups.sort_by(|a, b| {
        let a_att = a.waiting + a.failed;
        let b_att = b.waiting + b.failed;
        b_att
            .cmp(&a_att)
            .then_with(|| b.working.cmp(&a.working))
            .then_with(|| b.agents.len().cmp(&a.agents.len()))
            .then_with(|| a.parent_title.cmp(&b.parent_title))
    });

    // Left scrollable matrix column
    let mut matrix_col = col()
        .key("subagents-matrix-scroll")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(14.0);

    if groups.is_empty() {
        matrix_col = matrix_col.child(
            col()
                .w_full()
                .padding(28.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::LAYERS, 22.0, t.faint))
                .child(
                    text(if all_agents.is_empty() {
                        "No subagents reported across this workspace"
                    } else {
                        "No subagents match the current filter"
                    })
                    .font(k.ty.ui_medium)
                    .color(t.muted),
                )
                .child(
                    text("Spawned subagents appear here live as parent sessions delegate tasks.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for group in &groups {
            let pid = group.parent_id;
            let cells_key = format!("cells:{pid}");
            let tiles_key = format!("tiles:{pid}");
            let cells_expanded = is_board_expanded(s, &cells_key);
            let tiles_expanded = is_board_expanded(s, &tiles_key);

            let mut card = col()
                .key(format!("sub-group-{pid}"))
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .gap(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(
                    1.0,
                    if group.waiting > 0 {
                        t.warn.alpha(0.40)
                    } else if group.failed > 0 {
                        t.err.alpha(0.38)
                    } else {
                        t.hair
                    },
                );

            // Group header row
            let mut gh = row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(
                    row()
                        .key(format!("sub-group-title-{pid}"))
                        .shrink()
                        .min_w(0.0)
                        .px(5.0)
                        .py(2.0)
                        .gap(5.0)
                        .items_center()
                        .radius(t.r_row)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut DesktopState| {
                            s.switch_to_session(pid);
                        })
                        .child(
                            text(&group.parent_title)
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.muted)),
                );

            if !group.parent_folder.is_empty() {
                gh = gh.child(
                    text(&group.parent_folder)
                        .font(k.ty.small)
                        .color(t.faint)
                        .truncate(),
                );
            }

            gh = gh.child(el().grow(1.0));
            if group.waiting > 0 {
                gh = gh.child(small_pill(
                    format!("{} waiting", group.waiting),
                    t.warn,
                    t.warn_soft,
                    t.warn.alpha(0.40),
                    &t,
                ));
            }
            if group.failed > 0 {
                gh = gh.child(small_pill(
                    format!("{} failed", group.failed),
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.40),
                    &t,
                ));
            }
            if group.working > 0 {
                gh = gh.child(small_pill(
                    format!("{} working", group.working),
                    t.brand,
                    t.brand_soft,
                    t.brand.alpha(0.40),
                    &t,
                ));
            }
            gh = gh.child(
                text(format!("{} total", group.agents.len()))
                    .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                    .color(t.muted),
            );
            card = card.child(gh);

            // Interactive colored cell matrix capped at newest 32 cells (+ "+N older" pill)
            let visible_cells_count = if cells_expanded {
                group.agents.len()
            } else {
                group.agents.len().min(SUBAGENTS_CELL_LIMIT)
            };
            let hidden_cells = group.agents.len().saturating_sub(visible_cells_count);

            let mut grid = col().w_full().gap(5.0);
            let visible_cells = &group.agents[..visible_cells_count];
            for chunk in visible_cells.chunks(16) {
                let mut cell_row = row().gap(5.0).items_center();
                for ag in chunk {
                    let cid = ag.conv_id;
                    let selected = s.subagents_board_selected == Some(cid);
                    let (fg, bg) = ag.state.colors(&t);
                    cell_row = cell_row.child(
                        el().key(format!("sub-cell-{cid}"))
                            .size(26.0, 26.0)
                            .center()
                            .radius(t.r_row)
                            .fill(bg)
                            .border(
                                if selected { 2.0 } else { 1.0 },
                                if selected {
                                    t.focus_ring
                                } else {
                                    fg.alpha(0.42)
                                },
                            )
                            .hover_fill(fg.alpha(0.24))
                            .cursor(Cursor::Pointer)
                            .help(format!("{} · {}", ag.name, ag.state.label()))
                            .on_press(move |s: &mut DesktopState| {
                                s.subagents_board_selected = Some(cid);
                            })
                            .child(work_state_icon(ag.state, 12.5, &t)),
                    );
                }
                grid = grid.child(cell_row);
            }

            if hidden_cells > 0 || (cells_expanded && group.agents.len() > SUBAGENTS_CELL_LIMIT) {
                let toggle_key = cells_key.clone();
                let pill_label = if hidden_cells > 0 {
                    format!("+{hidden_cells} older")
                } else {
                    "Show newest 32".to_string()
                };
                grid = grid.child(
                    row().pt(2.0).child(
                        el().key(format!("sub-cells-toggle-{pid}"))
                            .h(22.0)
                            .px(9.0)
                            .center()
                            .radius(t.r_pill)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| {
                                toggle_board_expanded(s, toggle_key.clone());
                            })
                            .child(
                                text(pill_label)
                                    .font(TextStyle::new(10.5, 560.0).mono().lh(13.0))
                                    .color(t.muted),
                            ),
                    ),
                );
            }
            card = card.child(grid);

            // Expanded tiles: prioritize Waiting/Failed/Working/Queued/Selected, capped at 6
            let mut prioritized: Vec<&BoardAgent> = Vec::with_capacity(group.agents.len());
            let mut rest: Vec<&BoardAgent> = Vec::new();
            for &ag in &group.agents {
                let is_priority = matches!(
                    ag.state,
                    WorkState::Waiting | WorkState::Failed | WorkState::Working | WorkState::Queued
                ) || s.subagents_board_selected == Some(ag.conv_id);
                if is_priority {
                    prioritized.push(ag);
                } else {
                    rest.push(ag);
                }
            }
            prioritized.extend(rest);

            let tile_limit = if tiles_expanded {
                prioritized.len()
            } else {
                prioritized.len().min(SUBAGENTS_TILE_LIMIT)
            };
            let hidden_tiles = prioritized.len().saturating_sub(tile_limit);

            if tile_limit > 0 {
                let mut tiles_col = col().w_full().min_w(0.0).gap(6.0);
                for ag in &prioritized[..tile_limit] {
                    let cid = ag.conv_id;
                    let selected = s.subagents_board_selected == Some(cid);
                    let snippet = ag
                        .error
                        .as_deref()
                        .or(ag.approval_label.as_deref())
                        .or(ag.asked.as_deref())
                        .map(strip_markdown_preview)
                        .unwrap_or_default();

                    let mut tile_top = row()
                        .w_full()
                        .min_w(0.0)
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(18.0, 18.0)
                                .center()
                                .child(work_state_icon(ag.state, 13.5, &t)),
                        )
                        .child(
                            text(&ag.name)
                                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                                .color(t.text)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        );

                    if let Some((mname, _, other)) = ag.model_label() {
                        tile_top = tile_top.child(model_badge(mname, other, &t));
                    }

                    tile_top = tile_top.child(el().grow(1.0)).child(icon_action_chip(
                        format!("sub-tile-open-{cid}"),
                        None,
                        "Open",
                        Some(&icons::ARROW_UP_RIGHT),
                        t.link,
                        t.card,
                        t.hair,
                        t.card_raised,
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.open_subagent(cid);
                        },
                    ));

                    let mut tile = col()
                        .key(format!("sub-tile-{cid}"))
                        .w_full()
                        .min_w(0.0)
                        .px(11.0)
                        .py(8.0)
                        .gap(4.0)
                        .radius(t.r_row)
                        .fill(if selected { t.card_raised } else { t.well })
                        .border(
                            1.0,
                            if selected {
                                t.focus_ring
                            } else {
                                t.hair
                            },
                        )
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut DesktopState| {
                            s.subagents_board_selected = Some(cid);
                        })
                        .child(tile_top);

                    if !snippet.is_empty() {
                        tile = tile.child(
                            col().w_full().min_w(0.0).pl(25.0).child(
                                text(snippet)
                                    .font(k.ty.small)
                                    .color(if ag.state == WorkState::Failed {
                                        t.err
                                    } else if ag.state == WorkState::Waiting {
                                        t.warn
                                    } else {
                                        t.muted
                                    })
                                    .truncate()
                                    .shrink()
                                    .min_w(0.0),
                            ),
                        );
                    }
                    tiles_col = tiles_col.child(tile);
                }

                if hidden_tiles > 0
                    || (tiles_expanded && prioritized.len() > SUBAGENTS_TILE_LIMIT)
                {
                    let toggle_key = tiles_key.clone();
                    let btn_label = if hidden_tiles > 0 {
                        format!("Show {hidden_tiles} more")
                    } else {
                        "Show fewer".to_string()
                    };
                    tiles_col = tiles_col.child(
                        row()
                            .key(format!("sub-tiles-toggle-{pid}"))
                            .w_full()
                            .h(28.0)
                            .px(10.0)
                            .gap(5.0)
                            .center()
                            .radius(t.r_row)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| {
                                toggle_board_expanded(s, toggle_key.clone());
                            })
                            .child(text(btn_label).font(k.ty.small_medium).color(t.muted))
                            .child(icons::svg(&icons::CHEVRON_DOWN, 12.5, t.muted)),
                    );
                }

                card = card.child(tiles_col);
            }

            matrix_col = matrix_col.child(card);
        }
    }

    // Right scrollable panel: Needs Attention queue + Selected Agent Detail
    let mut right_col = col()
        .key("subagents-detail-scroll")
        .w(340.0)
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(14.0)
        .fill(t.well)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.hair);

    // 1) Needs Attention Queue
    let attention_agents: Vec<&BoardAgent> = all_agents
        .iter()
        .filter(|ag| ag.state == WorkState::Waiting || ag.unresolved_failure)
        .collect();

    let mut att_section = col()
        .key("subagents-needs-attention")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(icons::svg(
                    &icons::ALERT,
                    13.0,
                    if attention_agents.is_empty() {
                        t.muted
                    } else {
                        t.warn
                    },
                ))
                .child(
                    text("NEEDS ATTENTION")
                        .font(TextStyle::new(10.5, 650.0).lh(13.0))
                        .color(if attention_agents.is_empty() {
                            t.muted
                        } else {
                            t.warn
                        }),
                )
                .child(small_pill(
                    attention_agents.len().to_string(),
                    if attention_agents.is_empty() {
                        t.muted
                    } else {
                        t.warn
                    },
                    if attention_agents.is_empty() {
                        t.card
                    } else {
                        t.warn_soft
                    },
                    t.hair,
                    &t,
                )),
        );

    if attention_agents.is_empty() {
        att_section = att_section.child(
            el().w_full()
                .px(12.0)
                .py(11.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("All subagents are clear.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for ag in attention_agents {
            let cid = ag.conv_id;
            let (fg, bg) = ag.state.colors(&t);
            let detail_txt = ag
                .approval_label
                .as_deref()
                .or(ag.error.as_deref())
                .or(ag.asked.as_deref())
                .map(strip_markdown_preview)
                .unwrap_or_default();

            let mut btns = row().gap(5.0).items_center();
            if let Some(aid) = &ag.approval_id {
                let aid_a = aid.clone();
                let aid_d = aid.clone();
                btns = btns
                    .child(action_chip(
                        format!("sub-att-allow-{cid}"),
                        "Allow",
                        t.ok,
                        t.ok_soft,
                        t.ok.alpha(0.45),
                        t.ok.alpha(0.22),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.send_command(BackendCommand::RespondApprovalWithValues {
                                id: aid_a.clone(),
                                allow: true,
                                values: None,
                            });
                        },
                    ))
                    .child(action_chip(
                        format!("sub-att-deny-{cid}"),
                        "Deny",
                        t.err,
                        t.err_soft,
                        t.err.alpha(0.45),
                        t.err.alpha(0.22),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.send_command(BackendCommand::RespondApprovalWithValues {
                                id: aid_d.clone(),
                                allow: false,
                                values: None,
                            });
                        },
                    ));
            }
            if ag.unresolved_failure {
                let at = ag.dismiss_at;
                btns = btns.child(action_chip(
                    format!("sub-att-dismiss-{cid}"),
                    "Dismiss",
                    t.muted,
                    t.well,
                    t.hair,
                    t.card_raised,
                    &t,
                    k,
                    move |s: &mut DesktopState| {
                        s.send_command(BackendCommand::DismissSubagent { conv_id: cid, at });
                    },
                ));
            }
            btns = btns.child(icon_action_chip(
                format!("sub-att-open-{cid}"),
                None,
                "Open",
                Some(&icons::ARROW_UP_RIGHT),
                t.link,
                t.well,
                t.hair,
                t.card_raised,
                &t,
                k,
                move |s: &mut DesktopState| {
                    s.open_subagent(cid);
                },
            ));

            let mut att_card = col()
                .key(format!("sub-att-card-{cid}"))
                .w_full()
                .min_w(0.0)
                .padding(11.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, fg.alpha(0.40))
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .child(work_state_icon(ag.state, 13.0, &t))
                        .child(
                            text(&ag.name)
                                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                                .color(t.text)
                                .truncate()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(small_pill(
                            ag.state.label().to_string(),
                            fg,
                            bg,
                            fg.alpha(0.35),
                            &t,
                        )),
                )
                .child(
                    text(&ag.parent_title)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                );

            if !detail_txt.is_empty() {
                att_card = att_card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(detail_txt).font(k.ty.small).color(fg).wrap()),
                );
            }

            att_card = att_card.child(btns);
            att_section = att_section.child(att_card);
        }
    }

    right_col = right_col.child(att_section);

    // 2) Selected Agent Detail card
    let selected_agent = s
        .subagents_board_selected
        .and_then(|sel| all_agents.iter().find(|ag| ag.conv_id == sel))
        .or_else(|| filtered_agents.first().copied());

    let mut detail_section = col()
        .key("subagents-selected-detail")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            text("SELECTED AGENT")
                .font(TextStyle::new(10.5, 650.0).lh(13.0))
                .color(t.muted),
        );

    if let Some(ag) = selected_agent {
        let cid = ag.conv_id;
        let pid = ag.parent_id;
        let (fg, bg) = ag.state.colors(&t);

        let mut dcard = col()
            .key(format!("sub-detail-card-{cid}"))
            .w_full()
            .min_w(0.0)
            .padding(14.0)
            .gap(10.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(7.0)
                    .items_center()
                    .child(work_state_icon(ag.state, 14.0, &t))
                    .child(
                        text(&ag.name)
                            .font(TextStyle::new(13.0, 620.0).lh(17.0))
                            .color(t.text)
                            .truncate()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    )
                    .child(small_pill(
                        ag.state.label().to_string(),
                        fg,
                        bg,
                        fg.alpha(0.40),
                        &t,
                    )),
            )
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text("Parent session").font(k.ty.small).color(t.faint))
                    .child(
                        row()
                            .key(format!("sub-detail-parent-{pid}"))
                            .w_full()
                            .min_w(0.0)
                            .px(8.0)
                            .py(4.0)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_row)
                            .fill(t.well)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| {
                                s.switch_to_session(pid);
                            })
                            .child(
                                text(&ag.parent_title)
                                    .font(k.ty.small_medium)
                                    .color(t.link)
                                    .truncate()
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0),
                            )
                            .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link)),
                    ),
            );

        if let Some((mname, thinking, other)) = ag.model_label() {
            let mut mlabel = mname;
            if let Some(th) = thinking.filter(|x| !x.is_empty()) {
                mlabel.push_str(&format!(" ({th})"));
            }
            dcard = dcard.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text("Model").font(k.ty.small).color(t.faint))
                    .child(model_badge(mlabel, other, &t)),
            );
        }

        if let Some(asked) = ag.asked.as_deref().filter(|x| !x.trim().is_empty()) {
            let clean_asked = strip_markdown_preview(asked);
            dcard = dcard.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(text("Prompt").font(k.ty.small).color(t.faint))
                    .child(
                        col()
                            .w_full()
                            .min_w(0.0)
                            .padding(9.0)
                            .radius(t.r_row)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .child(text(clean_asked).font(k.ty.small).color(t.body).wrap()),
                    ),
            );
        }

        if let Some(err) = ag.error.as_deref().filter(|x| !x.trim().is_empty()) {
            dcard = dcard.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(text("Error").font(k.ty.small_medium).color(t.err))
                    .child(
                        col()
                            .w_full()
                            .min_w(0.0)
                            .padding(9.0)
                            .radius(t.r_row)
                            .fill(t.err_soft)
                            .border(1.0, t.err.alpha(0.35))
                            .child(text(err).font(k.ty.small).color(t.err).wrap()),
                    ),
            );
        }

        let mut d_actions = row().w_full().gap(6.0).items_center().child(
            row()
                .key(format!("sub-detail-open-{cid}"))
                .grow(1.0)
                .h(28.0)
                .gap(5.0)
                .center()
                .radius(t.r_row)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.45))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.open_subagent(cid);
                })
                .child(
                    text("Open transcript")
                        .font(k.ty.small_medium)
                        .color(t.brand),
                )
                .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.5, t.brand)),
        );

        if matches!(
            ag.state,
            WorkState::Waiting | WorkState::Working | WorkState::Queued
        ) {
            d_actions = d_actions.child(action_chip(
                format!("sub-detail-stop-{cid}"),
                "Stop",
                t.err,
                t.err_soft,
                t.err.alpha(0.45),
                t.err.alpha(0.22),
                &t,
                k,
                move |s: &mut DesktopState| {
                    s.dispatch(AppAction::Abort(cid));
                },
            ));
        }

        if ag.unresolved_failure {
            let at = ag.dismiss_at;
            d_actions = d_actions.child(action_chip(
                format!("sub-detail-dismiss-{cid}"),
                "Dismiss",
                t.muted,
                t.well,
                t.hair,
                t.card_raised,
                &t,
                k,
                move |s: &mut DesktopState| {
                    s.send_command(BackendCommand::DismissSubagent { conv_id: cid, at });
                },
            ));
        }

        dcard = dcard.child(d_actions);
        detail_section = detail_section.child(dcard);
    } else {
        detail_section = detail_section.child(
            el().w_full()
                .padding(14.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("Click any cell in the matrix to inspect an agent.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    right_col = right_col.child(detail_section);

    let body = row()
        .key("subagents-board-body")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(matrix_col.scroll_bar(k))
        .child(right_col.scroll_bar(k));

    col()
        .key("workspace-board-subagents")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(filter_bar)
        .child(body)
}

// ---------------------------------------------------------------------------
// 2B. Running Board
// ---------------------------------------------------------------------------

fn render_lane_header(
    icon: &'static Icon,
    title: &str,
    count: usize,
    accent: Color,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icons::svg(icon, 14.0, accent))
        .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
        .child(small_pill(
            count.to_string(),
            accent,
            accent.alpha(0.14),
            accent.alpha(0.35),
            t,
        ))
}

fn render_running_board(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let now_ms = reference_now_ms(s, None);
    let win_hours = s.running_board_window_hours;
    let window_ms = (win_hours as u64).saturating_mul(3_600_000);

    // Header: Title, window selector (24h | 3d | 7d), Refresh, Close
    let mut win_seg = row()
        .padding(2.0)
        .gap(2.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);

    for (hours, label) in [(24u32, "24h"), (72u32, "3d"), (168u32, "7d")] {
        let active = win_hours == hours;
        win_seg = win_seg.child(
            el().key(format!("running-win-{label}"))
                .h(22.0)
                .px(8.0)
                .center()
                .radius(t.r_row)
                .fill(if active {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        t.hair_strong
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.running_board_window_hours = hours;
                })
                .child(
                    text(label)
                        .font(if active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if active { t.text } else { t.muted }),
                ),
        );
    }

    let header = row()
        .key("running-board-header")
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(
                    el().size(30.0, 30.0)
                        .center()
                        .radius(8.0)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(icons::svg(&icons::PULSE, 15.0, t.brand)),
                )
                .child(
                    col()
                        .gap(1.0)
                        .child(
                            text("Running Board")
                                .font(TextStyle::new(14.5, 640.0).lh(18.0))
                                .color(t.text),
                        )
                        .child(
                            text("Live sessions, approvals, background jobs, schedules & recent runs")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                ),
        )
        .child(el().grow(1.0))
        .child(win_seg)
        .child(icon_action_chip(
            "running-board-refresh".to_string(),
            Some(&icons::RELOAD),
            "Refresh",
            None,
            t.text,
            t.card,
            t.hair,
            t.card_raised,
            &t,
            k,
            |s: &mut DesktopState| {
                s.send_command(BackendCommand::LoadRunningBoard);
            },
        ))
        .child(
            icon_action_chip(
                "running-board-close".to_string(),
                Some(&icons::CLOSE),
                "Close",
                None,
                t.muted,
                t.card,
                t.hair,
                t.card_raised,
                &t,
                k,
                |s: &mut DesktopState| {
                    s.close_workspace_board();
                },
            )
            .help("Close Running Board (Esc)"),
        );

    // Collect lanes
    // Lane 1: Waiting for approval
    struct ApprovalRow {
        approval_id: String,
        conv_id: ConversationId,
        session_title: String,
        tool: String,
        subject: String,
    }
    let mut approval_rows: Vec<ApprovalRow> = Vec::new();
    let mut seen_approvals: HashSet<String> = HashSet::new();
    for sess in &s.app.sessions {
        if sess.is_archived() {
            continue;
        }
        if let Some(a) = &sess.approval
            && seen_approvals.insert(a.id.clone())
        {
            approval_rows.push(ApprovalRow {
                approval_id: a.id.clone(),
                conv_id: sess.id,
                session_title: sess.display_title().to_string(),
                tool: a.tool.clone(),
                subject: if !a.subject.trim().is_empty() {
                    a.subject.clone()
                } else {
                    a.reason.clone()
                },
            });
        }
    }
    for (&cid, room) in &s.app.rooms {
        for a in &room.approvals {
            if seen_approvals.insert(a.id.clone()) {
                let target_cid = a.conversation_id.unwrap_or(cid);
                let title = s
                    .app
                    .session_by_id(target_cid)
                    .map(|x| x.display_title().to_string())
                    .unwrap_or_else(|| room.display_title().to_string());
                approval_rows.push(ApprovalRow {
                    approval_id: a.id.clone(),
                    conv_id: target_cid,
                    session_title: title,
                    tool: a.tool.clone(),
                    subject: if !a.subject.trim().is_empty() {
                        a.subject.clone()
                    } else {
                        a.reason.clone()
                    },
                });
            }
        }
    }

    // Lane 2: Working now
    struct WorkingRow {
        id: ConversationId,
        title: String,
        folder: String,
        model: Option<String>,
        step: String,
        spent: f64,
    }
    let mut working_rows: Vec<WorkingRow> = Vec::new();
    let mut seen_working: HashSet<ConversationId> = HashSet::new();
    if let Some(rb) = &s.app.running_board {
        for rs in &rb.sessions {
            if rs.busy && seen_working.insert(rs.id) {
                let folder = rs
                    .cwd
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or(&rs.cwd)
                    .to_string();
                let step = rs
                    .tasks
                    .first()
                    .map(|tk| tk.label.clone())
                    .or_else(|| {
                        s.app
                            .session_by_id(rs.id)
                            .and_then(|x| x.step.as_ref())
                            .map(|st| st.text.clone())
                    })
                    .unwrap_or_default();
                working_rows.push(WorkingRow {
                    id: rs.id,
                    title: if rs.title.trim().is_empty() {
                        format!("Session #{}", rs.id)
                    } else {
                        rs.title.clone()
                    },
                    folder,
                    model: rs.model.clone(),
                    step,
                    spent: rs.spent,
                });
            }
        }
    }
    for sess in &s.app.sessions {
        if !sess.is_archived() && at_work(sess) && seen_working.insert(sess.id) {
            working_rows.push(WorkingRow {
                id: sess.id,
                title: sess.display_title().to_string(),
                folder: sess.folder_basename().to_string(),
                model: sess.model.clone(),
                step: sess
                    .step
                    .as_ref()
                    .map(|st| st.text.clone())
                    .unwrap_or_default(),
                spent: sess.spend.unwrap_or(0.0),
            });
        }
    }

    // Lane 3: Background jobs
    struct BgJobRow {
        conv_id: ConversationId,
        task_id: u64,
        session_title: String,
        label: String,
        status: String,
    }
    let mut bg_rows: Vec<BgJobRow> = Vec::new();
    let mut seen_bg: HashSet<(ConversationId, u64)> = HashSet::new();
    if let Some(rb) = &s.app.running_board {
        for rs in &rb.sessions {
            for task in &rs.tasks {
                if seen_bg.insert((rs.id, task.id)) {
                    bg_rows.push(BgJobRow {
                        conv_id: rs.id,
                        task_id: task.id,
                        session_title: if rs.title.trim().is_empty() {
                            format!("Session #{}", rs.id)
                        } else {
                            rs.title.clone()
                        },
                        label: if task.label.trim().is_empty() {
                            task.kind.clone()
                        } else {
                            task.label.clone()
                        },
                        status: if task.status.is_empty() {
                            "running".into()
                        } else {
                            task.status.clone()
                        },
                    });
                }
            }
        }
    }
    for (&cid, room) in &s.app.rooms {
        for task in &room.background {
            let is_running = task.status.eq_ignore_ascii_case("running") || task.queued;
            if is_running && seen_bg.insert((cid, task.task_id)) {
                bg_rows.push(BgJobRow {
                    conv_id: cid,
                    task_id: task.task_id,
                    session_title: room.display_title().to_string(),
                    label: task.command.clone(),
                    status: task.status.clone(),
                });
            }
        }
    }

    // Lane 4: Upcoming schedules
    struct SchedRow {
        conv_id: ConversationId,
        sched_id: String,
        session_title: String,
        text: String,
        next: u64,
        repeat: Option<String>,
        paused: bool,
    }
    let mut sched_rows: Vec<SchedRow> = Vec::new();
    let mut seen_sched: HashSet<String> = HashSet::new();
    if let Some(rb) = &s.app.running_board {
        for sv in &rb.schedules {
            let sched_id = sv
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if sched_id.is_empty() || !seen_sched.insert(sched_id.clone()) {
                continue;
            }
            let conv_id = sv
                .get("conversationId")
                .or_else(|| sv.get("session"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let session_title = sv
                .get("title")
                .or_else(|| sv.get("sessionTitle"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or_else(|| {
                    s.app
                        .session_by_id(conv_id)
                        .map(|x| x.display_title().to_string())
                })
                .unwrap_or_else(|| format!("Session #{conv_id}"));
            let text_str = sv
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("Scheduled prompt")
                .to_string();
            let next = sv.get("next").and_then(|v| v.as_u64()).unwrap_or(0);
            let repeat = sv
                .get("repeat")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let paused = sv.get("paused").is_some_and(|v| !v.is_null() && v != false);
            sched_rows.push(SchedRow {
                conv_id,
                sched_id,
                session_title,
                text: text_str,
                next,
                repeat,
                paused,
            });
        }
    }
    for (&cid, room) in &s.app.rooms {
        for sc in &room.schedules {
            if seen_sched.insert(sc.id.clone()) {
                let paused = sc
                    .paused
                    .as_ref()
                    .is_some_and(|v| !v.is_null() && v != false);
                sched_rows.push(SchedRow {
                    conv_id: cid,
                    sched_id: sc.id.clone(),
                    session_title: room.display_title().to_string(),
                    text: sc.text.clone(),
                    next: sc.next,
                    repeat: sc.repeat.clone(),
                    paused,
                });
            }
        }
    }
    sched_rows.sort_by_key(|x| x.next);

    // Lane 5: Recent runs within window_ms
    let cutoff = now_ms.saturating_sub(window_ms);
    let mut recent_runs: Vec<&SessionListItem> = s
        .app
        .sessions
        .iter()
        .filter(|x| !x.is_archived())
        .filter(|x| {
            let ts = x.ended_at.unwrap_or(x.updated_at);
            cutoff == 0 || ts >= cutoff
        })
        .collect();
    recent_runs.sort_by(|a, b| {
        let ta = a.ended_at.unwrap_or(a.updated_at);
        let tb = b.ended_at.unwrap_or(b.updated_at);
        tb.cmp(&ta).then_with(|| b.id.cmp(&a.id))
    });
    recent_runs.truncate(50);

    // Scrollable body
    let mut body = col()
        .key("running-board-scroll")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(16.0);

    // Render Waiting for approval lane (if non-empty, place at top for urgency)
    if !approval_rows.is_empty() {
        let mut lane = col()
            .key("running-lane-approvals")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(render_lane_header(
                &icons::ALERT,
                "Waiting for approval",
                approval_rows.len(),
                t.warn,
                &t,
                k,
            ));

        for ar in approval_rows {
            let aid_a = ar.approval_id.clone();
            let aid_d = ar.approval_id.clone();
            let cid = ar.conv_id;
            lane = lane.child(
                row()
                    .key(format!("running-appr-{}", ar.approval_id))
                    .w_full()
                    .min_w(0.0)
                    .px(14.0)
                    .py(10.0)
                    .gap(10.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.42))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                            .child(
                                text(&ar.session_title)
                                    .font(k.ty.ui_medium)
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(
                                text(format!("{} · {}", ar.tool, ar.subject))
                                    .font(TextStyle::new(11.5, 500.0).mono().lh(15.0))
                                    .color(t.warn)
                                    .truncate(),
                            ),
                    )
                    .child(action_chip(
                        format!("running-appr-allow-{}", ar.approval_id),
                        "Allow",
                        t.ok,
                        t.ok_soft,
                        t.ok.alpha(0.45),
                        t.ok.alpha(0.24),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.send_command(BackendCommand::RespondApprovalWithValues {
                                id: aid_a.clone(),
                                allow: true,
                                values: None,
                            });
                        },
                    ))
                    .child(action_chip(
                        format!("running-appr-deny-{}", ar.approval_id),
                        "Deny",
                        t.err,
                        t.err_soft,
                        t.err.alpha(0.45),
                        t.err.alpha(0.24),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.send_command(BackendCommand::RespondApprovalWithValues {
                                id: aid_d.clone(),
                                allow: false,
                                values: None,
                            });
                        },
                    )),
            );
        }
        body = body.child(lane);
    }

    // Render Working Now lane
    let mut working_lane = col()
        .key("running-lane-working")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(render_lane_header(
            &icons::PULSE,
            "Working now",
            working_rows.len(),
            t.brand,
            &t,
            k,
        ));

    if working_rows.is_empty() {
        working_lane = working_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No sessions are actively generating right now.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for wr in working_rows {
            let cid = wr.id;
            let mut meta_parts = Vec::new();
            if !wr.folder.is_empty() {
                meta_parts.push(wr.folder.clone());
            }
            if let Some(m) = wr.model.as_deref().filter(|x| !x.is_empty()) {
                meta_parts.push(m.to_string());
            }
            if wr.spent >= 0.01 {
                meta_parts.push(format!("${:.2}", wr.spent));
            }

            let mut info_col = col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                .child(text(&wr.title).font(k.ty.ui_medium).color(t.text).truncate())
                .child(
                    text(meta_parts.join(" · "))
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                );
            if !wr.step.is_empty() {
                info_col = info_col.child(
                    text(strip_markdown_preview(&wr.step))
                        .font(TextStyle::new(11.0, 480.0).mono().lh(14.0))
                        .color(t.faint)
                        .truncate(),
                );
            }

            working_lane = working_lane.child(
                row()
                    .key(format!("running-working-{cid}"))
                    .w_full()
                    .min_w(0.0)
                    .px(14.0)
                    .py(10.0)
                    .gap(10.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.brand.alpha(0.32))
                    .hover_fill(t.card_raised)
                    .child(work_state_icon(WorkState::Working, 14.0, &t))
                    .child(info_col)
                    .child(action_chip(
                        format!("running-stop-{cid}"),
                        "Stop",
                        t.err,
                        t.err_soft,
                        t.err.alpha(0.40),
                        t.err.alpha(0.22),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.dispatch(AppAction::Abort(cid));
                        },
                    ))
                    .child(icon_action_chip(
                        format!("running-open-{cid}"),
                        None,
                        "Open",
                        Some(&icons::ARROW_UP_RIGHT),
                        t.link,
                        t.well,
                        t.hair,
                        t.card_raised,
                        &t,
                        k,
                        move |s: &mut DesktopState| s.switch_to_session(cid),
                    )),
            );
        }
    }
    body = body.child(working_lane);

    // Render Background Jobs lane
    let mut bg_lane = col()
        .key("running-lane-bg")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(render_lane_header(
            &icons::TERMINAL,
            "Background jobs",
            bg_rows.len(),
            t.link,
            &t,
            k,
        ));

    if bg_rows.is_empty() {
        bg_lane = bg_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No active background commands.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for bg in bg_rows {
            let cid = bg.conv_id;
            let tid = bg.task_id;
            bg_lane = bg_lane.child(
                row()
                    .key(format!("running-bg-{cid}-{tid}"))
                    .w_full()
                    .min_w(0.0)
                    .px(14.0)
                    .py(9.0)
                    .gap(10.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .hover_fill(t.card_raised)
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                            .child(
                                text(strip_markdown_preview(&bg.label))
                                    .font(TextStyle::new(12.0, 520.0).mono().lh(15.0))
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(
                                text(&bg.session_title)
                                    .font(k.ty.small)
                                    .color(t.muted)
                                    .truncate(),
                            ),
                    )
                    .child(small_pill(
                        bg.status,
                        t.link,
                        t.link.alpha(0.14),
                        t.link.alpha(0.35),
                        &t,
                    ))
                    .child(action_chip(
                        format!("running-bg-stop-{cid}-{tid}"),
                        "Stop",
                        t.err,
                        t.err_soft,
                        t.err.alpha(0.40),
                        t.err.alpha(0.22),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.dispatch(AppAction::StopBackground {
                                id: cid,
                                task_id: tid,
                            });
                        },
                    )),
            );
        }
    }
    body = body.child(bg_lane);

    // Render Upcoming Schedules lane
    let mut sched_lane = col()
        .key("running-lane-schedules")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(render_lane_header(
            &icons::CLOCK,
            "Upcoming schedules",
            sched_rows.len(),
            t.spark,
            &t,
            k,
        ));

    if sched_rows.is_empty() {
        sched_lane = sched_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No upcoming scheduled runs.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for sc in sched_rows {
            let cid = sc.conv_id;
            let sid_pause = sc.sched_id.clone();
            let sid_cancel = sc.sched_id.clone();
            let next_paused = !sc.paused;
            let when_txt = if sc.paused {
                "paused".to_string()
            } else {
                format_future_delta(sc.next, now_ms)
            };

            let mut sub_txt = sc.session_title.clone();
            if let Some(rep) = sc.repeat.as_deref().filter(|x| !x.is_empty()) {
                sub_txt.push_str(&format!(" · {rep}"));
            }

            sched_lane = sched_lane.child(
                row()
                    .key(format!("running-sched-{}", sc.sched_id))
                    .w_full()
                    .min_w(0.0)
                    .px(14.0)
                    .py(9.0)
                    .gap(10.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .hover_fill(t.card_raised)
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| {
                                if cid != 0 {
                                    s.switch_to_session(cid);
                                }
                            })
                            .child(
                                text(strip_markdown_preview(&sc.text))
                                    .font(k.ty.ui)
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(text(sub_txt).font(k.ty.small).color(t.muted).truncate()),
                    )
                    .child(small_pill(
                        when_txt,
                        if sc.paused { t.muted } else { t.spark },
                        if sc.paused {
                            t.well
                        } else {
                            t.spark.alpha(0.14)
                        },
                        if sc.paused {
                            t.hair
                        } else {
                            t.spark.alpha(0.35)
                        },
                        &t,
                    ))
                    .child(action_chip(
                        format!("running-sched-pause-{}", sc.sched_id),
                        if sc.paused { "Resume" } else { "Pause" },
                        t.muted,
                        t.well,
                        t.hair,
                        t.card_raised,
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            if cid != 0 {
                                s.dispatch(AppAction::PauseSchedule {
                                    id: cid,
                                    schedule_id: sid_pause.clone(),
                                    paused: next_paused,
                                });
                            }
                        },
                    ))
                    .child(action_chip(
                        format!("running-sched-cancel-{}", sc.sched_id),
                        "Cancel",
                        t.err,
                        t.well,
                        t.hair,
                        t.err_soft,
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            if cid != 0 {
                                s.dispatch(AppAction::CancelSchedule {
                                    id: cid,
                                    schedule_id: sid_cancel.clone(),
                                });
                            }
                        },
                    )),
            );
        }
    }
    body = body.child(sched_lane);

    // Render Recent Runs timeline lane
    let mut recent_lane = col()
        .key("running-lane-recent")
        .w_full()
        .min_w(0.0)
        .gap(7.0)
        .child(render_lane_header(
            &icons::CHECK,
            &format!("Recent runs ({}h)", win_hours),
            recent_runs.len(),
            t.ok,
            &t,
            k,
        ));

    if recent_runs.is_empty() {
        recent_lane = recent_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No runs recorded in this time window.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for sess in recent_runs {
            let cid = sess.id;
            let ts = sess.ended_at.unwrap_or(sess.updated_at);
            let age = if now_ms > 0 && ts > 0 {
                relative_age(ts, now_ms)
            } else {
                String::new()
            };
            let state = if sess.approval.is_some() || sess.waiting {
                WorkState::Waiting
            } else if at_work(sess) {
                WorkState::Working
            } else if sess.is_failed() || sess.has_failed_agents() {
                WorkState::Failed
            } else if sess.stopped.is_some() {
                WorkState::Stopped
            } else {
                WorkState::Done
            };

            let mut r = row()
                .key(format!("running-recent-{cid}"))
                .w_full()
                .min_w(0.0)
                .px(12.0)
                .py(8.0)
                .gap(9.0)
                .items_center()
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                .child(
                    el().size(18.0, 18.0)
                        .center()
                        .child(work_state_icon(state, 13.5, &t)),
                )
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui)
                        .color(t.text)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(sess.folder_basename())
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                );

            if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
                r = r.child(model_badge(model.to_string(), false, &t));
            }
            if let Some(sp) = sess.spend.filter(|&x| x >= 0.01) {
                r = r.child(
                    text(format!("${sp:.2}"))
                        .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                        .color(t.muted),
                );
            }
            if !age.is_empty() {
                r = r.child(
                    text(age)
                        .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                        .color(t.faint),
                );
            }
            recent_lane = recent_lane.child(r);
        }
    }
    body = body.child(recent_lane);

    col()
        .key("workspace-board-running")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(body.scroll_bar(k))
}

// ---------------------------------------------------------------------------
// 2C. Linked Sessions Family Explorer
// ---------------------------------------------------------------------------

fn render_family_board(
    s: &DesktopState,
    root_id: ConversationId,
    filter: &str,
    page: usize,
    k: &Kit,
) -> El {
    let t = k.ext::<PocketTokens>();
    let family = FamilyIndex::build(&s.app.sessions);
    let now_ms = reference_now_ms(s, None);

    let root_title = s
        .app
        .session_by_id(root_id)
        .map(|x| x.display_title().to_string())
        .or_else(|| family.nodes.get(&root_id).map(|n| n.title.clone()))
        .unwrap_or_else(|| format!("Session #{root_id}"));

    // Collect every strict descendant in DFS preorder
    let descendants: Vec<&SessionListItem> = family
        .nodes
        .get(&root_id)
        .map(|node| {
            let start = (node.start + 1).min(family.order.len());
            let end = node.end.min(family.order.len());
            family.order[start..end]
                .iter()
                .filter_map(|&cid| s.app.session_by_id(cid))
                .collect()
        })
        .unwrap_or_default();

    let c_all = descendants.iter().filter(|x| !x.is_archived()).count();
    let c_working = descendants
        .iter()
        .filter(|x| !x.is_archived() && at_work(x))
        .count();
    let c_attention = descendants
        .iter()
        .filter(|x| {
            !x.is_archived()
                && (x.approval.is_some() || x.waiting || x.is_failed() || x.has_failed_agents())
        })
        .count();
    let c_archived = descendants.iter().filter(|x| x.is_archived()).count();

    let filtered: Vec<&SessionListItem> = descendants
        .iter()
        .copied()
        .filter(|x| match filter {
            "working" => !x.is_archived() && at_work(x),
            "attention" => {
                !x.is_archived()
                    && (x.approval.is_some() || x.waiting || x.is_failed() || x.has_failed_agents())
            }
            "archived" => x.is_archived(),
            _ => !x.is_archived(),
        })
        .collect();

    let total_pages = filtered.len().div_ceil(FAMILY_PAGE_SIZE).max(1);
    let cur_page = page.min(total_pages - 1);
    let start_idx = cur_page * FAMILY_PAGE_SIZE;
    let end_idx = (start_idx + FAMILY_PAGE_SIZE).min(filtered.len());
    let page_slice = if start_idx < filtered.len() {
        &filtered[start_idx..end_idx]
    } else {
        &[]
    };

    // Header: Back to <root title>, total linked count, Close
    let back_btn = row()
        .key(format!("family-back-{root_id}"))
        .h(28.0)
        .px(10.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_pill)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.42))
        .hover_fill(t.brand.alpha(0.24))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut DesktopState| {
            s.switch_to_session(root_id);
        })
        .child(icons::svg(&icons::ARROW_LEFT, 13.0, t.brand))
        .child(
            text(format!("Back to {root_title}"))
                .font(k.ty.small_medium)
                .color(t.brand)
                .truncate()
                .max_w(260.0),
        );

    let header = row()
        .key(format!("family-header-{root_id}"))
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(12.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(back_btn)
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::FORK, 14.0, t.muted))
                .child(
                    text(format!("{} linked sessions", descendants.len()))
                        .font(k.ty.ui_medium)
                        .color(t.text),
                ),
        )
        .child(el().grow(1.0))
        .child(
            icon_action_chip(
                "family-close".to_string(),
                Some(&icons::CLOSE),
                "Close",
                None,
                t.muted,
                t.card,
                t.hair,
                t.card_raised,
                &t,
                k,
                |s: &mut DesktopState| {
                    s.close_workspace_board();
                },
            )
            .help("Close Family Explorer (Esc)"),
        );

    // Filter pills row
    let mut filter_row = row()
        .key("family-filter-bar")
        .w_full()
        .px(20.0)
        .py(11.0)
        .gap(6.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    for &(fid, label, count, accent) in &[
        ("all", "All active", c_all, t.text),
        ("working", "Working", c_working, t.brand),
        ("attention", "Attention", c_attention, t.warn),
        ("archived", "Archived", c_archived, t.muted),
    ] {
        let active = filter == fid;
        let fid_owned = fid.to_string();
        filter_row = filter_row.child(
            row()
                .key(format!("family-filter-{fid}"))
                .h(26.0)
                .px(10.0)
                .gap(5.5)
                .items_center()
                .radius(t.r_pill)
                .fill(if active { t.card_raised } else { t.card })
                .border(1.0, if active { accent.alpha(0.55) } else { t.hair })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.workspace_board = Some(WorkspaceBoard::Family {
                        root_id,
                        filter: fid_owned.clone(),
                        page: 0,
                    });
                })
                .child(
                    text(label)
                        .font(if active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if active { accent } else { t.muted }),
                )
                .child(
                    text(count.to_string())
                        .font(TextStyle::new(10.0, 560.0).mono().lh(12.0))
                        .color(if active { t.text } else { t.faint }),
                ),
        );
    }

    // Scrollable paginated list
    let mut list_col = col()
        .key(format!("family-list-scroll-{root_id}-{filter}-{cur_page}"))
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(8.0);

    if page_slice.is_empty() {
        list_col = list_col.child(
            el().w_full()
                .padding(24.0)
                .center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No linked sessions in this filter.")
                        .font(k.ty.ui)
                        .color(t.muted),
                ),
        );
    } else {
        for sess in page_slice {
            let cid = sess.id;
            let folder_color = color_u32(folder_color_hex(&sess.cwd));
            let dot = if sess.approval.is_some() || sess.waiting {
                el().size(8.0, 8.0).radius(t.r_pill).fill(t.warn)
            } else if sess.is_failed() || sess.has_failed_agents() {
                el().size(8.0, 8.0).radius(t.r_pill).fill(t.err)
            } else if at_work(sess) {
                el().size(8.0, 8.0).radius(t.r_pill).fill(t.brand)
            } else if sess.is_archived() {
                el().size(8.0, 8.0)
                    .radius(t.r_pill)
                    .fill(Color::TRANSPARENT)
                    .border(1.5, t.faint)
            } else {
                el().size(8.0, 8.0)
                    .radius(t.r_pill)
                    .fill(Color::TRANSPARENT)
                    .border(1.5, folder_color.alpha(0.75))
            };

            let crumb = family.breadcrumb(cid);
            let age = if now_ms > 0 && sess.updated_at > 0 {
                relative_age(sess.updated_at, now_ms)
            } else {
                String::new()
            };

            let mut text_col = col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui_medium)
                        .color(if sess.is_archived() { t.muted } else { t.text })
                        .truncate(),
                );
            if !crumb.is_empty() {
                text_col = text_col.child(
                    text(crumb)
                        .font(k.ty.small)
                        .color(t.faint)
                        .truncate(),
                );
            }

            let mut item_row = row()
                .key(format!("family-item-{cid}"))
                .w_full()
                .min_w(0.0)
                .px(13.0)
                .py(9.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.switch_to_session(cid);
                })
                .child(dot)
                .child(text_col);

            if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
                item_row = item_row.child(model_badge(model.to_string(), false, &t));
            }
            if !age.is_empty() {
                item_row = item_row.child(
                    text(age)
                        .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                        .color(t.faint),
                );
            }
            item_row = item_row.child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted));

            list_col = list_col.child(item_row);
        }
    }

    // Pagination footer
    let filter_prev = filter.to_string();
    let filter_next = filter.to_string();
    let can_prev = cur_page > 0;
    let can_next = cur_page + 1 < total_pages;

    let mut pager = row()
        .key("family-pager")
        .w_full()
        .h(44.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .fill(t.well)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text(if filtered.is_empty() {
                "0 sessions".to_string()
            } else {
                format!(
                    "Showing {}–{} of {}",
                    start_idx + 1,
                    end_idx,
                    filtered.len()
                )
            })
            .font(k.ty.small)
            .color(t.muted),
        )
        .child(el().grow(1.0));

    let prev_btn = row()
        .key("family-page-prev")
        .h(26.0)
        .px(9.0)
        .gap(4.5)
        .center()
        .radius(t.r_row)
        .fill(if can_prev { t.card } else { Color::TRANSPARENT })
        .border(1.0, if can_prev { t.hair } else { Color::TRANSPARENT })
        .hover_fill(if can_prev {
            t.card_raised
        } else {
            Color::TRANSPARENT
        })
        .cursor(if can_prev {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .on_press(move |s: &mut DesktopState| {
            if can_prev {
                s.workspace_board = Some(WorkspaceBoard::Family {
                    root_id,
                    filter: filter_prev.clone(),
                    page: cur_page - 1,
                });
            }
        })
        .child(icons::svg(
            &icons::ARROW_LEFT,
            12.0,
            if can_prev { t.text } else { t.faint },
        ))
        .child(
            text("Prev")
                .font(k.ty.small_medium)
                .color(if can_prev { t.text } else { t.faint }),
        );

    let next_btn = row()
        .key("family-page-next")
        .h(26.0)
        .px(9.0)
        .gap(4.5)
        .center()
        .radius(t.r_row)
        .fill(if can_next { t.card } else { Color::TRANSPARENT })
        .border(1.0, if can_next { t.hair } else { Color::TRANSPARENT })
        .hover_fill(if can_next {
            t.card_raised
        } else {
            Color::TRANSPARENT
        })
        .cursor(if can_next {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .on_press(move |s: &mut DesktopState| {
            if can_next {
                s.workspace_board = Some(WorkspaceBoard::Family {
                    root_id,
                    filter: filter_next.clone(),
                    page: cur_page + 1,
                });
            }
        })
        .child(
            text("Next")
                .font(k.ty.small_medium)
                .color(if can_next { t.text } else { t.faint }),
        )
        .child(icons::svg(
            &icons::ARROW_RIGHT,
            12.0,
            if can_next { t.text } else { t.faint },
        ));

    pager = pager
        .child(prev_btn)
        .child(
            text(format!("Page {} of {}", cur_page + 1, total_pages))
                .font(TextStyle::new(11.0, 540.0).mono().lh(14.0))
                .color(t.muted),
        )
        .child(next_btn);

    col()
        .key(format!("workspace-board-family-{root_id}"))
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(filter_row)
        .child(list_col.scroll_bar(k))
        .child(pager)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::SubagentSummary;

    #[test]
    fn strip_markdown_preview_removes_syntax_and_collapses_whitespace() {
        let raw = "## **OWNER UPDATE**\nMake this with **all time elements removed completely** — see `suite42/parallel6` and [the doc](https://example.com).\n- Do not modify *prior* trees.";
        let cleaned = strip_markdown_preview(raw);
        assert_eq!(
            cleaned,
            "OWNER UPDATE Make this with all time elements removed completely — see suite42/parallel6 and the doc. Do not modify prior trees."
        );
    }

    #[test]
    fn team_bar_filters_24h_window_and_separates_active_from_finished() {
        let state = DesktopState::default();
        let now_ms = 1_797_536_476_875u64;
        let mut room = RoomState::default();
        room.header.id = 42;

        // 104 stale historical done subagents (3 days old)
        for i in 1..=104 {
            room.subagents.push(SubagentSummary {
                conversation_id: i,
                name: format!("old-{i}"),
                answered_at: Some(now_ms - 3 * TEAM_BAR_FINISHED_WINDOW_MS),
                ..Default::default()
            });
        }
        let (active, finished) = collect_team_bar_items(&state, &room, now_ms);
        assert!(active.is_empty());
        assert!(finished.is_empty());

        // Add 1 recent finished subagent (2 hours ago) and 1 active working subagent
        room.subagents.push(SubagentSummary {
            conversation_id: 200,
            name: "recent-done".into(),
            answered_at: Some(now_ms - 7_200_000),
            ..Default::default()
        });
        room.subagents.push(SubagentSummary {
            conversation_id: 201,
            name: "active-worker".into(),
            busy: true,
            asked: Some("**Run** `cargo test`".into()),
            asked_at: Some(now_ms - 10_000),
            ..Default::default()
        });

        let (active, finished) = collect_team_bar_items(&state, &room, now_ms);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].name, "active-worker");
        assert_eq!(active[0].snippet, "Run cargo test");
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].name, "recent-done");
    }

    #[test]
    fn team_bar_shows_recent_finished_and_hides_after_clear_or_hidden() {
        let mut state = DesktopState::default();
        let now_ms = 1_797_536_476_875u64;
        let mut room = RoomState::default();
        room.header.id = 99;

        // 15 recent done + 2 recent stopped + 1 hidden + 1 stale (>24h)
        for i in 1..=15 {
            room.subagents.push(SubagentSummary {
                conversation_id: i,
                name: format!("done-{i}"),
                answered_at: Some(now_ms - i * 60_000),
                ..Default::default()
            });
        }
        for i in 16..=17 {
            room.subagents.push(SubagentSummary {
                conversation_id: i,
                name: format!("stopped-{i}"),
                stopped: true,
                answered_at: Some(now_ms - i * 60_000),
                ..Default::default()
            });
        }
        room.subagents.push(SubagentSummary {
            conversation_id: 18,
            name: "hidden-recent".into(),
            hidden: true,
            answered_at: Some(now_ms - 5_000),
            ..Default::default()
        });
        room.subagents.push(SubagentSummary {
            conversation_id: 19,
            name: "stale-old".into(),
            answered_at: Some(now_ms - TEAM_BAR_FINISHED_WINDOW_MS - 1_000),
            ..Default::default()
        });

        let (active, finished) = collect_team_bar_items(&state, &room, now_ms);
        assert!(active.is_empty());
        assert_eq!(finished.len(), 17);
        assert_eq!(
            finished.iter().filter(|x| x.state == WorkState::Done).count(),
            15
        );
        assert_eq!(
            finished.iter().filter(|x| x.state == WorkState::Stopped).count(),
            2
        );

        // Clearing via work_cleared_at tucks all recent finished items away
        state.app.work_cleared_at.insert(99, now_ms);
        let (active_after, finished_after) = collect_team_bar_items(&state, &room, now_ms);
        assert!(active_after.is_empty());
        assert!(finished_after.is_empty());
    }
}
