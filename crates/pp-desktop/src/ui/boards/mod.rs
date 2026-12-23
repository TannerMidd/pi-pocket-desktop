mod family;
mod running;
mod subagents;
mod team_bar;


use pp_protocol::types::{ConversationId, SubagentRunsOn};
use pp_state::RoomState;
use rune::{Color, El, Icon, TextStyle, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

use self::family::render_family_board;
pub(crate) use self::family::{SessionIndexState, local_date_bucket};
use self::running::render_running_board;
use self::subagents::render_subagents_board;
pub use self::team_bar::render_team_bar;
pub(crate) use self::team_bar::team_bar_links;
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
                    .radius(t.r_round)
                    .fill(t.brand_soft)
                    .center()
                    .child(el().size(7.5, 7.5).radius(t.r_round).fill(t.brand)),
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

/// A worker's current step and its ETA, as the team row draws them (`web/team-bar.js` `stepOf`).
#[derive(Debug, Clone)]
pub(super) struct TeamStep {
    pub text: String,
    pub eta: Option<u64>,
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
    /// A subagent's task, under what it does now (`web/team-bar.js` `agent-asked`, CH-01).
    asked: Option<String>,
    approval_id: Option<String>,
    unresolved_failure: bool,
    dismiss_at: u64,
    timestamp: u64,
    spend: f64,
    /// Step text and ETA of a live linked worker (`web/team-bar.js` `stepOf`).
    step: Option<TeamStep>,
    /// Git worktree branch of a linked worker.
    worktree: Option<String>,
    /// Row tags: waiting messages, running jobs, queued heavy jobs, spend (`web/team-bar.js`).
    tags: Vec<String>,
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

/// What worker `conv_id` does this moment, as the web's `nowDoing` (`web/agent-now.js`): the call
/// its peek waits on, else ONLY its last peek line: a running tool by its step label, a shell line
/// as `$ command`, Pi's words; anything else (the lead's message too) is "Thinking…" while it
/// works, and "Working…" before its peek arrives. A worker that does not work gets Pi's last words
/// or nothing (X-353).
pub(super) fn peek_snippet(
    s: &DesktopState,
    conv_id: ConversationId,
    working: bool,
) -> Option<String> {
    let idle = || working.then(|| "Thinking…".to_string());
    let Some(peek) = s.app.peeks.get(&conv_id) else {
        return working.then(|| "Working…".to_string());
    };
    if let Some(call) = peek.approvals.first() {
        return Some(
            format!("Waiting for approval: {} {}", call.tool, call.subject)
                .trim()
                .to_string(),
        );
    }
    let Some(last) = peek.lines.last() else {
        return idle();
    };
    let kind = last.get("kind").and_then(|v| v.as_str());
    let words = match kind {
        Some("tool") => {
            if last.get("status").and_then(|v| v.as_str()) == Some("running") {
                crate::ui::inspector::peek_tool_label(last)
            } else {
                None
            }
        }
        Some("shell") => last
            .get("command")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(|c| format!("$ {c}")),
        Some("text") | None => last
            .as_str()
            .or_else(|| last.get("text").and_then(|v| v.as_str()))
            .map(strip_markdown_preview)
            .filter(|t| !t.is_empty()),
        Some(_) => None,
    };
    words.or_else(idle)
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
        .radius(t.r_pill)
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
    let body = el()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(hover)
        .child(text(label).font(k.ty.small_medium).color(fg));
    sheet_button(body, label, false, k, on_click)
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
        .min_w(24.0)
        .min_h(24.0)
        .h(24.0)
        .px(8.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(hover);

    if let Some(ic) = leading {
        btn = btn.child(icons::svg(ic, 12.5, fg).a11y_hidden());
    }
    btn = btn.child(text(label).font(k.ty.small_medium).color(fg));
    if let Some(ic) = trailing {
        btn = btn.child(icons::svg(ic, 12.0, fg).a11y_hidden());
    }
    sheet_button(btn, label, false, k, on_click)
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
        // CH-01: a working subagent says what it does now (no peek yet: "Working…"); its task,
        // without Markdown, is the line under it.
        assert_eq!(active[0].snippet, "Working…");
        assert_eq!(active[0].asked.as_deref(), Some("Run cargo test"));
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

    // -----------------------------------------------------------------------
    // T-116: X-271 (board action chips are keyboard buttons) & X-270 (search clear buttons fit)
    // -----------------------------------------------------------------------

    #[inline(never)]
    fn t116_run_app(st: DesktopState, vp: (f32, f32)) -> rune::Runtime<DesktopState> {
        let mut rt = rune::Runtime::new(
            st,
            crate::ui::render_root,
            vp,
            rune::Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn t116_live_el(rt: &rune::Runtime<DesktopState>, key: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn t116_assert_chip_a11y(
        rt: &rune::Runtime<DesktopState>,
        key: &str,
        expected_prefix: &str,
        label: &str,
    ) {
        let el = t116_live_el(rt, key)
            .unwrap_or_else(|| panic!("X-271 ({label}): missing chip `{key}`"));
        assert_eq!(
            el.role, "button",
            "X-271 ({label}): `{key}` must have role button, got {:?}",
            el.role
        );
        assert!(
            el.focusable,
            "X-271 ({label}): `{key}` must be a Tab stop (focusable)"
        );
        let name = el
            .accessible_name
            .or(el.label)
            .unwrap_or_default();
        assert!(
            name.starts_with(expected_prefix),
            "X-271 ({label}): `{key}` accessible name {name:?} must start with {expected_prefix:?}"
        );
        assert!(
            el.rect[2] >= 24.0 - 0.5 && el.rect[3] >= 24.0 - 0.5,
            "X-271 ({label}): `{key}` must be at least 24x24 pt, got {:?}",
            el.rect
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some(key))
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::UnnamedImage
                )
            })
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            bad.is_empty(),
            "X-271 ({label}): `{key}` has a11y defects: {bad:?}"
        );
    }

    fn t116_tab_to(rt: &mut rune::Runtime<DesktopState>, target: &str, clock: &mut f64) -> bool {
        for _ in 0..300 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target) {
                return true;
            }
        }
        false
    }

    #[inline(never)]
    fn t116_check_subagents_chips() {
        use pp_protocol::types::{
            ApprovalRequest, SessionListItem, SubagentApprovalBrief, SubagentBoardEntry,
        };
        use crate::worker::BackendCommand;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_session = Some(101);
        let mut room = RoomState::default();
        room.header.id = 101;
        room.approvals.push(ApprovalRequest {
            id: "appr-sub-1".into(),
            conversation_id: Some(9001),
            tool: "bash".into(),
            subject: "cargo check".into(),
            ..ApprovalRequest::default()
        });
        st.app.rooms.insert(101, room);
        st.app.sessions.push(SessionListItem {
            id: 101,
            title: Some("Lead".into()),
            updated_at: 1_797_536_470_000,
            ..Default::default()
        });
        st.app.subagents_board.push(SubagentBoardEntry {
            id: 101,
            conversation_id: 9001,
            name: "runner".into(),
            busy: true,
            waiting: Some(true),
            asked_at: Some(1_797_536_470_000),
            approval: Some(SubagentApprovalBrief {
                tool: "bash".into(),
                subject: "cargo check".into(),
            }),
            ..Default::default()
        });
        st.subagents_board_selected = Some(9001);
        st.open_workspace_board(WorkspaceBoard::Subagents);

        let mut rt = t116_run_app(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        t116_assert_chip_a11y(&rt, "subagents-board-refresh", "Refresh", "subagents");
        t116_assert_chip_a11y(&rt, "subagents-board-close", "Close", "subagents");
        t116_assert_chip_a11y(&rt, "sub-att-allow-9001", "Allow", "subagents");
        t116_assert_chip_a11y(&rt, "sub-att-deny-9001", "Deny", "subagents");
        t116_assert_chip_a11y(&rt, "sub-att-open-9001", "Open", "subagents");
        t116_assert_chip_a11y(&rt, "sub-detail-stop-9001", "Stop", "subagents");

        assert!(
            t116_tab_to(&mut rt, "subagents-board-refresh", &mut clock),
            "X-271: Tab must reach subagents-board-refresh"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        let mut saw_refresh = false;
        while let Ok(cmd) = rx.try_recv() {
            saw_refresh |= matches!(cmd, BackendCommand::LoadSubagentsBoard);
        }
        assert!(
            saw_refresh,
            "X-271: Return on subagents-board-refresh must emit LoadSubagentsBoard"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        let mut saw_space_refresh = false;
        while let Ok(cmd) = rx.try_recv() {
            saw_space_refresh |= matches!(cmd, BackendCommand::LoadSubagentsBoard);
        }
        assert!(
            saw_space_refresh,
            "X-271: Space on subagents-board-refresh must emit LoadSubagentsBoard"
        );

        assert!(
            t116_tab_to(&mut rt, "subagents-board-close", &mut clock),
            "X-271: Tab must reach subagents-board-close"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(
            rt.state.workspace_board.is_none(),
            "X-271: Return on subagents-board-close must close the board"
        );
    }

    #[inline(never)]
    fn t116_check_running_chips() {
        use pp_protocol::types::{RunningBoard, RunningBoardSession};
        use crate::worker::BackendCommand;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.app.running_board = Some(RunningBoard {
            now: 1_797_536_470_000,
            sessions: vec![RunningBoardSession {
                id: 101,
                title: "Build session".into(),
                busy: true,
                approvals: 0,
                cwd: "/repo".into(),
                model: None,
                spent: 0.0,
                tasks: Vec::new(),
            }],
            schedules: vec![serde_json::json!({
                "id": "sched-1",
                "conversationId": 101,
                "label": "Nightly",
                "enabled": true,
                "paused": false,
                "nextRunAt": 1_797_536_500_000u64,
            })],
        });
        st.open_workspace_board(WorkspaceBoard::Running);

        let mut rt = t116_run_app(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        t116_assert_chip_a11y(&rt, "running-board-refresh", "Refresh", "running");
        t116_assert_chip_a11y(&rt, "running-board-close", "Close", "running");
        t116_assert_chip_a11y(&rt, "running-stop-101", "Stop", "running");
        t116_assert_chip_a11y(&rt, "running-open-101", "Open", "running");

        assert!(
            t116_tab_to(&mut rt, "running-board-refresh", &mut clock),
            "X-271: Tab must reach running-board-refresh"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        let mut saw_refresh = false;
        while let Ok(cmd) = rx.try_recv() {
            saw_refresh |= matches!(cmd, BackendCommand::LoadRunningBoard);
        }
        assert!(
            saw_refresh,
            "X-271: Space on running-board-refresh must emit LoadRunningBoard"
        );
    }

    #[inline(never)]
    fn t116_check_team_bar_chips() {
        use pp_protocol::types::{LinkRef, SessionApprovalBrief, SessionListItem};
        use crate::worker::BackendCommand;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_session = Some(101);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.team_bar_open.insert(101, true);
        let mut parent = RoomState::default();
        parent.header.id = 101;
        st.app.rooms.insert(101, parent);
        st.app.sessions.push(SessionListItem {
            id: 101,
            title: Some("Lead".into()),
            updated_at: 1_797_536_470_000,
            ..Default::default()
        });
        st.app.sessions.push(SessionListItem {
            id: 201,
            title: Some("Worker".into()),
            linked_from: Some(LinkRef { id: 101 }),
            busy: true,
            waiting: true,
            updated_at: 1_797_536_470_000,
            approval: Some(SessionApprovalBrief {
                id: "appr-201".into(),
                conversation_id: 201,
                tool: "bash".into(),
                subject: "git status".into(),
                reason: "Confirm".into(),
                requested_by: None,
                form: None,
                at: 1_797_536_470_000,
                count: 1,
            }),
            ..Default::default()
        });
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = t116_run_app(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        t116_assert_chip_a11y(&rt, "team-allow-201", "Allow", "team-bar");
        t116_assert_chip_a11y(&rt, "team-deny-201", "Deny", "team-bar");
        t116_assert_chip_a11y(&rt, "team-stop-201", "Stop", "team-bar");

        assert!(
            t116_tab_to(&mut rt, "team-allow-201", &mut clock),
            "X-271: Tab must reach team-allow-201"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        let mut allowed = false;
        while let Ok(cmd) = rx.try_recv() {
            allowed |= matches!(
                cmd,
                BackendCommand::RespondApprovalWithValues { ref id, allow: true, .. }
                    if id == "appr-201"
            );
        }
        assert!(
            allowed,
            "X-271: Space on team-allow-201 must answer appr-201 with allow=true"
        );
    }

    #[test]
    fn t116_x271_board_chips_are_tab_stops() {
        t116_check_subagents_chips();
        t116_check_running_chips();
        t116_check_team_bar_chips();
    }

    fn t116_find_clear_in_field(
        rt: &rune::Runtime<DesktopState>,
        field_key: &str,
        clear_key: &str,
    ) -> Option<rune::ElementInfo> {
        if let Some(el) = t116_live_el(rt, clear_key) {
            return Some(el);
        }
        let all = rt.elements();
        let field_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(field_key))?;
        all.iter()
            .find(|e| {
                if e.exiting || e.key.as_deref() != Some("action") {
                    return false;
                }
                let mut cur = e.parent;
                while let Some(p) = cur {
                    if p == field_idx {
                        return true;
                    }
                    cur = all[p].parent;
                }
                false
            })
            .cloned()
    }

    fn t116_assert_clear_inside_field(
        field: &rune::ElementInfo,
        clear: &rune::ElementInfo,
        label: &str,
    ) {
        let field_left = field.rect[0];
        let field_right = field.rect[0] + field.rect[2];
        let field_content_right = field_right - field.inset[2];
        let field_top = field.rect[1];
        let field_bottom = field.rect[1] + field.rect[3];
        let clear_left = clear.rect[0];
        let clear_right = clear.rect[0] + clear.rect[2];
        let clear_top = clear.rect[1];
        let clear_bottom = clear.rect[1] + clear.rect[3];

        assert!(
            clear_left >= field_left - 0.5 && clear_right <= field_right + 0.5,
            "X-270 ({label}): clear button [{clear_left:.1}, {clear_right:.1}] escapes field [{field_left:.1}, {field_right:.1}]"
        );
        assert!(
            clear_right <= field_content_right + 1.0,
            "X-270 ({label}): clear button right ({clear_right:.1}) runs past field content right ({field_content_right:.1})"
        );
        assert!(
            clear_top >= field_top - 0.5 && clear_bottom <= field_bottom + 0.5,
            "X-270 ({label}): clear button vertical [{clear_top:.1}, {clear_bottom:.1}] escapes field [{field_top:.1}, {field_bottom:.1}]"
        );
        assert_eq!(clear.role, "button", "X-270 ({label}): clear button must have role button");
        assert!(clear.focusable, "X-270 ({label}): clear button must be focusable");
        assert!(
            clear.rect[2] >= 24.0 - 0.5 && clear.rect[3] >= 24.0 - 0.5,
            "X-270 ({label}): clear button must be at least 24x24 pt, got {:?}",
            clear.rect
        );
    }

    #[inline(never)]
    fn t116_check_subagents_clear_button(vp: (f32, f32), label: &str) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.open_workspace_board(WorkspaceBoard::Subagents);
        st.subagents_board_search = "alpha".into();
        st.surface_text_edits.insert(
            SUBAGENTS_SEARCH_KEY.to_string(),
            rune::TextEdit::new("alpha"),
        );

        let mut rt = t116_run_app(st, vp);
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "workspace-board-subagents",
            label,
        );

        let field = t116_live_el(&rt, "subagents-board-search-input")
            .expect("X-270: subagents-board-search-input must render");
        let clear = t116_find_clear_in_field(
            &rt,
            "subagents-board-search-input",
            "subagents-board-search-clear",
        )
        .expect("X-270: subagents clear button must render when query is non-empty");
        t116_assert_clear_inside_field(&field, &clear, label);

        let clear_key = clear.key.expect("clear button has key");
        rt.click(&clear_key);
        rt.frame(2.0);
        assert!(
            rt.state.subagents_board_search.is_empty(),
            "X-270 ({label}): clicking clear must empty subagents_board_search"
        );
    }

    #[inline(never)]
    fn t116_check_family_clear_button(vp: (f32, f32), label: &str) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let idx = st
            .session_index
            .get_or_insert_with(SessionIndexState::new_boxed);
        idx.search.replace_text("alpha");
        st.workspace_board = Some(WorkspaceBoard::Family {
            root_id: 0,
            filter: "all".into(),
            page: 0,
        });

        let mut rt = t116_run_app(st, vp);
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "workspace-board-family-0",
            label,
        );

        let field = t116_live_el(&rt, "family-search-input")
            .or_else(|| {
                let all = rt.elements();
                let wrap_idx = all
                    .iter()
                    .position(|e| !e.exiting && e.key.as_deref() == Some("family-search-wrap"))?;
                all.iter()
                    .find(|e| !e.exiting && e.parent == Some(wrap_idx))
                    .cloned()
            })
            .expect("X-270: Session Index search field must render");
        let field_key = field.key.as_deref().unwrap_or("family-search-wrap");
        let clear = t116_find_clear_in_field(&rt, field_key, "family-search-clear")
            .or_else(|| t116_find_clear_in_field(&rt, "family-search-wrap", "family-search-clear"))
            .expect("X-270: Session Index clear button must render when query is non-empty");
        t116_assert_clear_inside_field(&field, &clear, label);

        let clear_key = clear.key.expect("clear button has key");
        rt.click(&clear_key);
        rt.frame(2.0);
        assert!(
            rt.state
                .session_index
                .as_deref()
                .is_none_or(|i| i.search.text.is_empty()),
            "X-270 ({label}): clicking clear must empty session_index.search"
        );
    }

    #[test]
    fn t116_x270_clear_buttons_inside_fields() {
        t116_check_subagents_clear_button((1280.0, 800.0), "subagents-1280");
        t116_check_subagents_clear_button((900.0, 700.0), "subagents-900");
        t116_check_family_clear_button((1280.0, 800.0), "family-1280");
        t116_check_family_clear_button((900.0, 700.0), "family-900");
    }
}
