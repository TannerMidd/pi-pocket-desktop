mod family;
mod running;
mod subagents;
mod team_bar;


use pp_protocol::types::{ConversationId, SubagentRunsOn};
use pp_state::RoomState;
use rune::{Color, Cursor, El, Icon, TextStyle, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use self::family::render_family_board;
pub(crate) use self::family::{SessionIndexState, local_date_bucket};
use self::running::render_running_board;
use self::subagents::render_subagents_board;
pub use self::team_bar::render_team_bar;
pub(crate) use self::team_bar::{can_steer, is_own_call, whole_on_tile};

pub(super) const SUBAGENTS_SEARCH_KEY: &str = "__board:subagents-search";
pub(super) const SUBAGENTS_EXPAND_SCOPE: &str = "__board:subagents-expand";
pub(super) const FAMILY_PAGE_SIZE: usize = 30;
pub(super) const TEAM_BAR_FINISHED_WINDOW_MS: u64 = 86_400_000;
pub(super) const TEAM_BAR_ACTIVE_LIMIT: usize = 8;
pub(super) const TEAM_BAR_FINISHED_LIMIT: usize = 5;
pub(super) const SUBAGENTS_CELL_LIMIT: usize = 32;
pub(super) const SUBAGENTS_TILE_LIMIT: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum WorkState {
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

    pub(super) fn label(self) -> &'static str {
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

pub(super) fn work_state_icon(state: WorkState, size: f32, t: &PocketTokens) -> El {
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
pub(super) fn strip_markdown_preview(raw: &str) -> String {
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
pub(super) enum TeamKind {
    Subagent,
    LinkedWorker,
}

#[derive(Debug, Clone)]
pub(super) struct TeamItem {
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
pub(super) fn reference_now_ms(s: &DesktopState, room: Option<&RoomState>) -> u64 {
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

pub(super) fn format_future_delta(target_ms: u64, now_ms: u64) -> String {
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

pub(super) fn peek_snippet(s: &DesktopState, conv_id: ConversationId) -> Option<String> {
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

/// The kept room of `conv_id`, only when it is the open room (X-236). A room that the person left
/// gets no views: its approvals, jobs and schedules are stale, and T-15 can drop it. The boards
/// read those rows from the global session list, the running board and the subagents board, as
/// the web does; the open room adds detail.
pub(super) fn open_room(s: &DesktopState, conv_id: ConversationId) -> Option<&RoomState> {
    if s.app.active_session != Some(conv_id) {
        return None;
    }
    s.app.rooms.get(&conv_id)
}

fn approval_label(tool: &str, subject: &str) -> String {
    if !subject.trim().is_empty() {
        format!("{tool} · {subject}")
    } else {
        tool.to_string()
    }
}

/// The approval that subagent or session `conv_id` of `parent_id` waits on, as (id, label): from
/// the open room, else from the session list (its own row, or the oldest call of its parent,
/// web `team-bar.js` `subagentCall`). Never from a room that the person left (X-236).
pub(super) fn lookup_approval_id(
    s: &DesktopState,
    parent_id: ConversationId,
    conv_id: ConversationId,
) -> Option<(String, String)> {
    if let Some(r) = open_room(s, parent_id)
        && let Some(a) = r.approvals.iter().find(|a| a.conversation_id == Some(conv_id))
    {
        return Some((a.id.clone(), approval_label(&a.tool, &a.subject)));
    }
    if let Some(sess) = s.app.session_by_id(conv_id)
        && let Some(a) = &sess.approval
    {
        return Some((a.id.clone(), approval_label(&a.tool, &a.subject)));
    }
    if let Some(parent) = s.app.session_by_id(parent_id)
        && let Some(a) = &parent.approval
        && a.conversation_id == conv_id
    {
        return Some((a.id.clone(), approval_label(&a.tool, &a.subject)));
    }
    None
}

pub(super) fn small_pill(label: String, fg: Color, bg: Color, border: Color, t: &PocketTokens) -> El {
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

pub(super) fn model_badge(name: String, other: bool, t: &PocketTokens) -> El {
    let mut badge = row()
        .px(6.0)
        .py(1.5)
        .gap(3.5)
        .items_center()
        .radius(5.0)
        .fill(t.well)
        .border(1.0, t.hair)
        .fluid()
        .max_w_full()
        .child(
            text(name)
                .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                .color(t.muted)
                .truncate()
                .fluid()
                .max_w(160.0),
        );
    if other {
        badge = badge.child(icons::svg(&icons::ARROW_UP_RIGHT, 10.0, t.faint));
    }
    badge
}

#[allow(clippy::too_many_arguments)]
pub(super) fn action_chip(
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
pub(super) fn icon_action_chip(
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

pub(super) fn is_board_expanded(s: &DesktopState, key: &str) -> bool {
    s.surface_pending
        .get(SUBAGENTS_EXPAND_SCOPE)
        .and_then(|m| m.get(key))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub(super) fn toggle_board_expanded(s: &mut DesktopState, key: String) {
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


#[cfg(test)]
mod tests {
    use super::*;
    use super::team_bar::collect_team_bar_items;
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
