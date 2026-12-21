use std::collections::{HashMap, HashSet};

use pp_design::TypeScale;
use pp_protocol::types::{ConversationId, RunningBoardTask, SessionListItem};
use pp_state::AppAction;
use pp_state::family::{at_work, relative_age};
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextEdit, Tx, WakeKey, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

use super::{
    WorkState, action_chip, can_steer, format_future_delta, icon_action_chip, model_badge,
    open_room, reference_now_ms, small_pill, strip_markdown_preview, work_state_icon,
};

// ---------------------------------------------------------------------------
// 2B. Running Board
// ---------------------------------------------------------------------------

/// Board width below which the header moves the window selector (`24h | 3d | 7d`)
/// onto a second line below the title so `Refresh` and `Close` never get pushed out.
const NARROW_HEADER_WIDTH: f32 = 560.0;

/// Board width at or above which the search field sits inline on the top header row.
const WIDE_SEARCH_INLINE_WIDTH: f32 = 820.0;

/// Board width below which the session matrix stacks its 3 columns inside each card.
const NARROW_MATRIX_WIDTH: f32 = 640.0;

/// Board width below which timeline lane labels stack above their tracks.
const NARROW_TIMELINE_WIDTH: f32 = 540.0;

/// Namespace inside `DesktopState::surface_text_edits` for the Running Board search box.
const RUNNING_SEARCH_KEY: &str = "__board:running-search";

/// Namespace inside `DesktopState::surface_pending` for Running Board filter and selection state.
const RUNNING_UI_SCOPE: &str = "__board:running-ui";

/// Confirmation window in seconds for two-step schedule deletion (`web/running-board.js`).
const DELETE_SCHEDULE_CONFIRM_SECS: f64 = 4.0;

/// Namespace inside `DesktopState::surface_pending` for armed schedule-delete timestamps.
const RUNNING_SCHED_CONFIRM_SCOPE: &str = "__board:running-sched-delete-confirm";

/// Keyed wake handle for expiring armed schedule-delete confirmations.
const RUNNING_SCHED_WAKE_KEY: WakeKey = WakeKey::new(0x5255_4E53_4348);

/// Session filter chips matching `FILTERS` in `web/running-board.js:446-457`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunningFilter {
    All,
    Running,
    Scheduled,
    Approval,
    Held,
    Paused,
}

impl RunningFilter {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Running,
        Self::Scheduled,
        Self::Approval,
        Self::Held,
        Self::Paused,
    ];

    fn from_slug(slug: &str) -> Self {
        match slug {
            "running" => Self::Running,
            "scheduled" => Self::Scheduled,
            "approval" => Self::Approval,
            "held" => Self::Held,
            "paused" => Self::Paused,
            _ => Self::All,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Running => "running",
            Self::Scheduled => "scheduled",
            Self::Approval => "approval",
            Self::Held => "held",
            Self::Paused => "paused",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Running => "Running",
            Self::Scheduled => "Scheduled",
            Self::Approval => "Needs approval",
            Self::Held => "Held",
            Self::Paused => "Paused",
        }
    }

    fn accent(self, t: &PocketTokens) -> Color {
        match self {
            Self::All => t.text,
            Self::Running => t.brand,
            Self::Scheduled => t.spark,
            Self::Approval => t.warn,
            Self::Held => t.warn,
            Self::Paused => t.muted,
        }
    }
}

fn running_search_query(s: &DesktopState) -> &str {
    s.surface_text_edits
        .get(RUNNING_SEARCH_KEY)
        .map_or("", |ed| ed.text.as_str())
}

fn running_filter(s: &DesktopState) -> RunningFilter {
    s.surface_pending
        .get(RUNNING_UI_SCOPE)
        .and_then(|m| m.get("filter"))
        .and_then(serde_json::Value::as_str)
        .map_or(RunningFilter::All, RunningFilter::from_slug)
}

fn set_running_filter(s: &mut DesktopState, filter: RunningFilter) {
    let entry = s
        .surface_pending
        .entry(RUNNING_UI_SCOPE.to_string())
        .or_default();
    if filter == RunningFilter::All {
        entry.remove("filter");
    } else {
        entry.insert(
            "filter".to_string(),
            serde_json::Value::String(filter.slug().to_string()),
        );
    }
}

fn selected_timeline_row(s: &DesktopState) -> Option<ConversationId> {
    s.surface_pending
        .get(RUNNING_UI_SCOPE)
        .and_then(|m| m.get("selected_row"))
        .and_then(serde_json::Value::as_u64)
}

fn toggle_timeline_row(s: &mut DesktopState, cid: ConversationId) {
    let cur = selected_timeline_row(s);
    let entry = s
        .surface_pending
        .entry(RUNNING_UI_SCOPE.to_string())
        .or_default();
    entry.remove("selected_sched");
    if cur == Some(cid) {
        entry.remove("selected_row");
    } else {
        entry.insert("selected_row".to_string(), serde_json::json!(cid));
    }
}

fn selected_schedule_key(s: &DesktopState) -> Option<&str> {
    s.surface_pending
        .get(RUNNING_UI_SCOPE)
        .and_then(|m| m.get("selected_sched"))
        .and_then(serde_json::Value::as_str)
}

fn toggle_selected_schedule(s: &mut DesktopState, key: String, cid: ConversationId) {
    let same = selected_schedule_key(s) == Some(key.as_str());
    let entry = s
        .surface_pending
        .entry(RUNNING_UI_SCOPE.to_string())
        .or_default();
    if same {
        entry.remove("selected_sched");
        entry.remove("selected_row");
    } else {
        entry.insert(
            "selected_sched".to_string(),
            serde_json::Value::String(key),
        );
        entry.insert("selected_row".to_string(), serde_json::json!(cid));
    }
}

fn clear_selected_schedule(s: &mut DesktopState) {
    if let Some(map) = s.surface_pending.get_mut(RUNNING_UI_SCOPE) {
        map.remove("selected_sched");
    }
}

fn timeline_expanded_override(s: &DesktopState) -> Option<bool> {
    s.surface_pending
        .get(RUNNING_UI_SCOPE)
        .and_then(|m| m.get("timeline_expanded"))
        .and_then(serde_json::Value::as_bool)
}

fn set_timeline_expanded(s: &mut DesktopState, expanded: bool) {
    s.surface_pending
        .entry(RUNNING_UI_SCOPE.to_string())
        .or_default()
        .insert(
            "timeline_expanded".to_string(),
            serde_json::Value::Bool(expanded),
        );
}

fn format_schedule_set_by(
    s: &DesktopState,
    by: Option<&str>,
    requested_by: Option<&str>,
) -> String {
    let resolve_user = |uid: &str| -> String {
        if !s.app.user.id.is_empty() && s.app.user.id == uid {
            return "you".to_string();
        }
        s.app
            .users
            .iter()
            .find(|u| u.id == uid)
            .map(|u| u.name.clone())
            .unwrap_or_else(|| "someone".to_string())
    };
    if let Some(uid) = by {
        return resolve_user(uid);
    }
    match requested_by {
        Some(uid) => format!("Pi, for {}", resolve_user(uid)),
        None => "Pi".to_string(),
    }
}

fn format_schedule_held_why(s: &DesktopState, held: &str, by: Option<&str>) -> String {
    if let Some(rest) = held.strip_prefix("they ")
        && let Some(uid) = by
    {
        let who = s
            .app
            .users
            .iter()
            .find(|u| u.id == uid)
            .map(|u| u.name.as_str())
            .unwrap_or("The person who set it up");
        return format!("{who} {rest}");
    }
    held.to_string()
}

fn timeline_tick_labels(win_hours: u32) -> &'static [&'static str] {
    match win_hours {
        72 => &["Now", "+12h", "+1d", "+1d 12h", "+2d", "+2d 12h"],
        168 => &["Now", "+1d", "+2d", "+3d", "+4d", "+5d", "+6d"],
        _ => &["Now", "+3h", "+6h", "+9h", "+12h", "+15h", "+18h", "+21h"],
    }
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    haystack.to_ascii_lowercase().contains(needle_lower)
}

fn short_cwd_label(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TaskGroup {
    Shell,
    Background,
    ExtensionCommand,
    Other,
}

impl TaskGroup {
    const ALL: [Self; 4] = [
        Self::Shell,
        Self::Background,
        Self::ExtensionCommand,
        Self::Other,
    ];

    fn from_kind(kind: &str) -> Self {
        match kind {
            "pocket.shell" => Self::Shell,
            "pocket.background" => Self::Background,
            "pocket.extension-command" => Self::ExtensionCommand,
            _ => Self::Other,
        }
    }

    fn lane_key(self) -> &'static str {
        match self {
            Self::Shell => "running-lane-shell",
            Self::Background => "running-lane-bg",
            Self::ExtensionCommand => "running-lane-ext",
            Self::Other => "running-lane-other",
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Background => "bg",
            Self::ExtensionCommand => "ext",
            Self::Other => "other",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Shell => "Shell commands",
            Self::Background => "Background jobs",
            Self::ExtensionCommand => "Extension commands",
            Self::Other => "Other tasks",
        }
    }

    fn icon(self) -> &'static Icon {
        match self {
            Self::Shell => &icons::TERMINAL,
            Self::Background => &icons::TERMINAL,
            Self::ExtensionCommand => &icons::COMMAND,
            Self::Other => &icons::PULSE,
        }
    }

    fn accent(self, t: &PocketTokens) -> Color {
        match self {
            Self::Shell => t.brand,
            Self::Background => t.link,
            Self::ExtensionCommand => t.spark,
            Self::Other => t.muted,
        }
    }
}

/// Internal plumbing task kinds hidden from the Running Board unless held or errored
/// (mirrors `INTERNAL_TASKS` in `web/running-board.js:70-76`).
fn is_internal_task_kind(kind: &str) -> bool {
    matches!(
        kind,
        "pocket.subagent-stall-watch"
            | "pocket.linked-stall-watch"
            | "pocket.subagent-reporter"
            | "pocket.subagent-courier"
    )
}

fn is_task_errored(status: &str) -> bool {
    status.eq_ignore_ascii_case("error") || status.eq_ignore_ascii_case("failed")
}

fn is_task_held(status: &str, label: &str) -> bool {
    status.eq_ignore_ascii_case("held") || label.starts_with("holding subagents' reports:")
}

/// Mirrors `visibleTask` in `web/running-board.js:79-93`.
fn is_visible_board_task(task: &RunningBoardTask) -> bool {
    if task.kind == "pocket.schedule" {
        return false;
    }
    if !is_internal_task_kind(task.kind.as_str()) {
        return true;
    }
    is_task_errored(&task.status) || is_task_held(&task.status, &task.label)
}

fn running_board_width(s: &DesktopState) -> f32 {
    if let Some(w) = rune::memo::layout_with("workspace-board-running", |r: [f32; 4]| {
        (r[2] * 2.0).round() / 2.0
    }) {
        return w;
    }
    if let Some(win_w) = rune::memo::window_width() {
        let mut used = 66.0 + 28.0; // rail + workspace padding/gaps
        if !s.app.sidebar_folded {
            used += s.sidebar_pane.width().clamp(220.0, 480.0);
        }
        if s.app.inspector.is_open() {
            used += s.inspector_pane.width().clamp(300.0, 920.0);
        }
        return (win_w - used).max(320.0);
    }
    f32::INFINITY
}

fn schedule_confirm_key(cid: ConversationId, sched_id: &str) -> String {
    format!("{cid}:{sched_id}")
}

fn is_within_confirm_window(now: f64, armed_at: f64) -> bool {
    let elapsed = now - armed_at;
    elapsed.is_finite() && (0.0..DELETE_SCHEDULE_CONFIRM_SECS).contains(&elapsed)
}

fn is_schedule_delete_armed(s: &DesktopState, cid: ConversationId, sched_id: &str) -> bool {
    let key = schedule_confirm_key(cid, sched_id);
    s.surface_pending
        .get(RUNNING_SCHED_CONFIRM_SCOPE)
        .and_then(|m| m.get(&key))
        .and_then(serde_json::Value::as_f64)
        .is_some_and(|armed_at| is_within_confirm_window(s.now_secs, armed_at))
}

fn prune_expired_schedule_confirms(s: &mut DesktopState) -> bool {
    let now = s.now_secs;
    let Some(map) = s.surface_pending.get_mut(RUNNING_SCHED_CONFIRM_SCOPE) else {
        return false;
    };
    let before = map.len();
    map.retain(|_, v| {
        v.as_f64()
            .is_some_and(|armed_at| is_within_confirm_window(now, armed_at))
    });
    let pruned = map.len() != before;
    if map.is_empty() {
        s.surface_pending.remove(RUNNING_SCHED_CONFIRM_SCOPE);
    }
    pruned
}

fn schedule_confirm_wake(s: &DesktopState, tx: &mut Tx) {
    let earliest = s.surface_pending.get(RUNNING_SCHED_CONFIRM_SCOPE).and_then(|m| {
        m.values()
            .filter_map(serde_json::Value::as_f64)
            .filter(|at| at.is_finite())
            .map(|at| at + DELETE_SCHEDULE_CONFIRM_SECS)
            .reduce(f64::min)
    });
    match earliest {
        Some(due) => tx.wake_at_key(RUNNING_SCHED_WAKE_KEY, due),
        None => tx.cancel_wake(RUNNING_SCHED_WAKE_KEY),
    }
}

/// Handles a press on a Running-Board schedule's Delete button:
/// - First press arms confirmation for 4 s and queues nothing.
/// - Second press within 4 s dispatches [`AppAction::CancelSchedule`].
/// - Press after > 4 s re-arms instead of deleting.
fn press_delete_schedule(
    s: &mut DesktopState,
    cid: ConversationId,
    sched_id: &str,
    tx: Option<&mut Tx>,
) -> bool {
    prune_expired_schedule_confirms(s);
    let key = schedule_confirm_key(cid, sched_id);
    let dispatched = if is_schedule_delete_armed(s, cid, sched_id) {
        if let Some(map) = s.surface_pending.get_mut(RUNNING_SCHED_CONFIRM_SCOPE) {
            map.remove(&key);
            if map.is_empty() {
                s.surface_pending.remove(RUNNING_SCHED_CONFIRM_SCOPE);
            }
        }
        if cid != 0 {
            s.dispatch(AppAction::CancelSchedule {
                id: cid,
                schedule_id: sched_id.to_string(),
            });
        }
        true
    } else {
        s.surface_pending
            .entry(RUNNING_SCHED_CONFIRM_SCOPE.to_string())
            .or_default()
            .insert(key, serde_json::json!(s.now_secs));
        false
    };
    if let Some(tx) = tx {
        schedule_confirm_wake(s, tx);
    }
    dispatched
}

impl DesktopState {
    /// Advances armed Running-Board schedule-delete confirmations on logical clock `now`,
    /// returning `true` when any expired so the caller can rebuild the UI.
    ///
    /// Wiring hook for `main.rs::poll` (outside B1-08a owned files).
    #[allow(dead_code)]
    pub(crate) fn tick_running_schedule_confirm(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now_secs = now;
        let changed = prune_expired_schedule_confirms(self);
        schedule_confirm_wake(self, tx);
        changed
    }
}

fn render_lane_header(
    key: &str,
    icon: &'static Icon,
    title: &str,
    count: usize,
    accent: Color,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(icons::svg(icon, 14.0, accent))
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        )
        .child(small_pill(
            count.to_string(),
            accent,
            accent.alpha(0.14),
            accent.alpha(0.35),
            t,
        ))
}

fn render_empty_card(key: &str, message: &str, t: &PocketTokens, k: &Kit) -> El {
    col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(12.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text(message).font(k.ty.small).color(t.faint).flow())
}

pub(super) fn render_running_board(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let now_ms = reference_now_ms(s, None);
    let win_hours = s.running_board_window_hours;
    let window_ms = (win_hours as u64).saturating_mul(3_600_000);
    let board_w = running_board_width(s);
    let narrow_header = board_w < NARROW_HEADER_WIDTH;
    let wide_search_inline = board_w >= WIDE_SEARCH_INLINE_WIDTH;
    let narrow_matrix = board_w < NARROW_MATRIX_WIDTH;
    let narrow_timeline = board_w < NARROW_TIMELINE_WIDTH;
    let search_query = running_search_query(s).to_string();
    let needle = search_query.trim().to_ascii_lowercase();
    let active_filter = running_filter(s);
    let highlighted_row = selected_timeline_row(s);
    let selected_sched = selected_schedule_key(s).map(str::to_string);

    // Search field over sessions, tasks, and schedules (P-193)
    let fallback_edit = TextEdit::new(&search_query);
    let edit_ref = s
        .surface_text_edits
        .get(RUNNING_SEARCH_KEY)
        .unwrap_or(&fallback_edit);
    let search_input = TextInput::new(edit_ref)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder("Find a session, task, or schedule")
        .leading_icon(k.glyph.search)
        .width(None)
        .height(28.0)
        .on_edit(|st: &mut DesktopState| {
            st.surface_text_edits
                .entry(RUNNING_SEARCH_KEY.to_string())
                .or_insert_with(|| TextEdit::new(""))
        });
    let mut search_row = row()
        .key("running-board-search-wrap")
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .items_center()
        .child(
            search_input
                .build(k)
                .key("running-board-search-input")
                .grow(1.0)
                .fluid(),
        );
    if !search_query.is_empty() {
        search_row = search_row.child(sheet_button(
            el().key("running-board-search-clear")
                .size(26.0, 26.0)
                .center()
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .help("Clear search")
                .child(icons::svg(&icons::CLOSE, 12.0, t.muted).a11y_hidden()),
            "Clear search",
            false,
            k,
            |st: &mut DesktopState| {
                if let Some(ed) = st.surface_text_edits.get_mut(RUNNING_SEARCH_KEY) {
                    ed.clear();
                }
            },
        ));
    }
    let search_field = search_row;

    // Header: Title, search, window selector (24h | 3d | 7d), Refresh, Close
    let mut win_seg = row()
        .key("running-win-seg")
        .padding(2.0)
        .gap(2.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);

    for (hours, label) in [(24u32, "24h"), (72u32, "3d"), (168u32, "7d")] {
        let active = win_hours == hours;
        win_seg = win_seg.child(sheet_toggle(
            el().key(format!("running-win-{label}"))
                .min_w(24.0)
                .h(24.0)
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
                .child(
                    text(label)
                        .font(if active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if active { t.text } else { t.muted }),
                ),
            label,
            None,
            active,
            k,
            move |s: &mut DesktopState| {
                s.running_board_window_hours = hours;
            },
        ));
    }

    let title_block = row()
        .key("running-board-title")
        .grow(1.0)
        .fluid()
        .gap(10.0)
        .items_center()
        .child(
            el().key("running-board-icon")
                .size(30.0, 30.0)
                .center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::PULSE, 15.0, t.brand)),
        )
        .child(
            col()
                .key("running-board-title-col")
                .grow(1.0)
                .fluid()
                .gap(1.0)
                .child(
                    text("Running Board")
                        .key("running-board-heading")
                        .font(TypeScale::chrome().section.lh(18.0))
                        .color(t.text)
                        .truncate()
                        .fluid(),
                )
                .child(
                    text("Live sessions, approvals, tasks, schedules & recent runs")
                        .key("running-board-subtitle")
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                ),
        );

    let actions_row = row()
        .key("running-board-actions")
        .gap(6.0)
        .items_center()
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

    let mut header = col()
        .key("running-board-header")
        .w_full()
        .min_w(0.0)
        .px(if narrow_header { 14.0 } else { 20.0 })
        .py(10.0)
        .gap(8.0)
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    if narrow_header {
        header = header
            .child(
                row()
                    .key("running-board-header-top")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .child(title_block)
                    .child(actions_row),
            )
            .child(
                row()
                    .key("running-board-header-sub")
                    .w_full()
                    .min_w(0.0)
                    .gaps(6.0, 8.0)
                    .items_center()
                    .flex_wrap()
                    .child(win_seg)
                    .child(
                        el().grow(1.0)
                            .flex_basis(180.0)
                            .min_w(140.0)
                            .max_w_full()
                            .child(search_field),
                    ),
            );
    } else if wide_search_inline {
        header = header.child(
            row()
                .key("running-board-header-top")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .child(title_block)
                .child(
                    el().w(240.0)
                        .min_w(160.0)
                        .shrink()
                        .child(search_field),
                )
                .child(win_seg)
                .child(actions_row),
        );
    } else {
        header = header
            .child(
                row()
                    .key("running-board-header-top")
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .items_center()
                    .child(title_block)
                    .child(win_seg)
                    .child(actions_row),
            )
            .child(
                row()
                    .key("running-board-header-sub")
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .child(el().grow(1.0).min_w(0.0).max_w_full().child(search_field)),
            );
    }

    // Collect lanes
    // Lane 1: Waiting for approval
    // A room that the person left gets no views (X-236): only the open room adds its approvals.
    let open = s
        .app
        .active_session
        .and_then(|cid| open_room(s, cid).map(|room| (cid, room)));
    struct ApprovalRow {
        approval_id: String,
        conv_id: ConversationId,
        target_conv_id: ConversationId,
        session_title: String,
        tool: String,
        subject: String,
        is_form: bool,
        owner_only: bool,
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
            let target_conv_id = if a.conversation_id != 0 {
                a.conversation_id
            } else {
                sess.id
            };
            let open_match = open.and_then(|(_, room)| {
                room.approvals.iter().find(|ra| ra.id == a.id)
            });
            let is_form = a.form == Some(true)
                || open_match.is_some_and(|ra| {
                    ra.form
                        .as_ref()
                        .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false))
                });
            let owner_only = open_match.is_some_and(|ra| ra.owner_only == Some(true));
            approval_rows.push(ApprovalRow {
                approval_id: a.id.clone(),
                conv_id: sess.id,
                target_conv_id,
                session_title: sess.display_title().to_string(),
                tool: a.tool.clone(),
                subject: if !a.subject.trim().is_empty() {
                    a.subject.clone()
                } else {
                    a.reason.clone()
                },
                is_form,
                owner_only,
            });
        }
    }
    if let Some((cid, room)) = open {
        for a in &room.approvals {
            if seen_approvals.insert(a.id.clone()) {
                let target_cid = a.conversation_id.filter(|&id| id != 0).unwrap_or(cid);
                let title = s
                    .app
                    .session_by_id(target_cid)
                    .map(|x| x.display_title().to_string())
                    .unwrap_or_else(|| room.display_title().to_string());
                let is_form = a
                    .form
                    .as_ref()
                    .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false));
                approval_rows.push(ApprovalRow {
                    approval_id: a.id.clone(),
                    conv_id: target_cid,
                    target_conv_id: target_cid,
                    session_title: title,
                    tool: a.tool.clone(),
                    subject: if !a.subject.trim().is_empty() {
                        a.subject.clone()
                    } else {
                        a.reason.clone()
                    },
                    is_form,
                    owner_only: a.owner_only == Some(true),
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
                    .iter()
                    .find(|tk| is_visible_board_task(tk))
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

    // Lane 3: Tasks grouped by kind (shell, background, extension command, other);
    // internal tasks stay hidden unless held or errored.
    struct TaskRow {
        conv_id: ConversationId,
        task_conv_id: ConversationId,
        task_id: u64,
        kind: String,
        group: TaskGroup,
        session_title: String,
        subagent: Option<String>,
        label: String,
        status: String,
    }
    let mut task_rows: Vec<TaskRow> = Vec::new();
    let mut seen_tasks: HashSet<(ConversationId, u64)> = HashSet::new();
    if let Some(rb) = &s.app.running_board {
        for rs in &rb.sessions {
            for task in &rs.tasks {
                if !is_visible_board_task(task) {
                    continue;
                }
                let task_conv_id = task.conversation_id.unwrap_or(rs.id);
                if seen_tasks.insert((task_conv_id, task.id)) {
                    let group = TaskGroup::from_kind(&task.kind);
                    task_rows.push(TaskRow {
                        conv_id: rs.id,
                        task_conv_id,
                        task_id: task.id,
                        kind: task.kind.clone(),
                        group,
                        session_title: if rs.title.trim().is_empty() {
                            format!("Session #{}", rs.id)
                        } else {
                            rs.title.clone()
                        },
                        subagent: task.subagent.clone(),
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
    if let Some((cid, room)) = open {
        for task in &room.background {
            let is_running = task.status.eq_ignore_ascii_case("running") || task.queued;
            if is_running && seen_tasks.insert((cid, task.task_id)) {
                task_rows.push(TaskRow {
                    conv_id: cid,
                    task_conv_id: cid,
                    task_id: task.task_id,
                    kind: "pocket.background".into(),
                    group: TaskGroup::Background,
                    session_title: room.display_title().to_string(),
                    subagent: None,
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
        session_cwd: Option<String>,
        text: String,
        next: u64,
        upcoming: Vec<u64>,
        repeat: Option<String>,
        has_every: bool,
        zone: String,
        by: Option<String>,
        requested_by: Option<String>,
        created_at: Option<u64>,
        runs: u32,
        skipped: u32,
        held: Option<String>,
        paused: bool,
    }
    let mut sched_rows: Vec<SchedRow> = Vec::new();
    let mut seen_sched: HashSet<(ConversationId, String)> = HashSet::new();
    if let Some(rb) = &s.app.running_board {
        for sv in &rb.schedules {
            let sched_id = sv
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let conv_id = sv
                .get("conversationId")
                .or_else(|| sv.get("session"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if sched_id.is_empty() || !seen_sched.insert((conv_id, sched_id.clone())) {
                continue;
            }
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
            let session_cwd = sv
                .get("sessionCwd")
                .and_then(|v| v.as_str())
                .filter(|x| !x.trim().is_empty())
                .map(str::to_string);
            let text_str = sv
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("Scheduled prompt")
                .to_string();
            let next = sv.get("next").and_then(|v| v.as_u64()).unwrap_or(0);
            let repeat = sv
                .get("repeat")
                .and_then(|v| v.as_str())
                .filter(|x| !x.trim().is_empty())
                .map(str::to_string);
            let has_every = sv.get("every").is_some_and(|v| !v.is_null());
            let zone = sv
                .get("zone")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let by = sv
                .get("by")
                .and_then(|v| v.as_str())
                .filter(|x| !x.trim().is_empty())
                .map(str::to_string);
            let requested_by = sv
                .get("requestedBy")
                .and_then(|v| v.as_str())
                .filter(|x| !x.trim().is_empty())
                .map(str::to_string);
            let created_at = sv.get("createdAt").and_then(|v| v.as_u64());
            let runs = sv
                .get("runs")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            let skipped = sv
                .get("skipped")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            let held = sv
                .get("held")
                .and_then(|v| v.as_str())
                .filter(|x| !x.trim().is_empty())
                .map(str::to_string);
            let paused = sv.get("paused").is_some_and(|v| !v.is_null() && v != false);
            let mut upcoming: Vec<u64> = if paused {
                Vec::new()
            } else {
                sv.get("upcoming")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_u64()).collect())
                    .unwrap_or_default()
            };
            if !paused && upcoming.is_empty() && next > 0 {
                upcoming.push(next);
            }
            sched_rows.push(SchedRow {
                conv_id,
                sched_id,
                session_title,
                session_cwd,
                text: text_str,
                next,
                upcoming,
                repeat,
                has_every,
                zone,
                by,
                requested_by,
                created_at,
                runs,
                skipped,
                held,
                paused,
            });
        }
    }
    if let Some((cid, room)) = open {
        for sc in &room.schedules {
            if seen_sched.insert((cid, sc.id.clone())) {
                let paused = sc
                    .paused
                    .as_ref()
                    .is_some_and(|v| !v.is_null() && v != false);
                let upcoming = if !paused && sc.next > 0 {
                    vec![sc.next]
                } else {
                    Vec::new()
                };
                sched_rows.push(SchedRow {
                    conv_id: cid,
                    sched_id: sc.id.clone(),
                    session_title: room.display_title().to_string(),
                    session_cwd: (!room.header.cwd.trim().is_empty())
                        .then(|| room.header.cwd.clone()),
                    text: sc.text.clone(),
                    next: sc.next,
                    upcoming,
                    repeat: sc.repeat.clone(),
                    has_every: sc.every.is_some(),
                    zone: sc.zone.clone(),
                    by: sc.by.clone(),
                    requested_by: None,
                    created_at: sc.created_at,
                    runs: sc.runs,
                    skipped: sc.skipped.unwrap_or(0),
                    held: sc.held.clone().filter(|x| !x.trim().is_empty()),
                    paused,
                });
            }
        }
    }
    sched_rows.sort_by_key(|x| x.next);

    // Build unified session matrix rows across approvals, working sessions, tasks, and schedules (P-194).
    struct MatrixSessionRow {
        id: ConversationId,
        title: String,
        folder: String,
        cwd: String,
        busy: bool,
        approvals: usize,
        approval_notes: Vec<String>,
        model: Option<String>,
        spent: f64,
        step: String,
        task_indices: Vec<usize>,
        sched_indices: Vec<usize>,
        has_held: bool,
        has_paused: bool,
        next_active_sched: u64,
    }
    let mut matrix_by_id: HashMap<ConversationId, MatrixSessionRow> = HashMap::new();
    fn ensure_matrix<'a>(
        map: &'a mut HashMap<ConversationId, MatrixSessionRow>,
        s: &DesktopState,
        cid: ConversationId,
        title: &str,
        cwd: Option<&str>,
    ) -> &'a mut MatrixSessionRow {
        let entry = map.entry(cid).or_insert_with(|| {
            let sess = s.app.session_by_id(cid);
            let resolved_cwd = cwd
                .filter(|x| !x.trim().is_empty())
                .map(str::to_string)
                .or_else(|| sess.map(|x| x.cwd.clone()))
                .unwrap_or_default();
            let resolved_title = if !title.trim().is_empty() {
                title.to_string()
            } else if let Some(sess) = sess {
                sess.display_title().to_string()
            } else {
                format!("Session #{cid}")
            };
            MatrixSessionRow {
                id: cid,
                title: resolved_title,
                folder: short_cwd_label(&resolved_cwd),
                cwd: resolved_cwd,
                busy: false,
                approvals: 0,
                approval_notes: Vec::new(),
                model: sess.and_then(|x| x.model.clone()),
                spent: sess.and_then(|x| x.spend).unwrap_or(0.0),
                step: sess
                    .and_then(|x| x.step.as_ref())
                    .map(|st| st.text.clone())
                    .unwrap_or_default(),
                task_indices: Vec::new(),
                sched_indices: Vec::new(),
                has_held: false,
                has_paused: false,
                next_active_sched: u64::MAX,
            }
        });
        if entry.cwd.is_empty()
            && let Some(c) = cwd.filter(|x| !x.trim().is_empty())
        {
            entry.cwd = c.to_string();
            entry.folder = short_cwd_label(c);
        }
        entry
    }

    if let Some(rb) = &s.app.running_board {
        for rs in &rb.sessions {
            let has_visible = rs.tasks.iter().any(is_visible_board_task);
            if rs.busy || rs.approvals > 0 || has_visible {
                let entry = ensure_matrix(&mut matrix_by_id, s, rs.id, &rs.title, Some(&rs.cwd));
                entry.busy = entry.busy || rs.busy;
                entry.approvals = entry.approvals.max(rs.approvals as usize);
                if rs.model.is_some() {
                    entry.model = rs.model.clone();
                }
                if rs.spent > entry.spent {
                    entry.spent = rs.spent;
                }
            }
        }
    }
    for wr in &working_rows {
        let entry = ensure_matrix(&mut matrix_by_id, s, wr.id, &wr.title, None);
        entry.busy = true;
        if entry.folder.is_empty() && !wr.folder.is_empty() {
            entry.folder = wr.folder.clone();
        }
        if entry.model.is_none() && wr.model.is_some() {
            entry.model = wr.model.clone();
        }
        if wr.spent > entry.spent {
            entry.spent = wr.spent;
        }
        if entry.step.is_empty() && !wr.step.is_empty() {
            entry.step = wr.step.clone();
        }
    }
    for ar in &approval_rows {
        let entry = ensure_matrix(&mut matrix_by_id, s, ar.conv_id, &ar.session_title, None);
        entry.approvals = entry.approvals.max(1);
        entry
            .approval_notes
            .push(format!("{} · {}", ar.tool, ar.subject));
    }
    for (idx, tk) in task_rows.iter().enumerate() {
        let entry = ensure_matrix(&mut matrix_by_id, s, tk.conv_id, &tk.session_title, None);
        entry.task_indices.push(idx);
        if is_task_held(&tk.status, &tk.label) {
            entry.has_held = true;
        }
    }
    for (idx, sc) in sched_rows.iter().enumerate() {
        let entry = ensure_matrix(
            &mut matrix_by_id,
            s,
            sc.conv_id,
            &sc.session_title,
            sc.session_cwd.as_deref(),
        );
        entry.sched_indices.push(idx);
        if sc.held.is_some() {
            entry.has_held = true;
        }
        if sc.paused {
            entry.has_paused = true;
        } else if sc.next > 0 {
            entry.next_active_sched = entry.next_active_sched.min(sc.next);
        }
    }

    let mut matrix_rows: Vec<MatrixSessionRow> = matrix_by_id.into_values().collect();
    matrix_rows.sort_by(|a, b| {
        b.approvals
            .cmp(&a.approvals)
            .then_with(|| b.busy.cmp(&a.busy))
            .then_with(|| (!b.task_indices.is_empty()).cmp(&(!a.task_indices.is_empty())))
            .then_with(|| a.next_active_sched.cmp(&b.next_active_sched))
            .then_with(|| a.id.cmp(&b.id))
    });

    let matches_filter = |row: &MatrixSessionRow, f: RunningFilter| -> bool {
        match f {
            RunningFilter::All => true,
            RunningFilter::Running => {
                row.busy
                    || row
                        .task_indices
                        .iter()
                        .any(|&i| task_rows[i].status.eq_ignore_ascii_case("running"))
            }
            RunningFilter::Scheduled => !row.sched_indices.is_empty(),
            RunningFilter::Approval => row.approvals > 0,
            RunningFilter::Held => row.has_held,
            RunningFilter::Paused => row.has_paused,
        }
    };
    let matches_matrix_search = |row: &MatrixSessionRow| -> bool {
        if needle.is_empty() {
            return true;
        }
        contains_ci(&row.title, &needle)
            || contains_ci(&row.folder, &needle)
            || contains_ci(&row.cwd, &needle)
            || contains_ci(&row.step, &needle)
            || row
                .model
                .as_deref()
                .is_some_and(|m| contains_ci(m, &needle))
            || row
                .approval_notes
                .iter()
                .any(|note| contains_ci(note, &needle))
            || row.task_indices.iter().any(|&i| {
                let tk = &task_rows[i];
                contains_ci(&tk.label, &needle)
                    || contains_ci(&tk.kind, &needle)
                    || tk
                        .subagent
                        .as_deref()
                        .is_some_and(|sub| contains_ci(sub, &needle))
            })
            || row.sched_indices.iter().any(|&i| {
                let sc = &sched_rows[i];
                contains_ci(&sc.text, &needle)
                    || contains_ci(&sc.sched_id, &needle)
                    || contains_ci(&sc.zone, &needle)
                    || sc
                        .repeat
                        .as_deref()
                        .is_some_and(|rep| contains_ci(rep, &needle))
                    || sc
                        .held
                        .as_deref()
                        .is_some_and(|h| contains_ci(h, &needle))
            })
    };

    let shown_matrix_indices: Vec<usize> = matrix_rows
        .iter()
        .enumerate()
        .filter(|(_, r)| matches_filter(r, active_filter) && matches_matrix_search(r))
        .map(|(i, _)| i)
        .collect();
    let shown_session_ids: HashSet<ConversationId> = shown_matrix_indices
        .iter()
        .map(|&i| matrix_rows[i].id)
        .collect();

    // Apply search and session filter chips consistently across every lane.
    let approval_rows: Vec<ApprovalRow> = approval_rows
        .into_iter()
        .filter(|ar| {
            shown_session_ids.contains(&ar.conv_id)
                && (needle.is_empty()
                    || contains_ci(&ar.session_title, &needle)
                    || contains_ci(&ar.tool, &needle)
                    || contains_ci(&ar.subject, &needle))
        })
        .collect();

    let working_rows: Vec<WorkingRow> = working_rows
        .into_iter()
        .filter(|wr| shown_session_ids.contains(&wr.id))
        .collect();

    let filtered_task_indices: Vec<usize> = task_rows
        .iter()
        .enumerate()
        .filter(|(_, tk)| {
            shown_session_ids.contains(&tk.conv_id)
                && (active_filter != RunningFilter::Held || is_task_held(&tk.status, &tk.label))
                && (needle.is_empty()
                    || contains_ci(&tk.label, &needle)
                    || contains_ci(&tk.session_title, &needle)
                    || contains_ci(&tk.kind, &needle)
                    || tk
                        .subagent
                        .as_deref()
                        .is_some_and(|sub| contains_ci(sub, &needle)))
        })
        .map(|(i, _)| i)
        .collect();

    let filtered_sched_indices: Vec<usize> = sched_rows
        .iter()
        .enumerate()
        .filter(|(_, sc)| {
            shown_session_ids.contains(&sc.conv_id)
                && (active_filter != RunningFilter::Paused || sc.paused)
                && (active_filter != RunningFilter::Held || sc.held.is_some())
                && (needle.is_empty()
                    || contains_ci(&sc.text, &needle)
                    || contains_ci(&sc.session_title, &needle)
                    || contains_ci(&sc.sched_id, &needle)
                    || contains_ci(&sc.zone, &needle)
                    || sc
                        .repeat
                        .as_deref()
                        .is_some_and(|rep| contains_ci(rep, &needle))
                    || sc
                        .held
                        .as_deref()
                        .is_some_and(|h| contains_ci(h, &needle)))
        })
        .map(|(i, _)| i)
        .collect();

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
        .filter(|x| {
            if active_filter != RunningFilter::All {
                return shown_session_ids.contains(&x.id);
            }
            if needle.is_empty() {
                return true;
            }
            shown_session_ids.contains(&x.id)
                || contains_ci(x.display_title(), &needle)
                || contains_ci(&x.cwd, &needle)
                || x.model
                    .as_deref()
                    .is_some_and(|m| contains_ci(m, &needle))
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
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .padding(if narrow_header { 14.0 } else { 20.0 })
        .gap(16.0);

    // Session filter chips bar (P-194)
    let mut filter_bar = row()
        .key("running-board-filters")
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .gaps(6.0, 6.0)
        .items_center();

    for f in RunningFilter::ALL {
        let count = matrix_rows
            .iter()
            .filter(|r| matches_filter(r, f))
            .count();
        let active = active_filter == f;
        let accent = f.accent(&t);
        let next_filter = if active && f != RunningFilter::All {
            RunningFilter::All
        } else {
            f
        };
        let chip_visual = row()
            .key(format!("running-filter-{}", f.slug()))
            .h(26.0)
            .px(10.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_pill)
            .fill(if active { t.card_raised } else { t.card })
            .border(
                1.0,
                if active {
                    accent.alpha(0.55)
                } else {
                    t.hair
                },
            )
            .hover_fill(t.card_raised)
            .child(
                text(f.label())
                    .font(if active {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(if active {
                        accent
                    } else if count == 0 {
                        t.faint
                    } else {
                        t.muted
                    }),
            )
            .child(
                text(count.to_string())
                    .font(TypeScale::chrome().badge.mono())
                    .color(if active { t.text } else { t.faint }),
            );
        filter_bar = filter_bar.child(sheet_toggle(
            chip_visual,
            format!("{} {}", f.label(), count),
            None,
            active,
            k,
            move |s: &mut DesktopState| {
                set_running_filter(s, next_filter);
            },
        ));
    }
    body = body.child(filter_bar);

    // Schedule timeline with range selector (P-195)
    if !matrix_rows.is_empty() {
        let next_active_sched = filtered_sched_indices
            .iter()
            .map(|&i| &sched_rows[i])
            .find(|sc| !sc.paused && sc.held.is_none() && sc.next > 0);
        let tl_expanded = timeline_expanded_override(s)
            .unwrap_or(shown_matrix_indices.len() <= 4 && !sched_rows.is_empty());
        let tl_title = if next_active_sched.is_some() {
            "Coming up"
        } else {
            "Timeline"
        };
        let tl_summary = match next_active_sched {
            Some(sc) => format!(
                "{} · {}",
                format_future_delta(sc.next, now_ms),
                strip_markdown_preview(&sc.text)
            ),
            None => "No upcoming runs".to_string(),
        };

        let tl_toggle = sheet_toggle(
            row()
                .key("running-tl-toggle")
                .grow(1.0)
                .fluid()
                .min_h(24.0)
                .gap(6.0)
                .items_center()
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .hover_fill(t.well)
                .child(
                    icons::svg(
                        if tl_expanded {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        13.0,
                        t.muted,
                    )
                    .a11y_hidden(),
                )
                .child(text(tl_title).font(k.ty.ui_medium).color(t.text))
                .child(
                    text(&tl_summary)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .grow(1.0)
                        .fluid(),
                ),
            format!("{tl_title} {tl_summary}"),
            None,
            tl_expanded,
            k,
            move |st: &mut DesktopState| {
                set_timeline_expanded(st, !tl_expanded);
            },
        );

        let mut tl_range_seg = row()
            .key("running-tl-range")
            .padding(2.0)
            .gap(2.0)
            .radius(t.r_control)
            .fill(t.well)
            .border(1.0, t.hair);
        for (hours, label) in [(24u32, "24h"), (72u32, "3d"), (168u32, "7d")] {
            let active = win_hours == hours;
            tl_range_seg = tl_range_seg.child(sheet_toggle(
                el().key(format!("running-tl-range-{label}"))
                    .min_w(24.0)
                    .h(24.0)
                    .px(7.0)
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
                    .child(
                        text(label)
                            .font(if active {
                                k.ty.small_medium
                            } else {
                                k.ty.small
                            })
                            .color(if active { t.text } else { t.muted }),
                    ),
                label,
                None,
                active,
                k,
                move |st: &mut DesktopState| {
                    st.running_board_window_hours = hours;
                },
            ));
        }

        let mut tl_card = col()
            .key("running-timeline")
            .w_full()
            .min_w(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(
                row()
                    .key("running-tl-head")
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(8.0)
                    .gaps(6.0, 8.0)
                    .items_center()
                    .flex_wrap()
                    .child(tl_toggle)
                    .child(tl_range_seg),
            );

        if tl_expanded {
            let span_ms = (win_hours as u64).saturating_mul(3_600_000).max(1);
            let past_ms = ((span_ms as f64) * 0.14) as u64;
            let t0 = now_ms.saturating_sub(past_ms);
            let t1 = t0.saturating_add(span_ms);

            let ticks = timeline_tick_labels(win_hours);
            let mut axis = row()
                .key("running-tl-axis")
                .grow(1.0)
                .w_full()
                .min_w(0.0)
                .h(18.0)
                .items_center();
            for tick_lbl in ticks {
                axis = axis.child(
                    el().grow(1.0).min_w(0.0).child(
                        text(*tick_lbl)
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.faint)
                            .truncate()
                            .fluid(),
                    ),
                );
            }

            let measured_axis_w = rune::memo::layout_with("running-tl-axis", |r: [f32; 4]| r[2]);
            let fallback_track_w = if narrow_timeline {
                (board_w - 64.0).clamp(80.0, 260.0)
            } else {
                (board_w - 220.0).clamp(80.0, 420.0)
            };
            let track_w = measured_axis_w.unwrap_or(fallback_track_w).max(60.0);
            let now_x = (track_w * 0.14).clamp(0.0, (track_w - 2.0).max(0.0));

            let mut grid = col()
                .key("running-tl-grid")
                .w_full()
                .min_w(0.0)
                .px(12.0)
                .py(8.0)
                .gap(6.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

            if narrow_timeline {
                grid = grid.child(axis);
            } else {
                grid = grid.child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(10.0)
                        .items_center()
                        .child(el().w(140.0).shrink().min_w(0.0))
                        .child(axis),
                );
            }

            if shown_matrix_indices.is_empty() {
                grid = grid.child(
                    text("Nothing to show here.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                );
            } else {
                let track_radius = k.ext::<pp_design::DesignTokens>().radius.tag;
                for &idx in &shown_matrix_indices {
                    let mr = &matrix_rows[idx];
                    let cid = mr.id;
                    let lit = highlighted_row == Some(cid);

                    let lane_label =
                        sheet_toggle(
                            row()
                                .key(format!("running-tl-lane-label-{cid}"))
                                .w_full()
                                .min_w(0.0)
                                .h(24.0)
                                .px(6.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_row)
                                .fill(if lit {
                                    t.card_raised
                                } else {
                                    Color::TRANSPARENT
                                })
                                .hover_fill(t.well)
                                .child(el().size(6.0, 6.0).radius(t.r_pill).fill(
                                    if mr.approvals > 0 {
                                        t.warn
                                    } else if mr.busy {
                                        t.brand
                                    } else {
                                        t.spark
                                    },
                                ))
                                .child(
                                    text(&mr.title)
                                        .font(if lit { k.ty.small_medium } else { k.ty.small })
                                        .color(if lit { t.text } else { t.muted })
                                        .truncate()
                                        .grow(1.0)
                                        .fluid(),
                                ),
                            mr.title.clone(),
                            None,
                            lit,
                            k,
                            move |st: &mut DesktopState| {
                                toggle_timeline_row(st, cid);
                            },
                        );

                    let mut track = el()
                        .key(format!("running-tl-track-{cid}"))
                        .grow(1.0)
                        .w_full()
                        .min_w(0.0)
                        .h(26.0)
                        .radius(track_radius)
                        .fill(if lit {
                            t.well
                        } else {
                            t.well.alpha(0.45)
                        })
                        .clip_rounded(track_radius)
                        .child(
                            el().absolute(0.0, 0.0)
                                .w(now_x)
                                .h(26.0)
                                .fill(t.card_raised.alpha(0.35)),
                        )
                        .child(el().absolute(now_x, 0.0).w(1.5).h(26.0).fill(t.brand));

                    if mr.busy || !mr.task_indices.is_empty() {
                        let bar_w = (now_x * 0.85).clamp(6.0, now_x.max(6.0)).min(now_x);
                        let bar_left = (now_x - bar_w).max(0.0);
                        let bar_color = if mr.approvals > 0 { t.warn } else { t.brand };
                        track = track.child(
                            el().absolute(bar_left, 10.0)
                                .w(bar_w)
                                .h(6.0)
                                .radius(t.r_pill)
                                .fill(bar_color),
                        );
                    }

                    let pin_box = 24.0f32;
                    let max_pin_x = (track_w - pin_box).max(0.0);
                    for &si in &mr.sched_indices {
                        let sc = &sched_rows[si];
                        let skey = schedule_confirm_key(sc.conv_id, &sc.sched_id);
                        let is_selected = selected_sched.as_deref() == Some(skey.as_str());
                        let is_repeat = sc.repeat.is_some() || sc.has_every;
                        let pin_color = if sc.held.is_some() {
                            t.warn
                        } else if is_repeat {
                            t.spark
                        } else {
                            t.link
                        };
                        for (occ_idx, &ts) in sc.upcoming.iter().enumerate() {
                            if ts < t0 || ts > t1 {
                                continue;
                            }
                            let frac =
                                ((ts - t0) as f64 / span_ms as f64).clamp(0.0, 1.0) as f32;
                            let pin_x = (frac * max_pin_x).clamp(0.0, max_pin_x);
                            let skey_click = skey.clone();
                            let sc_cid = sc.conv_id;
                            let dot_sz = if is_selected { 10.0 } else { 8.0 };
                            let dot_r = if is_repeat { 2.0 } else { dot_sz * 0.5 };
                            let pin_dot = el()
                                .size(dot_sz, dot_sz)
                                .radius(dot_r)
                                .fill(if is_repeat || sc.held.is_some() {
                                    pin_color
                                } else {
                                    t.card
                                })
                                .border(
                                    if is_selected { 2.0 } else { 1.5 },
                                    if is_selected { t.text } else { pin_color },
                                );
                            let when_hint = format_future_delta(ts, now_ms);
                            let sc_preview = strip_markdown_preview(&sc.text);
                            track = track.child(sheet_button(
                                el().key(format!(
                                    "running-tl-pin-{}-{}-{occ_idx}",
                                    sc.conv_id, sc.sched_id
                                ))
                                .absolute(pin_x, 1.0)
                                .size(pin_box, pin_box)
                                .center()
                                .radius(t.r_pill)
                                .hover_fill(pin_color.alpha(0.18))
                                .help(format!("{sc_preview} · {when_hint}"))
                                .child(pin_dot),
                                format!("{sc_preview} ({when_hint})"),
                                false,
                                k,
                                move |st: &mut DesktopState| {
                                    toggle_selected_schedule(st, skey_click.clone(), sc_cid);
                                },
                            ));
                        }
                    }

                    let lane_row = if narrow_timeline {
                        col()
                            .key(format!("running-tl-lane-{cid}"))
                            .w_full()
                            .min_w(0.0)
                            .gap(3.0)
                            .child(lane_label)
                            .child(track)
                    } else {
                        row()
                            .key(format!("running-tl-lane-{cid}"))
                            .w_full()
                            .min_w(0.0)
                            .gap(10.0)
                            .items_center()
                            .child(col().w(140.0).shrink().min_w(0.0).child(lane_label))
                            .child(track)
                    };
                    grid = grid.child(lane_row);
                }
            }

            let legend_item = |dot_fill: Color, dot_border: Color, radius: f32, lbl: &str| {
                row()
                    .gap(4.0)
                    .items_center()
                    .child(
                        el().size(7.0, 7.0)
                            .radius(radius)
                            .fill(dot_fill)
                            .border(1.2, dot_border),
                    )
                    .child(text(lbl).font(k.ty.small).color(t.faint))
            };
            grid = grid.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .pt(4.0)
                    .gaps(4.0, 12.0)
                    .items_center()
                    .flex_wrap()
                    .child(legend_item(t.card, t.link, 4.0, "once"))
                    .child(legend_item(t.spark, t.spark, 2.0, "repeats"))
                    .child(legend_item(t.warn, t.warn, 4.0, "held"))
                    .child(legend_item(t.brand, t.brand, 2.0, "at work"))
                    .child(legend_item(t.warn, t.warn, 2.0, "waits for you")),
            );

            tl_card = tl_card.child(grid);
        }

        body = body.child(tl_card);
    }

    // Schedule detail pane (P-195) when a schedule is selected from the timeline, matrix, or lane
    if let Some(sel_key) = selected_sched.as_deref()
        && let Some(sc) = sched_rows
            .iter()
            .find(|sc| schedule_confirm_key(sc.conv_id, &sc.sched_id) == sel_key)
    {
        let cid = sc.conv_id;
        let sid_pause = sc.sched_id.clone();
        let sid_cancel = sc.sched_id.clone();
        let next_paused = !sc.paused;
        let confirming = is_schedule_delete_armed(s, cid, &sc.sched_id);
        let repeat_label = if sc.repeat.is_some() {
            "Repeats"
        } else {
            "Goes out"
        };
        let repeat_val = sc
            .repeat
            .as_deref()
            .filter(|x| !x.is_empty())
            .unwrap_or("once");
        let next_val = if sc.paused {
            "paused".to_string()
        } else {
            format_future_delta(sc.next, now_ms)
        };
        let set_by_val =
            format_schedule_set_by(s, sc.by.as_deref(), sc.requested_by.as_deref());

        let fact_cell = |label: &str, val: String, mono: bool| {
            col()
                .min_w(90.0)
                .max_w_full()
                .fluid()
                .gap(1.0)
                .child(
                    text(label)
                        .font(TypeScale::chrome().badge.mono())
                        .color(t.faint),
                )
                .child(
                    text(val)
                        .font(if mono {
                            TypeScale::chrome().metadata
                        } else {
                            k.ty.small
                        })
                        .color(t.text)
                        .flow(),
                )
        };

        let mut facts = row()
            .w_full()
            .min_w(0.0)
            .gaps(8.0, 16.0)
            .flex_wrap()
            .child(fact_cell(repeat_label, repeat_val.to_string(), false))
            .child(fact_cell("Next", next_val, false));
        if !sc.zone.is_empty() {
            facts = facts.child(fact_cell("Zone", sc.zone.clone(), false));
        }
        facts = facts.child(fact_cell("Set by", set_by_val, false));
        if let Some(created) = sc.created_at
            && now_ms > 0
            && created > 0
        {
            facts = facts.child(fact_cell("Set up", relative_age(created, now_ms), false));
        }
        if sc.has_every || sc.runs > 0 {
            let runs_str = format!(
                "{} {}",
                sc.runs,
                if sc.runs == 1 { "time" } else { "times" }
            );
            facts = facts.child(fact_cell("Went out", runs_str, false));
        }
        if sc.skipped > 0 {
            facts = facts.child(fact_cell("Skipped", format!("{}×", sc.skipped), false));
        }
        facts = facts.child(fact_cell("Id", sc.sched_id.clone(), true));

        let delete_label = if confirming { "Delete?" } else { "Delete" };
        let delete_a11y = if confirming {
            format!("Delete? Confirm deleting schedule {}", sc.sched_id)
        } else {
            format!("Delete schedule {}", sc.sched_id)
        };
        let detail_delete_btn = kit_focus_ring(
            el().key("running-detail-delete-btn")
                .h(26.0)
                .px(10.0)
                .center()
                .radius(t.r_row)
                .fill(if confirming { t.err_soft } else { t.well })
                .border(
                    1.0,
                    if confirming {
                        t.err.alpha(0.55)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if confirming {
                    t.err.alpha(0.24)
                } else {
                    t.err_soft
                })
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .focusable(true)
                .press_on_return()
                .label(delete_a11y)
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    if press_delete_schedule(st, cid, &sid_cancel, Some(tx)) {
                        clear_selected_schedule(st);
                    }
                })
                .child(text(delete_label).font(k.ty.small_medium).color(t.err)),
            k,
        );

        let mut detail_pane = col()
            .key("running-schedule-detail")
            .w_full()
            .min_w(0.0)
            .px(14.0)
            .py(12.0)
            .gap(10.0)
            .radius(t.r_card)
            .fill(t.card_raised)
            .border(1.0, t.spark.alpha(0.45))
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .child(sheet_button(
                        row()
                            .key("running-detail-open-session")
                            .grow(1.0)
                            .fluid()
                            .min_h(24.0)
                            .gap(6.0)
                            .items_center()
                            .px(4.0)
                            .py(2.0)
                            .radius(t.r_row)
                            .hover_fill(t.well)
                            .child(icons::svg(&icons::CLOCK, 14.0, t.spark).a11y_hidden())
                            .child(
                                text(&sc.session_title)
                                    .font(k.ty.ui_medium)
                                    .color(t.text)
                                    .truncate()
                                    .grow(1.0)
                                    .fluid(),
                            ),
                        sc.session_title.clone(),
                        false,
                        k,
                        move |st: &mut DesktopState| {
                            if cid != 0 {
                                st.switch_to_session(cid);
                            }
                        },
                    ))
                    .child(sheet_button(
                        el().key("running-detail-close")
                            .size(26.0, 26.0)
                            .center()
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .hover_fill(t.well)
                            .help("Close details")
                            .child(icons::svg(&icons::CLOSE, 12.5, t.muted).a11y_hidden()),
                        "Close details",
                        false,
                        k,
                        clear_selected_schedule,
                    )),
            );

        if sc.paused {
            detail_pane = detail_pane.child(
                el().w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text("Paused — sends nothing until resumed.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
            );
        }
        if let Some(held_raw) = sc.held.as_deref() {
            let why = format_schedule_held_why(s, held_raw, sc.by.as_deref());
            detail_pane = detail_pane.child(
                el().w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.42))
                    .child(
                        text(format!("Held: {why}. Cancels at run time unless resolved."))
                            .font(k.ty.small)
                            .color(t.warn)
                            .flow(),
                    ),
            );
        }

        detail_pane = detail_pane
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text(&sc.text).font(k.ty.ui).color(t.text).flow()),
            )
            .child(facts);

        if sc.upcoming.len() > 1 {
            let mut up_row = row()
                .w_full()
                .min_w(0.0)
                .gaps(4.0, 6.0)
                .items_center()
                .flex_wrap();
            for &ts in sc.upcoming.iter().take(5) {
                up_row = up_row.child(small_pill(
                    format_future_delta(ts, now_ms),
                    t.spark,
                    t.spark.alpha(0.14),
                    t.spark.alpha(0.35),
                    &t,
                ));
            }
            detail_pane = detail_pane.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        text("COMING UP")
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.faint),
                    )
                    .child(up_row),
            );
        }

        let pause_lbl = if sc.paused { "Resume" } else { "Pause" };
        detail_pane = detail_pane.child(
            row()
                .w_full()
                .min_w(0.0)
                .gaps(6.0, 8.0)
                .items_center()
                .flex_wrap()
                .child(sheet_button(
                    el().key("running-detail-open-btn")
                        .h(26.0)
                        .px(10.0)
                        .center()
                        .radius(t.r_row)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .hover_fill(t.well)
                        .child(text("Open session").font(k.ty.small_medium).color(t.text)),
                    "Open session",
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        if cid != 0 {
                            st.switch_to_session(cid);
                        }
                    },
                ))
                .child(sheet_button(
                    el().key("running-detail-pause-btn")
                        .h(26.0)
                        .px(10.0)
                        .center()
                        .radius(t.r_row)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .hover_fill(t.well)
                        .child(text(pause_lbl).font(k.ty.small_medium).color(t.muted)),
                    pause_lbl,
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        if cid != 0 {
                            st.dispatch(AppAction::PauseSchedule {
                                id: cid,
                                schedule_id: sid_pause.clone(),
                                paused: next_paused,
                            });
                        }
                    },
                ))
                .child(detail_delete_btn),
        );

        body = body.child(detail_pane);
    }

    // Session matrix (P-194): unified view per session (Session | Status | Now & schedule)
    let mut matrix_sec = col()
        .key("running-matrix")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(render_lane_header(
            "running-matrix-hdr",
            &icons::LAYERS,
            "Sessions",
            shown_matrix_indices.len(),
            t.brand,
            &t,
            k,
        ));

    if shown_matrix_indices.is_empty() {
        let empty_msg = if matrix_rows.is_empty() {
            "All quiet — nothing runs, and nothing is scheduled."
        } else {
            "Nothing matches."
        };
        matrix_sec = matrix_sec.child(render_empty_card(
            "running-matrix-empty",
            empty_msg,
            &t,
            k,
        ));
    } else {
        if !narrow_matrix {
            matrix_sec = matrix_sec.child(
                row()
                    .key("running-matrix-head")
                    .w_full()
                    .min_w(0.0)
                    .px(12.0)
                    .py(4.0)
                    .gap(12.0)
                    .items_center()
                    .child(
                        text("SESSION")
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.faint)
                            .w(210.0)
                            .shrink()
                            .min_w(0.0),
                    )
                    .child(
                        text("STATUS")
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.faint)
                            .w(120.0)
                            .shrink()
                            .min_w(0.0),
                    )
                    .child(
                        text("NOW & SCHEDULE")
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.faint)
                            .grow(1.0)
                            .fluid(),
                    ),
            );
        }

        for &idx in &shown_matrix_indices {
            let mr = &matrix_rows[idx];
            let cid = mr.id;
            let lit = highlighted_row == Some(cid);

            let mut who_col = col()
                .grow(1.0)
                .fluid()
                .gap(2.0)
                .child(
                    text(&mr.title)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate()
                        .fluid(),
                );
            if !mr.folder.is_empty() {
                who_col = who_col.child(
                    text(&mr.folder)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            }
            let session_open_label = if mr.folder.is_empty() {
                mr.title.clone()
            } else {
                format!("{} {}", mr.title, mr.folder)
            };
            let session_cell = sheet_button(
                who_col
                    .key(format!("running-matrix-open-{cid}"))
                    .min_h(24.0)
                    .radius(t.r_row)
                    .px(4.0)
                    .py(2.0)
                    .hover_fill(t.well),
                session_open_label,
                false,
                k,
                move |s: &mut DesktopState| s.switch_to_session(cid),
            );

            let mut status_cell = row()
                .key(format!("running-matrix-row-{cid}-status"))
                .w_full()
                .min_w(0.0)
                .gaps(4.0, 5.0)
                .items_center()
                .flex_wrap();
            if mr.approvals > 0 {
                let lbl = if mr.approvals > 1 {
                    format!("{} waiting", mr.approvals)
                } else {
                    "Needs approval".to_string()
                };
                status_cell = status_cell.child(small_pill(
                    lbl,
                    t.warn,
                    t.warn_soft,
                    t.warn.alpha(0.42),
                    &t,
                ));
            }
            if mr.has_held {
                status_cell = status_cell.child(small_pill(
                    "Held".to_string(),
                    t.warn,
                    t.warn_soft,
                    t.warn.alpha(0.42),
                    &t,
                ));
            }
            if mr.busy {
                status_cell = status_cell.child(small_pill(
                    "Working".to_string(),
                    t.brand,
                    t.brand_soft,
                    t.brand.alpha(0.38),
                    &t,
                ));
                status_cell = status_cell.child(sheet_button(
                    el().key(format!("running-matrix-stop-{cid}"))
                        .min_w(24.0)
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(t.r_row)
                        .fill(t.err_soft)
                        .border(1.0, t.err.alpha(0.40))
                        .hover_fill(t.err.alpha(0.22))
                        .child(text("Stop").font(k.ty.small_medium).color(t.err)),
                    format!("Stop {}", mr.title),
                    false,
                    k,
                    move |s: &mut DesktopState| {
                        s.dispatch(AppAction::Abort(cid));
                    },
                ));
            } else if !mr.sched_indices.is_empty() {
                let has_active_sched = mr.sched_indices.iter().any(|&si| !sched_rows[si].paused);
                if has_active_sched {
                    status_cell = status_cell.child(small_pill(
                        "Scheduled".to_string(),
                        t.spark,
                        t.spark.alpha(0.14),
                        t.spark.alpha(0.35),
                        &t,
                    ));
                } else if mr.has_paused {
                    status_cell = status_cell.child(small_pill(
                        "Paused".to_string(),
                        t.muted,
                        t.well,
                        t.hair,
                        &t,
                    ));
                }
            } else if mr.approvals == 0 && !mr.has_held {
                status_cell = status_cell.child(small_pill(
                    "Pending".to_string(),
                    t.muted,
                    t.well,
                    t.hair,
                    &t,
                ));
            }

            let mut detail_cell = col()
                .key(format!("running-matrix-row-{cid}-detail"))
                .grow(1.0)
                .fluid()
                .gap(4.0);
            if !mr.step.is_empty() {
                detail_cell = detail_cell.child(
                    text(strip_markdown_preview(&mr.step))
                        .font(TypeScale::chrome().keycap)
                        .color(t.faint)
                        .truncate()
                        .fluid(),
                );
            }
            for &ti in &mr.task_indices {
                let tk = &task_rows[ti];
                let task_cid = tk.task_conv_id;
                let tid = tk.task_id;
                let preview = strip_markdown_preview(&tk.label);
                let label_line = match tk.subagent.as_deref().filter(|x| !x.trim().is_empty()) {
                    Some(sub) => format!("{sub}: {preview}"),
                    None => preview,
                };
                let task_btn_label = if tk.status.trim().is_empty() {
                    label_line.clone()
                } else {
                    format!("{label_line} {}", tk.status)
                };
                detail_cell = detail_cell.child(sheet_button(
                    row()
                        .key(format!("running-matrix-task-{cid}-{task_cid}-{tid}"))
                        .w_full()
                        .min_w(0.0)
                        .min_h(24.0)
                        .gap(6.0)
                        .items_center()
                        .px(6.0)
                        .py(3.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .hover_fill(t.card_raised)
                        .child(
                            text(&label_line)
                                .font(TypeScale::chrome().metadata.lh(14.5))
                                .color(t.text)
                                .truncate()
                                .grow(1.0)
                                .fluid(),
                        )
                        .child(small_pill(
                            tk.status.clone(),
                            tk.group.accent(&t),
                            tk.group.accent(&t).alpha(0.14),
                            tk.group.accent(&t).alpha(0.35),
                            &t,
                        )),
                    task_btn_label,
                    false,
                    k,
                    move |s: &mut DesktopState| s.switch_to_session(task_cid),
                ));
            }
            for &si in &mr.sched_indices {
                let sc = &sched_rows[si];
                let sc_cid = sc.conv_id;
                let when_lbl = if sc.paused {
                    "Paused".to_string()
                } else if sc.held.is_some() {
                    "Held".to_string()
                } else {
                    format_future_delta(sc.next, now_ms)
                };
                let sc_preview = strip_markdown_preview(&sc.text);
                let sched_btn_label = format!("{sc_preview} {when_lbl}");
                let skey = schedule_confirm_key(sc_cid, &sc.sched_id);
                let is_selected = selected_sched.as_deref() == Some(skey.as_str());
                detail_cell = detail_cell.child(sheet_button(
                    row()
                        .key(format!("running-matrix-sched-{sc_cid}-{}", sc.sched_id))
                        .w_full()
                        .min_w(0.0)
                        .min_h(24.0)
                        .gap(6.0)
                        .items_center()
                        .px(6.0)
                        .py(3.0)
                        .radius(t.r_row)
                        .fill(if is_selected { t.card_raised } else { t.well })
                        .border(
                            1.0,
                            if is_selected {
                                t.spark.alpha(0.50)
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .hover_fill(t.card_raised)
                        .child(
                            text(&sc_preview)
                                .font(k.ty.small)
                                .color(t.text)
                                .truncate()
                                .grow(1.0)
                                .fluid(),
                        )
                        .child(small_pill(
                            when_lbl,
                            if sc.paused {
                                t.muted
                            } else if sc.held.is_some() {
                                t.warn
                            } else {
                                t.spark
                            },
                            if sc.paused {
                                t.card
                            } else if sc.held.is_some() {
                                t.warn_soft
                            } else {
                                t.spark.alpha(0.14)
                            },
                            if sc.paused {
                                t.hair
                            } else if sc.held.is_some() {
                                t.warn.alpha(0.42)
                            } else {
                                t.spark.alpha(0.35)
                            },
                            &t,
                        )),
                    sched_btn_label,
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        toggle_selected_schedule(st, skey.clone(), sc_cid);
                    },
                ));
            }
            let mut foot_parts = Vec::new();
            if let Some(m) = mr.model.as_deref().filter(|x| !x.is_empty()) {
                foot_parts.push(m.to_string());
            }
            if mr.spent >= 0.01 {
                foot_parts.push(format!("${:.2} spent", mr.spent));
            }
            if !foot_parts.is_empty() {
                detail_cell = detail_cell.child(
                    text(foot_parts.join(" · "))
                        .font(TypeScale::chrome().keycap)
                        .color(t.faint)
                        .truncate()
                        .fluid(),
                );
            }

            let row_border = if lit { t.brand.alpha(0.55) } else { t.hair };
            let matrix_row_body = if narrow_matrix {
                col()
                    .key(format!("running-matrix-row-{cid}-narrow"))
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .child(
                        row()
                            .key(format!("running-matrix-row-{cid}-narrow-head"))
                            .w_full()
                            .min_w(0.0)
                            .gap(8.0)
                            .items_center()
                            .flex_wrap()
                            .child(session_cell)
                            .child(status_cell),
                    )
                    .child(detail_cell)
            } else {
                row()
                    .key(format!("running-matrix-row-{cid}-wide"))
                    .w_full()
                    .min_w(0.0)
                    .gap(12.0)
                    .items_start()
                    .child(
                        col()
                            .key(format!("running-matrix-row-{cid}-wide-session"))
                            .w(210.0)
                            .shrink()
                            .min_w(0.0)
                            .child(session_cell),
                    )
                    .child(
                        col()
                            .key(format!("running-matrix-row-{cid}-wide-status"))
                            .w(120.0)
                            .shrink()
                            .min_w(0.0)
                            .child(status_cell),
                    )
                    .child(detail_cell)
            };
            let matrix_row_el = col()
                .key(format!("running-matrix-row-{cid}"))
                .w_full()
                .min_w(0.0)
                .px(12.0)
                .py(10.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, row_border)
                .child(matrix_row_body);
            matrix_sec = matrix_sec.child(matrix_row_el);
        }
    }

    // Render Waiting for approval lane (if non-empty, place at top for urgency)
    if !approval_rows.is_empty() {
        let mut lane = col()
            .key("running-lane-approvals")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(render_lane_header(
                "running-lane-approvals-hdr",
                &icons::ALERT,
                "Waiting for approval",
                approval_rows.len(),
                t.warn,
                &t,
                k,
            ));

        // T-114 (SK-A04): never offer one-click Allow on a truncated Running board approval
        // preview; a press on the row or Open opens the full approval review in the session.
        // Deny/Decline reuses the team bar's steering check (`can_steer`).
        let steer = can_steer(s);
        let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
        for ar in approval_rows {
            let aid_d = ar.approval_id.clone();
            let target_cid = ar.target_conv_id;
            let can_deny = steer && !(ar.owner_only && !is_owner);
            let deny_label = if ar.is_form { "Decline" } else { "Deny" };
            let preview_line = format!("{} · {}", ar.tool, ar.subject);
            let review_a11y = format!("{} {preview_line}", ar.session_title);
            let open_help = if ar.is_form {
                "Open session to answer the question"
            } else {
                "Open session to review the full command and decide"
            };

            let mut appr_row = row()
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
                .child(sheet_button(
                    col()
                        .key(format!("running-appr-review-{}", ar.approval_id))
                        .grow(1.0)
                        .fluid()
                        .min_h(24.0)
                        .gap(2.0)
                        .help(open_help)
                        .child(
                            text(&ar.session_title)
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .truncate()
                                .fluid(),
                        )
                        .child(
                            text(&preview_line)
                                .font(TypeScale::chrome().metadata)
                                .color(t.warn)
                                .truncate()
                                .fluid(),
                        ),
                    review_a11y,
                    false,
                    k,
                    move |st: &mut DesktopState| st.switch_to_session(target_cid),
                ));

            if can_deny {
                appr_row = appr_row.child(sheet_button(
                    el().key(format!("running-appr-deny-{}", ar.approval_id))
                        .min_w(24.0)
                        .h(24.0)
                        .px(8.0)
                        .center()
                        .radius(t.r_row)
                        .fill(t.err_soft)
                        .border(1.0, t.err.alpha(0.45))
                        .hover_fill(t.err.alpha(0.24))
                        .child(text(deny_label).font(k.ty.small_medium).color(t.err)),
                    format!("{deny_label} {}", ar.session_title),
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::RespondApprovalWithValues {
                            id: aid_d.clone(),
                            allow: false,
                            values: None,
                        });
                    },
                ));
            }

            appr_row = appr_row.child(sheet_button(
                row()
                    .key(format!("running-appr-open-{}", ar.approval_id))
                    .min_w(24.0)
                    .h(24.0)
                    .px(8.0)
                    .gap(4.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.brand_fill)
                    .border(1.0, t.brand_fill)
                    .hover_fill(t.brand_fill_hover)
                    .help(open_help)
                    .child(text("Open").font(k.ty.small_medium).color(t.brand_fill_ink))
                    .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.brand_fill_ink).a11y_hidden()),
                format!("Open {}", ar.session_title),
                false,
                k,
                move |st: &mut DesktopState| st.switch_to_session(target_cid),
            ));

            lane = lane.child(appr_row);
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
            "running-lane-working-hdr",
            &icons::PULSE,
            "Working now",
            working_rows.len(),
            t.brand,
            &t,
            k,
        ));

    if working_rows.is_empty() {
        working_lane = working_lane.child(render_empty_card(
            "running-lane-working-empty",
            "No sessions are actively generating right now.",
            &t,
            k,
        ));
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

            let meta_line = meta_parts.join(" · ");
            let step_preview = strip_markdown_preview(&wr.step);
            let mut working_name_parts: Vec<&str> = vec![wr.title.as_str()];
            if !meta_line.is_empty() {
                working_name_parts.push(meta_line.as_str());
            }
            if !step_preview.is_empty() {
                working_name_parts.push(step_preview.as_str());
            }
            let working_a11y = working_name_parts.join(" ");

            let mut info_col = col()
                .key(format!("running-working-open-{cid}"))
                .grow(1.0)
                .fluid()
                .min_h(24.0)
                .gap(2.0)
                .px(4.0)
                .py(2.0)
                .radius(t.r_row)
                .hover_fill(t.well)
                .child(
                    text(&wr.title)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate()
                        .fluid(),
                )
                .child(
                    text(&meta_line)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            if !step_preview.is_empty() {
                info_col = info_col.child(
                    text(&step_preview)
                        .font(TypeScale::chrome().keycap)
                        .color(t.faint)
                        .truncate()
                        .fluid(),
                );
            }
            let info_btn = sheet_button(
                info_col,
                working_a11y,
                false,
                k,
                move |s: &mut DesktopState| s.switch_to_session(cid),
            );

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
                    .child(info_btn)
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

    // Render Active Tasks lanes grouped by kind (Shell, Background, Extension commands, Other)
    if filtered_task_indices.is_empty() {
        let bg_empty = col()
            .key("running-lane-bg")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(render_lane_header(
                "running-lane-bg-hdr",
                &icons::TERMINAL,
                "Background jobs",
                0,
                t.link,
                &t,
                k,
            ))
            .child(render_empty_card(
                "running-lane-bg-empty",
                "No active commands or background tasks.",
                &t,
                k,
            ));
        body = body.child(bg_empty);
    } else {
        for group in TaskGroup::ALL {
            let group_items: Vec<&TaskRow> = filtered_task_indices
                .iter()
                .map(|&i| &task_rows[i])
                .filter(|r| r.group == group)
                .collect();
            if group_items.is_empty() {
                continue;
            }
            let accent = group.accent(&t);
            let mut lane = col()
                .key(group.lane_key())
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(render_lane_header(
                    &format!("{}-hdr", group.lane_key()),
                    group.icon(),
                    group.title(),
                    group_items.len(),
                    accent,
                    &t,
                    k,
                ));

            for task in group_items {
                let cid = task.conv_id;
                let task_cid = task.task_conv_id;
                let tid = task.task_id;
                let kind_stop = task.kind.clone();
                let slug = group.slug();
                let pill_color = if is_task_errored(&task.status) {
                    t.err
                } else if is_task_held(&task.status, &task.label) {
                    t.warn
                } else {
                    accent
                };
                let task_label_preview = strip_markdown_preview(&task.label);
                let sub_line = match task.subagent.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(sub) => format!("{sub} · {}", task.session_title),
                    None => task.session_title.clone(),
                };
                let open_a11y = format!("{task_label_preview} {sub_line}");

                lane = lane.child(
                    row()
                        .key(format!("running-task-{slug}-{cid}-{tid}"))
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
                        .child(sheet_button(
                            col()
                                .key(format!("running-task-open-{slug}-{cid}-{tid}"))
                                .grow(1.0)
                                .fluid()
                                .min_h(24.0)
                                .gap(2.0)
                                .child(
                                    text(&task_label_preview)
                                        .font(TypeScale::chrome().small_medium.mono().lh(15.0))
                                        .color(t.text)
                                        .truncate()
                                        .fluid(),
                                )
                                .child(
                                    text(sub_line)
                                        .font(k.ty.small)
                                        .color(t.muted)
                                        .truncate()
                                        .fluid(),
                                ),
                            open_a11y,
                            false,
                            k,
                            move |s: &mut DesktopState| s.switch_to_session(task_cid),
                        ))
                        .child(small_pill(
                            task.status.clone(),
                            pill_color,
                            pill_color.alpha(0.14),
                            pill_color.alpha(0.35),
                            &t,
                        ))
                        .child(action_chip(
                            format!("running-task-stop-{slug}-{cid}-{tid}"),
                            "Stop",
                            t.err,
                            t.err_soft,
                            t.err.alpha(0.40),
                            t.err.alpha(0.22),
                            &t,
                            k,
                            move |s: &mut DesktopState| {
                                s.send_command(BackendCommand::StopTask {
                                    conv_id: task_cid,
                                    kind: kind_stop.clone(),
                                    task_id: tid,
                                });
                            },
                        )),
                );
            }
            body = body.child(lane);
        }
    }

    // Render Upcoming Schedules lane
    let mut sched_lane = col()
        .key("running-lane-schedules")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(render_lane_header(
            "running-lane-schedules-hdr",
            &icons::CLOCK,
            "Upcoming schedules",
            filtered_sched_indices.len(),
            t.spark,
            &t,
            k,
        ));

    if filtered_sched_indices.is_empty() {
        sched_lane = sched_lane.child(render_empty_card(
            "running-lane-schedules-empty",
            "No upcoming scheduled runs.",
            &t,
            k,
        ));
    } else {
        for &sc_idx in &filtered_sched_indices {
            let sc = &sched_rows[sc_idx];
            let cid = sc.conv_id;
            let sid_pause = sc.sched_id.clone();
            let sid_cancel = sc.sched_id.clone();
            let next_paused = !sc.paused;
            let confirming = is_schedule_delete_armed(s, cid, &sc.sched_id);
            let when_txt = if sc.paused {
                "paused".to_string()
            } else if sc.held.is_some() {
                "held".to_string()
            } else {
                format_future_delta(sc.next, now_ms)
            };

            let mut sub_txt = sc.session_title.clone();
            if let Some(rep) = sc.repeat.as_deref().filter(|x| !x.is_empty()) {
                sub_txt.push_str(&format!(" · {rep}"));
            }

            let delete_label = if confirming { "Delete?" } else { "Delete" };
            let delete_a11y = if confirming {
                format!("Delete? Confirm deleting schedule {}", sc.sched_id)
            } else {
                format!("Delete schedule {}", sc.sched_id)
            };
            let delete_help = if confirming {
                "Press again within 4 s to delete this schedule"
            } else {
                "Delete this schedule (press twice to confirm)"
            };

            let delete_btn = kit_focus_ring(
                el().key(format!("running-sched-cancel-{cid}-{}", sc.sched_id))
                    .min_w(24.0)
                    .h(24.0)
                    .px(8.0)
                    .center()
                    .radius(t.r_row)
                    .fill(if confirming { t.err_soft } else { t.well })
                    .border(
                        1.0,
                        if confirming {
                            t.err.alpha(0.55)
                        } else {
                            t.hair
                        },
                    )
                    .hover_fill(if confirming {
                        t.err.alpha(0.24)
                    } else {
                        t.err_soft
                    })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .role("button")
                    .focusable(true)
                    .press_on_return()
                    .label(delete_a11y)
                    .help(delete_help)
                    .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
                        press_delete_schedule(s, cid, &sid_cancel, Some(tx));
                    })
                    .child(text(delete_label).font(k.ty.small_medium).color(t.err)),
                k,
            );

            let skey_lane = schedule_confirm_key(cid, &sc.sched_id);
            let sc_lane_preview = strip_markdown_preview(&sc.text);
            let sched_lane_a11y = format!("{sc_lane_preview} {when_txt}");
            sched_lane = sched_lane.child(
                col()
                    .key(format!("running-sched-{cid}-{}", sc.sched_id))
                    .w_full()
                    .min_w(0.0)
                    .px(14.0)
                    .py(9.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(
                        1.0,
                        if selected_sched.as_deref() == Some(skey_lane.as_str()) {
                            t.spark.alpha(0.50)
                        } else {
                            t.hair
                        },
                    )
                    .hover_fill(t.card_raised)
                    .child(sheet_button(
                        row()
                            .key(format!("running-sched-select-{cid}-{}", sc.sched_id))
                            .w_full()
                            .min_w(0.0)
                            .min_h(24.0)
                            .gap(8.0)
                            .items_center()
                            .child(
                                text(&sc_lane_preview)
                                    .font(k.ty.ui)
                                    .color(t.text)
                                    .truncate()
                                    .grow(1.0)
                                    .fluid(),
                            )
                            .child(small_pill(
                                when_txt,
                                if sc.paused {
                                    t.muted
                                } else if sc.held.is_some() {
                                    t.warn
                                } else {
                                    t.spark
                                },
                                if sc.paused {
                                    t.well
                                } else if sc.held.is_some() {
                                    t.warn_soft
                                } else {
                                    t.spark.alpha(0.14)
                                },
                                if sc.paused {
                                    t.hair
                                } else if sc.held.is_some() {
                                    t.warn.alpha(0.42)
                                } else {
                                    t.spark.alpha(0.35)
                                },
                                &t,
                            )),
                        sched_lane_a11y,
                        false,
                        k,
                        move |st: &mut DesktopState| {
                            toggle_selected_schedule(st, skey_lane.clone(), cid);
                        },
                    ))
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(8.0)
                            .items_center()
                            .flex_wrap()
                            .child(
                                text(sub_txt)
                                    .font(k.ty.small)
                                    .color(t.muted)
                                    .truncate()
                                    .grow(1.0)
                                    .fluid(),
                            )
                            .child(action_chip(
                                format!("running-sched-pause-{cid}-{}", sc.sched_id),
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
                            .child(delete_btn),
                    ),
            );
        }
    }
    body = body.child(sched_lane);
    body = body.child(matrix_sec);

    // Render Recent Runs timeline lane
    let mut recent_lane = col()
        .key("running-lane-recent")
        .w_full()
        .min_w(0.0)
        .gap(7.0)
        .child(render_lane_header(
            "running-lane-recent-hdr",
            &icons::CHECK,
            &format!("Recent runs ({}h)", win_hours),
            recent_runs.len(),
            t.ok,
            &t,
            k,
        ));

    if recent_runs.is_empty() {
        recent_lane = recent_lane.child(render_empty_card(
            "running-lane-recent-empty",
            "No runs recorded in this time window.",
            &t,
            k,
        ));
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

            let mut recent_name_parts: Vec<String> = vec![sess.display_title().to_string()];
            if !age.is_empty() {
                recent_name_parts.push(age.clone());
            }
            let mut top_row = row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(
                    text(sess.display_title())
                        .key(format!("running-recent-title-{cid}"))
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate()
                        .grow(1.0)
                        .fluid(),
                );
            if !age.is_empty() {
                top_row = top_row.child(text(age).font(TypeScale::chrome().keycap).color(t.faint));
            }

            let mut meta_row = row()
                .w_full()
                .min_w(0.0)
                .gaps(4.0, 8.0)
                .items_center()
                .flex_wrap();
            let folder = sess.folder_basename();
            if !folder.is_empty() {
                recent_name_parts.push(folder.to_string());
                meta_row = meta_row.child(
                    text(folder)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            }
            if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
                recent_name_parts.push(model.to_string());
                meta_row = meta_row.child(model_badge(model.to_string(), false, &t));
            }
            if let Some(sp) = sess.spend.filter(|&x| x >= 0.01) {
                let spend_str = format!("${sp:.2}");
                recent_name_parts.push(spend_str.clone());
                meta_row = meta_row.child(
                    text(spend_str)
                        .font(TypeScale::chrome().keycap)
                        .color(t.muted),
                );
            }
            let recent_a11y = recent_name_parts.join(" ");

            let card = sheet_button(
                row()
                    .key(format!("running-recent-{cid}"))
                    .w_full()
                    .min_w(0.0)
                    .min_h(24.0)
                    .px(12.0)
                    .py(8.0)
                    .gap(9.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .hover_fill(t.card_raised)
                    .child(
                        el().size(18.0, 18.0)
                            .center()
                            .child(work_state_icon(state, 13.5, &t)),
                    )
                    .child(col().grow(1.0).fluid().gap(3.0).child(top_row).child(meta_row)),
                recent_a11y,
                false,
                k,
                move |s: &mut DesktopState| s.switch_to_session(cid),
            );

            recent_lane = recent_lane.child(card);
        }
    }
    body = body.child(recent_lane);

    col()
        .key("workspace-board-running")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .min_w(0.0)
        .child(header)
        .child(body.pocket_scroll_bar(k))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{RunningBoard, RunningBoardSession, RunningBoardTask, SessionListItem};
    use pp_state::{AppAction, InspectorTab};
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::{DesktopState, WorkspaceBoard};
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::BackendCommand;

    fn run_board(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        rt
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(c) = rx.try_recv() {
            out.push(c);
        }
        out
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_text_containing(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn element_text_inside(rt: &Runtime<DesktopState>, container_key: &str) -> String {
        let all = rt.elements();
        let Some(root_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(container_key))
        else {
            return String::new();
        };
        let mut parts = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == root_idx {
                    inside = true;
                    break;
                }
                cur = all[i].parent;
            }
            if inside && let Some(txt) = &e.text {
                parts.push(txt.as_str());
            }
        }
        parts.join(" ")
    }

    fn state_with_internal_tasks(stall_status: &str, courier_label: &str) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.app.rooms.clear();
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![RunningBoardSession {
                id: 101,
                title: "Audit session".into(),
                busy: false,
                approvals: 0,
                cwd: "/repo/app".into(),
                model: Some("faux-1".into()),
                spent: 0.1,
                tasks: vec![
                    RunningBoardTask {
                        id: 1,
                        kind: "pocket.subagent-stall-watch".into(),
                        label: "watching subagents for work with no progress".into(),
                        status: stall_status.into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 2,
                        kind: "pocket.linked-stall-watch".into(),
                        label: "watching linked sessions for work with no progress".into(),
                        status: "sleeping".into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 3,
                        kind: "pocket.subagent-reporter".into(),
                        label: "waiting for a subagent's answer".into(),
                        status: "running".into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 4,
                        kind: "pocket.subagent-courier".into(),
                        label: courier_label.into(),
                        status: "sleeping".into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                ],
            }],
            schedules: vec![],
        });
        st
    }

    #[test]
    fn b108a_p196_internal_task_hidden_unless_held_or_errored() {
        let normal_courier = "taking subagents' reports to Pi at its next pause";
        let rt = run_board(
            state_with_internal_tasks("sleeping", normal_courier),
            (1280.0, 800.0),
        );
        assert!(
            !has_text_containing(&rt, "watching subagents"),
            "sleeping pocket.subagent-stall-watch must be hidden"
        );
        assert!(
            !has_text_containing(&rt, "watching linked sessions"),
            "sleeping pocket.linked-stall-watch must be hidden"
        );
        assert!(
            !has_text_containing(&rt, "waiting for a subagent"),
            "healthy pocket.subagent-reporter must be hidden"
        );
        assert!(
            !has_text_containing(&rt, "taking subagents' reports"),
            "healthy pocket.subagent-courier must be hidden"
        );

        // Held internal task shows.
        let rt_held = run_board(
            state_with_internal_tasks("held", normal_courier),
            (1280.0, 800.0),
        );
        assert!(
            has_text_containing(&rt_held, "watching subagents"),
            "held pocket.subagent-stall-watch must show"
        );

        // Errored internal task shows.
        let rt_err = run_board(
            state_with_internal_tasks("error", normal_courier),
            (1280.0, 800.0),
        );
        assert!(
            has_text_containing(&rt_err, "watching subagents"),
            "errored pocket.subagent-stall-watch must show"
        );

        // Courier holding subagents' reports shows.
        let rt_courier = run_board(
            state_with_internal_tasks("sleeping", "holding subagents' reports: spend limit"),
            (1280.0, 800.0),
        );
        assert!(
            has_text_containing(&rt_courier, "holding subagents' reports:"),
            "courier holding subagents' reports must show"
        );
    }

    #[test]
    fn b108a_p196_board_groups_tasks_by_kind_and_stop_sends_stop_task() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![RunningBoardSession {
                id: 101,
                title: "Build pipeline".into(),
                busy: false,
                approvals: 0,
                cwd: "/repo/app".into(),
                model: Some("faux-1".into()),
                spent: 0.25,
                tasks: vec![
                    RunningBoardTask {
                        id: 11,
                        kind: "pocket.shell".into(),
                        label: "!cargo check".into(),
                        status: "running".into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 12,
                        kind: "pocket.background".into(),
                        label: "running in the background: npm test".into(),
                        status: "running".into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 13,
                        kind: "pocket.extension-command".into(),
                        label: "running /deploy".into(),
                        status: "running".into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 14,
                        kind: "pi.tool".into(),
                        label: "running bash".into(),
                        status: "running".into(),
                        subagent: None,
                        ..RunningBoardTask::default()
                    },
                ],
            }],
            schedules: vec![],
        });

        let mut rt = run_board(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        for lane in [
            "running-lane-shell",
            "running-lane-bg",
            "running-lane-ext",
            "running-lane-other",
        ] {
            assert!(has_key(&rt, lane), "expected grouped task lane `{lane}`");
        }

        for (btn_key, expected_kind, expected_tid) in [
            ("running-task-stop-shell-101-11", "pocket.shell", 11u64),
            ("running-task-stop-bg-101-12", "pocket.background", 12u64),
            (
                "running-task-stop-ext-101-13",
                "pocket.extension-command",
                13u64,
            ),
            ("running-task-stop-other-101-14", "pi.tool", 14u64),
        ] {
            rt.click(btn_key);
            rt.frame(0.016);
            let cmds = drain_cmds(&mut rx);
            assert!(
                cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::StopTask {
                        conv_id: 101,
                        kind,
                        task_id,
                    } if kind == expected_kind && *task_id == expected_tid
                )),
                "clicking `{btn_key}` must queue StopTask for `{expected_kind}` #{expected_tid}, got: {cmds:?}"
            );
            assert!(
                !cmds
                    .iter()
                    .any(|c| matches!(c, BackendCommand::App(AppAction::StopBackground { .. }))),
                "clicking `{btn_key}` must NOT send legacy AppAction::StopBackground: {cmds:?}"
            );
        }
    }

    fn state_for_layout_check(insp: InspectorTab) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.app.inspector = insp;
        let now = 1_760_000_000_000u64;
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![],
            schedules: vec![json!({
                "id": "sched-long",
                "session": 101,
                "sessionTitle": "Pi Pocket Desktop Polish Audit",
                "text": "Run the nightly integration suite and report regressions",
                "next": now + 900_000,
                "repeat": "every 6 hours"
            })],
        });
        st.app.sessions = vec![
            SessionListItem {
                id: 101,
                title: Some("Billing API Migration".into()),
                cwd: "/home/dev/analytics-api".into(),
                updated_at: now - 30_000,
                ended_at: Some(now - 30_000),
                model: Some("faux-1".into()),
                spend: Some(0.04),
                ..Default::default()
            },
            SessionListItem {
                id: 102,
                title: Some("Rune Canvas Layout Engine".into()),
                cwd: "/home/dev/rune-canvas".into(),
                updated_at: now - 60_000,
                ended_at: Some(now - 60_000),
                model: Some("faux-1".into()),
                spend: Some(0.14),
                ..Default::default()
            },
        ];
        st
    }

    #[test]
    fn b108a_l012_header_and_recent_runs_fit_at_small_widths() {
        for (label, vp, insp, expect_stacked_win) in [
            (
                "900x700 no inspector",
                (900.0, 700.0),
                InspectorTab::None,
                true,
            ),
            (
                "1280x800 with inspector",
                (1280.0, 800.0),
                InspectorTab::Subagents,
                true,
            ),
            (
                "1440x900 no inspector",
                (1440.0, 900.0),
                InspectorTab::None,
                false,
            ),
        ] {
            let rt = run_board(state_for_layout_check(insp), vp);
            assert_no_horizontal_overflow(&rt, "workspace-board-running", label);

            let board = rect_of(&rt, "workspace-board-running");
            let title = rect_of(&rt, "running-board-title");
            let win_seg = rect_of(&rt, "running-win-seg");
            let refresh = rect_of(&rt, "running-board-refresh");
            let close = rect_of(&rt, "running-board-close");
            let board_right = board[0] + board[2];

            assert!(
                refresh[0] >= board[0] - 0.5 && refresh[0] + refresh[2] <= board_right + 1.0,
                "{label}: Refresh {refresh:?} must stay inside board {board:?}"
            );
            assert!(
                close[0] >= board[0] - 0.5 && close[0] + close[2] <= board_right + 1.0,
                "{label}: Close {close:?} must stay inside board {board:?}"
            );
            assert!(
                close[0] + close[2] <= vp.0 + 1.0,
                "{label}: Close {close:?} must stay inside window width {}",
                vp.0
            );
            assert!(
                win_seg[0] >= board[0] - 0.5 && win_seg[0] + win_seg[2] <= board_right + 1.0,
                "{label}: window selector {win_seg:?} must stay inside board {board:?}"
            );

            if expect_stacked_win {
                assert!(
                    win_seg[1] >= title[1] + title[3] - 1.0,
                    "{label}: window selector {win_seg:?} must move under title {title:?} at narrow width"
                );
            } else {
                assert!(
                    (win_seg[1] - title[1]).abs() < title[3],
                    "{label}: window selector {win_seg:?} must stay on the title row {title:?} at wide width"
                );
            }

            // Recent run title must stay wide enough for ~12+ chars (not crushed to ~25pt).
            let title_rect = rect_of(&rt, "running-recent-title-101");
            println!(
                "LAYOUT [{label}] board={board:?} title={title:?} win_seg={win_seg:?} refresh={refresh:?} close={close:?} recent_title={title_rect:?}"
            );
            assert!(
                title_rect[2] >= 120.0,
                "{label}: recent run title crushed to {title_rect:?}"
            );
        }
    }

    #[test]
    fn b108a_l012_long_server_text_in_running_board_never_overflows() {
        let long = "a-very-long-unbreakable-identifier-with-no-spaces-that-keeps-going-and-going-for-testing-overflow-handling-1234567890";
        for (label, vp, insp) in [
            ("long-900x700", (900.0, 700.0), InspectorTab::None),
            (
                "long-1280x800-inspector",
                (1280.0, 800.0),
                InspectorTab::Subagents,
            ),
        ] {
            let mut st = state_for_layout_check(insp);
            let now = 1_760_000_000_000u64;
            st.app.running_board = Some(RunningBoard {
                now,
                sessions: vec![RunningBoardSession {
                    id: 101,
                    title: format!("Session {long}"),
                    busy: true,
                    approvals: 0,
                    cwd: format!("/home/dev/{long}"),
                    model: Some(format!("model-{long}")),
                    spent: 12.34,
                    tasks: vec![
                        RunningBoardTask {
                            id: 1,
                            kind: "pocket.shell".into(),
                            label: format!("!{long}"),
                            status: "running".into(),
                            subagent: None,
                            ..RunningBoardTask::default()
                        },
                        RunningBoardTask {
                            id: 2,
                            kind: "pocket.background".into(),
                            label: format!("running in the background: {long}"),
                            status: "queued".into(),
                            subagent: None,
                            ..RunningBoardTask::default()
                        },
                        RunningBoardTask {
                            id: 3,
                            kind: "pocket.extension-command".into(),
                            label: format!("running /{long}"),
                            status: "running".into(),
                            subagent: None,
                            ..RunningBoardTask::default()
                        },
                        RunningBoardTask {
                            id: 4,
                            kind: "pocket.subagent-stall-watch".into(),
                            label: format!("holding subagents' reports: {long}"),
                            status: "error".into(),
                            subagent: None,
                            ..RunningBoardTask::default()
                        },
                    ],
                }],
                schedules: vec![json!({
                    "id": "sched-very-long",
                    "session": 101,
                    "sessionTitle": format!("Schedule session {long}"),
                    "text": format!("Prompt {long}"),
                    "next": now + 900_000,
                    "repeat": format!("every {long}")
                })],
            });
            st.app.sessions[0].title = Some(format!("Recent {long}"));
            st.app.sessions[0].cwd = format!("/home/dev/{long}");
            st.app.sessions[0].model = Some(format!("model-{long}"));

            let rt = run_board(st, vp);
            assert_no_horizontal_overflow(&rt, "workspace-board-running", label);
        }
    }

    #[test]
    fn b108a_x10_delete_schedule_requires_two_presses_within_4s() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.now_secs = 10.0;
        let now = 1_760_000_000_000u64;
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![],
            schedules: vec![json!({
                "id": "sched-1",
                "session": 101,
                "sessionTitle": "Nightly",
                "text": "Check build status",
                "next": now + 600_000
            })],
        });

        let mut rt = run_board(st, (1280.0, 800.0));
        drain_cmds(&mut rx);

        // First press arms confirm; queues nothing.
        rt.click("running-sched-cancel-101-sched-1");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::CancelSchedule { .. }))),
            "first press must NOT queue CancelSchedule: {cmds:?}"
        );
        assert_eq!(
            element_text_inside(&rt, "running-sched-cancel-101-sched-1"),
            "Delete?"
        );

        // Second press within 4 s queues CancelSchedule.
        rt.state.now_secs = 12.5;
        rt.click("running-sched-cancel-101-sched-1");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::CancelSchedule {
                    id: 101,
                    schedule_id
                }) if schedule_id == "sched-1"
            )),
            "second press within 4 s must queue CancelSchedule: {cmds:?}"
        );
        assert_eq!(
            element_text_inside(&rt, "running-sched-cancel-101-sched-1"),
            "Delete"
        );

        // Arm again at t = 20.0, then expire at t = 24.5 (> 4 s): must NOT delete.
        rt.state.now_secs = 20.0;
        rt.click("running-sched-cancel-101-sched-1");
        rt.frame(0.016);
        drain_cmds(&mut rx);

        rt.state.now_secs = 24.5;
        rt.click("running-sched-cancel-101-sched-1");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::CancelSchedule { .. }))),
            "second press after > 4 s must NOT queue CancelSchedule: {cmds:?}"
        );
    }

    #[test]
    fn t32_x76_stop_task_uses_child_conversation_id() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![RunningBoardSession {
                id: 101,
                title: "Parent Session".into(),
                busy: true,
                approvals: 0,
                cwd: "/repo/app".into(),
                model: Some("faux-1".into()),
                spent: 0.25,
                tasks: vec![
                    RunningBoardTask {
                        id: 55,
                        kind: "pocket.shell".into(),
                        label: "!cargo test".into(),
                        status: "running".into(),
                        conversation_id: Some(202),
                        subagent: Some("worker".into()),
                    },
                    RunningBoardTask {
                        id: 56,
                        kind: "pocket.background".into(),
                        label: "running in the background: npm test".into(),
                        status: "running".into(),
                        conversation_id: None,
                        subagent: None,
                    },
                ],
            }],
            schedules: vec![],
        });

        let mut rt = run_board(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        rt.click("running-task-stop-shell-101-55");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::StopTask {
                    conv_id: 202,
                    kind,
                    task_id: 55,
                } if kind == "pocket.shell"
            )),
            "clicking Stop on child subagent task must post StopTask to child conv_id 202, got: {cmds:?}"
        );

        rt.click("running-task-stop-bg-101-56");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::StopTask {
                    conv_id: 101,
                    kind,
                    task_id: 56,
                } if kind == "pocket.background"
            )),
            "clicking Stop on a task without conversation_id must fall back to board session 101, got: {cmds:?}"
        );
    }

    /// A room for the Running board with one approval, one running job and one schedule, all
    /// named after `tag`.
    fn t107_room(conv_id: u64, tag: &str) -> pp_state::RoomState {
        let mut room = pp_state::RoomState::default();
        room.header.id = conv_id;
        room.header.title = format!("Session {tag}");
        room.approvals.push(pp_protocol::types::ApprovalRequest {
            id: format!("appr-{tag}"),
            conversation_id: Some(conv_id),
            tool: "bash".into(),
            subject: format!("call {tag}"),
            ..Default::default()
        });
        room.background = vec![pp_protocol::types::BackgroundTaskItem {
            id: format!("t-{conv_id}"),
            task_id: conv_id,
            command: format!("job {tag}"),
            status: "running".into(),
            ..Default::default()
        }];
        room.schedules = vec![
            serde_json::from_value(json!({
                "id": format!("sched-{tag}"),
                "text": format!("schedule {tag}"),
                "next": 1_760_000_900_000u64,
                "zone": "UTC",
            }))
            .expect("schedule item"),
        ];
        room
    }

    /// The Running board while session 101 is open and session 202 was left. The global lists
    /// (session list, running board) have no approval, job or schedule.
    #[inline(never)]
    fn t107_open_and_left_board() -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.app.active_session = Some(101);
        st.app.rooms.clear();
        st.app.rooms.insert(101, t107_room(101, "open"));
        st.app.rooms.insert(202, t107_room(202, "left"));
        st.app.sessions = [101u64, 202]
            .into_iter()
            .map(|id| SessionListItem {
                id,
                title: Some(format!("Session {id}")),
                updated_at: 1_760_000_000_000,
                ..Default::default()
            })
            .collect();
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![],
            schedules: vec![],
        });
        run_board(st, (1280.0, 900.0))
    }

    /// X-236: the Running board reads approvals, jobs and schedules from the global lists, as
    /// the web (`running-fetch.js`). A left room is stale: a call answered elsewhere, a job that
    /// ended, a schedule that went do not stay. The open room still adds its own rows.
    #[test]
    fn t107_x236_running_board_reads_no_left_room() {
        let rt = t107_open_and_left_board();
        for key in [
            "running-appr-appr-open",
            "running-task-bg-101-101",
            "running-sched-101-sched-open",
        ] {
            assert!(has_key(&rt, key), "the open room adds `{key}`");
        }
        for key in [
            "running-appr-appr-left",
            "running-task-bg-202-202",
            "running-sched-202-sched-left",
        ] {
            assert!(!has_key(&rt, key), "a left room must not add `{key}`");
        }
        for needle in ["call left", "job left", "schedule left"] {
            assert!(
                !has_text_containing(&rt, needle),
                "stale text `{needle}` on the board"
            );
        }
    }

    #[inline(never)]
    fn b335c_x133_task_board(
        conv_id: Option<u64>,
        subagent: Option<&str>,
    ) -> (Runtime<DesktopState>, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![RunningBoardSession {
                id: 101,
                title: "Parent Session".into(),
                busy: true,
                approvals: 0,
                cwd: "/repo/app".into(),
                model: Some("faux-1".into()),
                spent: 0.25,
                tasks: vec![RunningBoardTask {
                    id: 55,
                    kind: "pocket.shell".into(),
                    label: "!cargo test".into(),
                    status: "running".into(),
                    conversation_id: conv_id,
                    subagent: subagent.map(str::to_string),
                }],
            }],
            schedules: vec![],
        });
        let rt = run_board(st, (1280.0, 900.0));
        drain_cmds(&mut rx);
        (rt, rx)
    }

    #[test]
    fn b335c_x133_task_row_opens_task_conversation() {
        // Task belonging to a child subagent conversation opens task.conversation_id (202), not parent 101.
        let (mut rt, mut rx) = b335c_x133_task_board(Some(202), Some("worker"));
        rt.click("running-task-shell-101-55");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert_eq!(
            rt.state.app.active_session,
            Some(202),
            "X-133: clicking a child task row must open task.conversation_id (202), not parent 101"
        );
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::SwitchSession(Some(202)))
            )),
            "X-133: clicking a child task row must dispatch SwitchSession(Some(202)), got: {cmds:?}"
        );

        // Task without conversation_id falls back to parent board session 101.
        let (mut rt_parent, mut rx_parent) = b335c_x133_task_board(None, None);
        rt_parent.click("running-task-shell-101-55");
        rt_parent.frame(0.016);
        let cmds_parent = drain_cmds(&mut rx_parent);
        assert_eq!(
            rt_parent.state.app.active_session,
            Some(101),
            "X-133: task without conversation_id must fall back to parent board session 101"
        );
        assert!(
            cmds_parent.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::SwitchSession(Some(101)))
            )),
            "X-133: fallback task click must dispatch SwitchSession(Some(101)), got: {cmds_parent:?}"
        );
    }

    #[inline(never)]
    fn b335c_p193_search_board() -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        let now = 1_760_000_000_000u64;
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![
                RunningBoardSession {
                    id: 101,
                    title: "Alpha Build".into(),
                    busy: true,
                    approvals: 0,
                    cwd: "/repo/alpha".into(),
                    model: Some("faux-1".into()),
                    spent: 0.10,
                    tasks: vec![RunningBoardTask {
                        id: 11,
                        kind: "pocket.shell".into(),
                        label: "!cargo check alpha".into(),
                        status: "running".into(),
                        conversation_id: Some(101),
                        subagent: None,
                    }],
                },
                RunningBoardSession {
                    id: 102,
                    title: "Beta Deploy".into(),
                    busy: true,
                    approvals: 0,
                    cwd: "/repo/beta".into(),
                    model: Some("faux-1".into()),
                    spent: 0.20,
                    tasks: vec![RunningBoardTask {
                        id: 12,
                        kind: "pocket.background".into(),
                        label: "npm run deploy-beta".into(),
                        status: "running".into(),
                        conversation_id: Some(102),
                        subagent: None,
                    }],
                },
            ],
            schedules: vec![
                json!({
                    "id": "sched-alpha",
                    "session": 101,
                    "sessionTitle": "Alpha Build",
                    "text": "Nightly audit summary",
                    "next": now + 3_600_000,
                    "zone": "UTC"
                }),
                json!({
                    "id": "sched-beta",
                    "session": 102,
                    "sessionTitle": "Beta Deploy",
                    "text": "Weekly release digest",
                    "next": now + 7_200_000,
                    "zone": "UTC"
                }),
            ],
        });
        st.app.sessions = vec![
            SessionListItem {
                id: 101,
                title: Some("Alpha Build".into()),
                cwd: "/repo/alpha".into(),
                updated_at: now - 10_000,
                ended_at: Some(now - 10_000),
                ..Default::default()
            },
            SessionListItem {
                id: 102,
                title: Some("Beta Deploy".into()),
                cwd: "/repo/beta".into(),
                updated_at: now - 20_000,
                ended_at: Some(now - 20_000),
                ..Default::default()
            },
        ];
        run_board(st, (1440.0, 900.0))
    }

    #[test]
    fn b335c_p193_search_filters_rows() {
        use rune::{Key, KeyEvent, Mods};

        let mut rt = b335c_p193_search_board();
        assert!(
            has_key(&rt, "running-board-search-input"),
            "P-193: Running board must render search input"
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        assert!(
            has_key(&rt, "running-working-101") && has_key(&rt, "running-working-102"),
            "both sessions must show before searching"
        );
        assert!(
            has_key(&rt, "running-sched-101-sched-alpha")
                && has_key(&rt, "running-sched-102-sched-beta"),
            "both schedules must show before searching"
        );

        // Search by schedule text ("Nightly") filters sessions, tasks, and schedules.
        rt.click("running-board-search-input");
        rt.key(KeyEvent {
            key: Key::Text("Nightly".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.1);

        assert!(
            has_key(&rt, "running-sched-101-sched-alpha"),
            "P-193: matching schedule must remain visible"
        );
        assert!(
            !has_key(&rt, "running-sched-102-sched-beta"),
            "P-193: non-matching schedule must be filtered out"
        );
        assert!(
            !has_key(&rt, "running-working-102"),
            "P-193: non-matching working session must be filtered out"
        );
        assert!(
            !has_key(&rt, "running-task-bg-102-12"),
            "P-193: non-matching task must be filtered out"
        );
        assert!(
            !has_key(&rt, "running-recent-102"),
            "P-193: non-matching recent run must be filtered out"
        );
        assert_no_horizontal_overflow(&rt, "workspace-board-running", "P-193 search");

        // Clearing search restores both sessions and schedules.
        rt.click("running-board-search-clear");
        rt.frame(0.1);
        assert!(
            has_key(&rt, "running-working-101")
                && has_key(&rt, "running-working-102")
                && has_key(&rt, "running-sched-102-sched-beta"),
            "P-193: clearing search must restore all sessions and schedules"
        );
    }

    #[inline(never)]
    fn b335c_p194_filter_board() -> Runtime<DesktopState> {
        use pp_protocol::types::SessionApprovalBrief;

        let mut st = DesktopState::new_with_demo(None, None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        let now = 1_760_000_000_000u64;
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![
                RunningBoardSession {
                    id: 101,
                    title: "Active Worker".into(),
                    busy: true,
                    approvals: 0,
                    cwd: "/repo/worker".into(),
                    model: Some("faux-1".into()),
                    spent: 0.42,
                    tasks: vec![RunningBoardTask {
                        id: 21,
                        kind: "pocket.shell".into(),
                        label: "!cargo check".into(),
                        status: "running".into(),
                        conversation_id: Some(101),
                        subagent: None,
                    }],
                },
                RunningBoardSession {
                    id: 105,
                    title: "Approval Needed".into(),
                    busy: false,
                    approvals: 1,
                    cwd: "/repo/appr".into(),
                    model: None,
                    spent: 0.0,
                    tasks: vec![],
                },
            ],
            schedules: vec![
                json!({
                    "id": "sched-daily",
                    "session": 102,
                    "sessionTitle": "Scheduled Job",
                    "text": "Daily backup check",
                    "next": now + 3_600_000,
                    "zone": "UTC"
                }),
                json!({
                    "id": "sched-paused",
                    "session": 103,
                    "sessionTitle": "Paused Job",
                    "text": "Paused sync",
                    "next": now + 7_200_000,
                    "paused": now - 60_000,
                    "zone": "UTC"
                }),
                json!({
                    "id": "sched-held",
                    "session": 104,
                    "sessionTitle": "Held Job",
                    "text": "Held release",
                    "next": now + 10_800_000,
                    "held": "spend limit reached",
                    "zone": "UTC"
                }),
            ],
        });
        st.app.sessions = vec![
            SessionListItem {
                id: 101,
                title: Some("Active Worker".into()),
                cwd: "/repo/worker".into(),
                busy: true,
                updated_at: now - 5_000,
                ..Default::default()
            },
            SessionListItem {
                id: 105,
                title: Some("Approval Needed".into()),
                cwd: "/repo/appr".into(),
                approval: Some(SessionApprovalBrief {
                    id: "appr-105".into(),
                    conversation_id: 105,
                    tool: "bash".into(),
                    subject: "deploy.sh".into(),
                    reason: "Needs approval".into(),
                    requested_by: None,
                    form: None,
                    at: now - 1_000,
                    count: 1,
                }),
                updated_at: now - 2_000,
                ..Default::default()
            },
        ];
        run_board(st, (1440.0, 900.0))
    }

    #[test]
    fn b335c_p194_chip_filters_lane() {
        let mut rt = b335c_p194_filter_board();
        for chip in [
            "running-filter-all",
            "running-filter-running",
            "running-filter-scheduled",
            "running-filter-approval",
            "running-filter-held",
            "running-filter-paused",
        ] {
            assert!(has_key(&rt, chip), "P-194: expected filter chip `{chip}`");
        }
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        assert!(
            has_key(&rt, "running-matrix"),
            "P-194: expected session matrix"
        );
        assert!(
            has_key(&rt, "running-matrix-row-101") && has_key(&rt, "running-matrix-row-102"),
            "P-194: matrix must show sessions before filtering"
        );

        // Clicking "Running" keeps session 101 and filters out scheduled-only session 102.
        rt.click("running-filter-running");
        rt.frame(0.1);
        assert!(
            has_key(&rt, "running-matrix-row-101") && has_key(&rt, "running-working-101"),
            "P-194: Running chip must keep working session 101"
        );
        assert!(
            !has_key(&rt, "running-matrix-row-102")
                && !has_key(&rt, "running-sched-102-sched-daily"),
            "P-194: Running chip must filter out scheduled-only session 102"
        );

        // Clicking "Scheduled" keeps 102/103/104 and filters out 101.
        rt.click("running-filter-scheduled");
        rt.frame(0.1);
        assert!(
            has_key(&rt, "running-matrix-row-102")
                && has_key(&rt, "running-sched-102-sched-daily"),
            "P-194: Scheduled chip must keep scheduled session 102"
        );
        assert!(
            !has_key(&rt, "running-matrix-row-101") && !has_key(&rt, "running-working-101"),
            "P-194: Scheduled chip must filter out running-only session 101"
        );

        // Clicking "Paused" keeps 103 and filters out 102.
        rt.click("running-filter-paused");
        rt.frame(0.1);
        assert!(
            has_key(&rt, "running-matrix-row-103"),
            "P-194: Paused chip must keep paused session 103"
        );
        assert!(
            !has_key(&rt, "running-matrix-row-102"),
            "P-194: Paused chip must filter out non-paused session 102"
        );

        // Clicking the active "Paused" chip again resets to All.
        rt.click("running-filter-paused");
        rt.frame(0.1);
        assert!(
            has_key(&rt, "running-matrix-row-101") && has_key(&rt, "running-matrix-row-102"),
            "P-194: re-clicking active chip must reset filter to All"
        );
        assert_no_horizontal_overflow(&rt, "workspace-board-running", "P-194 filter chips");
    }

    #[inline(never)]
    fn b335c_p195_timeline_board(vp: (f32, f32)) -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.workspace_board = Some(WorkspaceBoard::Running);
        let now = 1_760_000_000_000u64;
        let hour = 3_600_000u64;
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![],
            schedules: vec![
                json!({
                    "id": "sched-soon",
                    "session": 101,
                    "sessionTitle": "Near Session",
                    "text": "Hourly health check",
                    "next": now + 2 * hour,
                    "upcoming": [now + 2 * hour, now + 14 * hour],
                    "repeat": "every 12 hours",
                    "every": { "hours": 12 },
                    "zone": "UTC",
                    "runs": 5
                }),
                json!({
                    "id": "sched-later",
                    "session": 102,
                    "sessionTitle": "Weekly Session",
                    "text": "Weekly dependency audit",
                    "next": now + 100 * hour,
                    "upcoming": [now + 100 * hour],
                    "repeat": "every week",
                    "every": { "days": 7 },
                    "zone": "America/Chicago",
                    "runs": 3
                }),
            ],
        });
        run_board(st, vp)
    }

    #[test]
    fn b335c_p195_timeline_shows_range() {
        let mut rt = b335c_p195_timeline_board((1440.0, 900.0));
        assert!(
            has_key(&rt, "running-timeline"),
            "P-195: Running board must render schedule timeline"
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        // At default 24h range, 2h schedule pin is shown, 100h schedule pin is out of range.
        assert!(
            has_key(&rt, "running-tl-pin-101-sched-soon-0"),
            "P-195: 2h schedule pin must show in 24h range"
        );
        assert!(
            !has_key(&rt, "running-tl-pin-102-sched-later-0"),
            "P-195: 100h schedule pin must NOT show in 24h range"
        );

        // Switching timeline range to 7d brings the 100h schedule pin into view.
        rt.click("running-tl-range-7d");
        rt.frame(0.1);
        assert_eq!(rt.state.running_board_window_hours, 168);
        assert!(
            has_key(&rt, "running-tl-pin-102-sched-later-0"),
            "P-195: 100h schedule pin must show after switching to 7d range"
        );

        // Clicking a timeline pin opens the schedule detail pane with schedule facts & actions.
        rt.click("running-tl-pin-102-sched-later-0");
        rt.frame(0.1);
        assert!(
            has_key(&rt, "running-schedule-detail"),
            "P-195: clicking a schedule pin must open the schedule detail pane"
        );
        let detail_txt = element_text_inside(&rt, "running-schedule-detail");
        assert!(
            detail_txt.contains("Weekly dependency audit")
                && detail_txt.contains("America/Chicago")
                && detail_txt.contains("every week")
                && detail_txt.contains("sched-later"),
            "P-195: detail pane must show schedule text, zone, repeat, and id; got: {detail_txt}"
        );
        assert!(
            has_key(&rt, "running-detail-open-btn")
                && has_key(&rt, "running-detail-pause-btn")
                && has_key(&rt, "running-detail-delete-btn"),
            "P-195: detail pane must expose Open, Pause, and Delete actions"
        );
        assert_no_horizontal_overflow(&rt, "workspace-board-running", "P-195 timeline + detail");

        // Closing the detail pane hides it.
        rt.click("running-detail-close");
        rt.frame(0.1);
        assert!(
            !has_key(&rt, "running-schedule-detail"),
            "P-195: Close details must hide the schedule detail pane"
        );

        // Narrow viewport layout check with timeline expanded and detail pane open.
        let mut rt_narrow = b335c_p195_timeline_board((900.0, 700.0));
        rt_narrow.click("running-tl-pin-101-sched-soon-0");
        rt_narrow.frame(0.1);
        assert!(
            has_key(&rt_narrow, "running-schedule-detail"),
            "P-195: detail pane must open at narrow width too"
        );
        assert_no_horizontal_overflow(
            &rt_narrow,
            "workspace-board-running",
            "P-195 narrow timeline + detail",
        );
    }

    #[inline(never)]
    fn t114_approval_board(role: &str, subject: &str, appr_conv_id: u64) -> Runtime<DesktopState> {
        use pp_protocol::types::{ApprovalRequest, SessionApprovalBrief};

        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.user.role = role.into();
        st.workspace_board = Some(WorkspaceBoard::Running);
        let now = 1_760_000_000_000u64;
        st.app.sessions = vec![SessionListItem {
            id: 101,
            title: Some("Deploy Pipeline".into()),
            cwd: "/repo/app".into(),
            approval: Some(SessionApprovalBrief {
                id: "appr-cut".into(),
                conversation_id: appr_conv_id,
                tool: "bash".into(),
                subject: subject.into(),
                reason: "Run deploy command".into(),
                requested_by: None,
                form: None,
                at: now - 1_000,
                count: 1,
            }),
            updated_at: now - 1_000,
            ..Default::default()
        }];
        let mut room = pp_state::RoomState::default();
        room.header.id = appr_conv_id;
        room.header.title = "Deploy Pipeline".into();
        room.approvals.push(ApprovalRequest {
            id: "appr-cut".into(),
            conversation_id: Some(appr_conv_id),
            tool: "bash".into(),
            subject: subject.into(),
            command: Some(subject.into()),
            reason: "Run deploy command".into(),
            ..Default::default()
        });
        st.app.rooms.insert(appr_conv_id, room);
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![],
            schedules: vec![],
        });
        run_board(st, (1280.0, 800.0))
    }

    #[test]
    fn t114_sk04_running_board_has_no_allow_on_cut_preview() {
        let long_cmd = "ls -l ./pocket.sqlite && rm -rf /var/tmp/build-cache-dir-with-a-very-long-command-line-that-is-truncated-on-the-running-board-preview";
        let rt = t114_approval_board("owner", long_cmd, 101);
        assert!(
            has_key(&rt, "running-appr-appr-cut"),
            "approval row must render on the Running board"
        );
        assert!(
            !has_key(&rt, "running-appr-allow-appr-cut"),
            "T-114 (SK-A04): Running board must NOT render one-click Allow on an approval preview"
        );
        let row_txt = element_text_inside(&rt, "running-appr-appr-cut");
        assert!(
            !row_txt.split_whitespace().any(|w| w == "Allow"),
            "T-114 (SK-A04): approval row must not offer Allow text; got: {row_txt}"
        );
        assert!(
            has_key(&rt, "running-appr-open-appr-cut"),
            "T-114 (SK-A04): approval row must offer Open to inspect the full review"
        );
        assert!(
            has_key(&rt, "running-appr-deny-appr-cut"),
            "T-114 (SK-A04): owner may still Deny from the Running board"
        );

        // Viewers cannot steer: no Allow AND no Deny, only Open (reusing team_bar::can_steer).
        let rt_viewer = t114_approval_board("viewer", long_cmd, 101);
        assert!(
            !has_key(&rt_viewer, "running-appr-allow-appr-cut")
                && !has_key(&rt_viewer, "running-appr-deny-appr-cut"),
            "T-114 (SK-A04): viewer must see neither Allow nor Deny on the Running board"
        );
        assert!(
            has_key(&rt_viewer, "running-appr-open-appr-cut"),
            "T-114 (SK-A04): viewer must still see Open on the Running board"
        );
    }

    #[test]
    fn t114_sk04_press_opens_approval_review() {
        let long_cmd = "ls -l ./pocket.sqlite && echo FULL_COMMAND_BODY_FOR_REVIEW_ONLY";
        let mut rt = t114_approval_board("owner", long_cmd, 101);
        rt.click("running-appr-open-appr-cut");
        rt.frame(0.1);
        assert_eq!(
            rt.state.workspace_board, None,
            "T-114 (SK-A04): pressing Open must close the Running board"
        );
        assert_eq!(
            rt.state.app.active_session,
            Some(101),
            "T-114 (SK-A04): pressing Open must switch to the approval's conversation"
        );
        assert!(
            has_key(&rt, "primary-appr-appr-cut-code"),
            "T-114 (SK-A04): full approval review card must render in the transcript"
        );
        assert!(
            has_text_containing(&rt, "FULL_COMMAND_BODY_FOR_REVIEW_ONLY"),
            "T-114 (SK-A04): full untruncated command must be visible in the approval review"
        );

        // Pressing the approval row when the approval belongs to a child conversation opens that conversation.
        let mut rt_sub = t114_approval_board("owner", long_cmd, 202);
        rt_sub.click("running-appr-review-appr-cut");
        rt_sub.frame(0.1);
        assert_eq!(
            rt_sub.state.workspace_board, None,
            "T-114 (SK-A04): pressing the approval row must close the Running board"
        );
        assert_eq!(
            rt_sub.state.app.active_session,
            Some(202),
            "T-114 (SK-A04): pressing the approval row must open the approval's own conversation (202)"
        );
    }

    #[inline(never)]
    fn t129_x286_matrix_board() -> DesktopState {
        use pp_protocol::types::{SessionApprovalBrief, SessionStep};

        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.sidebar_folded = false;
        st.sidebar_pane.set_width(280.0);
        st.workspace_board = Some(WorkspaceBoard::Running);
        let now = 1_760_000_000_000u64;
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![
                RunningBoardSession {
                    id: 306,
                    title: "Guard Approval Check".into(),
                    busy: false,
                    approvals: 1,
                    cwd: "/repo/guard".into(),
                    model: Some("faux-1".into()),
                    spent: 0.18,
                    tasks: vec![],
                },
                RunningBoardSession {
                    id: 324,
                    title: "Live Job Check".into(),
                    busy: true,
                    approvals: 0,
                    cwd: "/repo/analytics-api".into(),
                    model: Some("faux-2".into()),
                    spent: 0.42,
                    tasks: vec![RunningBoardTask {
                        id: 41,
                        kind: "pocket.shell".into(),
                        label: "!cargo check".into(),
                        status: "running".into(),
                        conversation_id: Some(324),
                        subagent: None,
                    }],
                },
            ],
            schedules: vec![],
        });
        st.app.sessions = vec![
            SessionListItem {
                id: 306,
                title: Some("Guard Approval Check".into()),
                cwd: "/repo/guard".into(),
                waiting: true,
                step: Some(SessionStep {
                    text: "Waiting on bash approval".into(),
                    at: now - 2_000,
                    eta: None,
                }),
                approval: Some(SessionApprovalBrief {
                    id: "appr-306".into(),
                    conversation_id: 306,
                    tool: "bash".into(),
                    subject: "ls -l ./pocket.sqlite".into(),
                    reason: "Inspect database".into(),
                    requested_by: None,
                    form: None,
                    at: now - 1_000,
                    count: 1,
                }),
                updated_at: now - 1_000,
                ..Default::default()
            },
            SessionListItem {
                id: 324,
                title: Some("Live Job Check".into()),
                cwd: "/repo/analytics-api".into(),
                busy: true,
                step: Some(SessionStep {
                    text: "Running cargo test".into(),
                    at: now - 1_500,
                    eta: None,
                }),
                updated_at: now - 1_000,
                ..Default::default()
            },
        ];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st
    }

    #[test]
    fn t129_x286_matrix_resize_no_unkeyed_shift() {
        let mut rt = Runtime::new(
            t129_x286_matrix_board(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.enable_key_warnings();

        let mut clock = 0.0;
        let mut shift_warnings: Vec<String> = Vec::new();
        let mut pump = |rt: &mut Runtime<DesktopState>, clock: &mut f64, label: &str| {
            for _ in 0..4 {
                *clock += 0.05;
                rt.frame(*clock);
                if let Some(ws) = rt.key_warnings() {
                    for w in ws {
                        shift_warnings.push(format!("{label}: {w}"));
                    }
                }
            }
        };

        // 1) Wide: 1280x800 (narrow_matrix == false).
        pump(&mut rt, &mut clock, "wide-1280");
        assert!(
            has_key(&rt, "running-matrix-head"),
            "X-286 setup: wide 1280x800 must render running-matrix-head"
        );
        assert!(
            has_key(&rt, "running-matrix-row-306") && has_key(&rt, "running-matrix-row-324"),
            "X-286 setup: both matrix rows must render at 1280x800"
        );
        assert_no_horizontal_overflow(&rt, "workspace-board-running", "x286-wide-1280");

        // 2) Narrow: 800x600 (narrow_matrix == true).
        rt.set_viewport((800.0, 600.0), 1.0);
        pump(&mut rt, &mut clock, "narrow-800");
        assert!(
            !has_key(&rt, "running-matrix-head"),
            "X-286 setup: narrow 800x600 must switch to narrow_matrix (hide running-matrix-head)"
        );
        assert!(
            has_key(&rt, "running-matrix-row-306") && has_key(&rt, "running-matrix-row-324"),
            "X-286: both matrix rows must stay rendered at 800x600"
        );
        assert_no_horizontal_overflow(&rt, "workspace-board-running", "x286-narrow-800");

        // 3) Back to wide: 1280x800 (narrow_matrix == false).
        rt.set_viewport((1280.0, 800.0), 1.0);
        pump(&mut rt, &mut clock, "wide-again-1280");
        assert!(
            has_key(&rt, "running-matrix-head"),
            "X-286: resizing back to 1280x800 must restore running-matrix-head"
        );
        assert_no_horizontal_overflow(&rt, "workspace-board-running", "x286-wide-again-1280");

        assert!(
            shift_warnings.is_empty(),
            "X-286: resizing Running board 1280 -> 800 -> 1280 must emit zero unkeyed sibling shift warnings, got:\n{}",
            shift_warnings.join("\n")
        );
    }
}

#[cfg(test)]
mod a11y11_tests {
    use pp_protocol::types::{
        RunningBoard, RunningBoardSession, RunningBoardTask, SessionApprovalBrief, SessionListItem,
        SessionStep,
    };
    use pp_state::ConnectionStatus;
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;

    use crate::app_state::{DesktopState, WorkspaceBoard};
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{View, measure_prefixes};

    const WIDE: (f32, f32) = (1280.0, 800.0);
    const SMALL: (f32, f32) = (800.0, 600.0);
    const A11Y11_RUNNING_PREFIXES: &[&str] = &[
        "running-tl-",
        "running-matrix-",
        "running-appr-review-",
        "running-win-",
        "running-working-",
    ];

    fn demo_running_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.workspace_board = Some(WorkspaceBoard::Running);
        st
    }

    fn rich_running_state() -> DesktopState {
        let now = 1_760_000_000_000u64;
        let mut st = demo_running_state();
        st.app.rooms.clear();
        st.app.sessions = vec![
            SessionListItem {
                id: 401,
                title: Some("Deploy API".into()),
                cwd: "/repo/api-service".into(),
                busy: true,
                model: Some("claude-sonnet-4-6".into()),
                spend: Some(0.42),
                step: Some(SessionStep {
                    text: "Running integration tests".into(),
                    at: now - 5_000,
                    eta: None,
                }),
                approval: Some(SessionApprovalBrief {
                    id: "appr-401".into(),
                    conversation_id: 401,
                    tool: "bash".into(),
                    subject: "cargo test --workspace".into(),
                    reason: "Run tests".into(),
                    requested_by: None,
                    form: None,
                    at: now - 2_000,
                    count: 1,
                }),
                updated_at: now - 1_000,
                ..Default::default()
            },
            SessionListItem {
                id: 402,
                title: Some("Nightly Report".into()),
                cwd: "/repo/reporting".into(),
                busy: false,
                model: Some("claude-sonnet-4-6".into()),
                spend: Some(0.15),
                ended_at: Some(now - 600_000),
                updated_at: now - 600_000,
                ..Default::default()
            },
        ];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st.app.running_board = Some(RunningBoard {
            now,
            sessions: vec![RunningBoardSession {
                id: 401,
                title: "Deploy API".into(),
                busy: true,
                approvals: 1,
                cwd: "/repo/api-service".into(),
                model: Some("claude-sonnet-4-6".into()),
                spent: 0.42,
                tasks: vec![RunningBoardTask {
                    id: 9,
                    kind: "pocket.shell".into(),
                    label: "cargo test --locked".into(),
                    status: "running".into(),
                    subagent: None,
                    ..RunningBoardTask::default()
                }],
            }],
            schedules: vec![json!({
                "id": "sched-402",
                "conversationId": 402,
                "title": "Nightly Report",
                "sessionCwd": "/repo/reporting",
                "text": "Summarize CI runs",
                "next": now + 3_600_000,
                "upcoming": [now + 3_600_000],
                "repeat": "daily",
                "zone": "UTC",
                "runs": 2,
                "skipped": 0,
                "paused": false
            })],
        });
        super::set_timeline_expanded(&mut st, true);
        super::toggle_selected_schedule(&mut st, "402:sched-402".into(), 402);
        st
    }

    fn run_rt(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }
        rt
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn tab_walk_keys(rt: &mut Runtime<DesktopState>, clock: &mut f64, label: &str) -> Vec<String> {
        let mut stops = Vec::new();
        let mut first: Option<String> = None;
        for step in 0..400usize {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            let Some(focused) = rt.elements().into_iter().find(|e| !e.exiting && e.focused) else {
                continue;
            };
            let id = focused.key.unwrap_or(focused.path);
            if step > 0 && first.as_deref() == Some(id.as_str()) {
                break;
            }
            if first.is_none() {
                first = Some(id.clone());
            }
            stops.push(id);
        }
        assert!(
            stops.len() < 400,
            "A11Y-11 [{label}]: Tab walk did not cycle within 400 presses"
        );
        let board_stops: Vec<&str> = stops
            .iter()
            .map(String::as_str)
            .filter(|k| k.starts_with("running-"))
            .collect();
        println!(
            "A11Y-11 [{label}] Tab stop count: {} (board stops: {} -> {:?})",
            stops.len(),
            board_stops.len(),
            board_stops
        );
        stops
    }

    #[inline(never)]
    fn assert_demo_running_names_and_raw() {
        for size in [WIDE, SMALL] {
            let counts = measure_prefixes(View::RunningBoard, size, A11Y11_RUNNING_PREFIXES);
            assert_eq!(
                counts.label_in_name, 0,
                "A11Y-11 RunningBoard {size:?} LabelInNameMismatch must be 0, got {counts:?}"
            );
            assert_eq!(
                counts.raw_hit_no_focus, 0,
                "A11Y-11 RunningBoard {size:?} raw_hit_no_focus must be 0, got {counts:?}"
            );
        }
    }

    #[inline(never)]
    fn assert_rich_running_names_and_focus() {
        let rt = run_rt(rich_running_state(), WIDE);
        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::LabelInNameMismatch
                        | A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                ) && i
                    .key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("running-"))
            })
            .collect();
        assert!(
            issues.is_empty(),
            "A11Y-11 rich Running board must have 0 name/role issues on running-*, got:\n{issues:#?}"
        );

        let els = rt.elements();
        for (key, expected_prefix) in [
            ("running-tl-toggle", "Coming up "),
            ("running-matrix-open-401", "Deploy API api-service"),
            (
                "running-appr-review-appr-401",
                "Deploy API bash · cargo test --workspace",
            ),
            ("running-working-open-401", "Deploy API "),
            (
                "running-task-open-shell-401-9",
                "cargo test --locked Deploy API",
            ),
            (
                "running-matrix-task-401-401-9",
                "cargo test --locked running",
            ),
            ("running-matrix-sched-402-sched-402", "Summarize CI runs "),
            ("running-sched-select-402-sched-402", "Summarize CI runs "),
            ("running-recent-402", "Nightly Report "),
        ] {
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("A11Y-11: expected `{key}` in rich Running board"));
            assert!(el.focusable, "A11Y-11: `{key}` must be focusable");
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or("");
            assert!(
                name.starts_with(expected_prefix),
                "A11Y-11: `{key}` name {name:?} must start with {expected_prefix:?}"
            );
        }
    }

    #[test]
    fn a11y11_running_names_start_with_visible_text() {
        assert_demo_running_names_and_raw();
        assert_rich_running_names_and_focus();
    }

    #[inline(never)]
    fn assert_demo_running_targets_24pt() {
        for size in [WIDE, SMALL] {
            let counts = measure_prefixes(View::RunningBoard, size, A11Y11_RUNNING_PREFIXES);
            assert_eq!(
                counts.small_target, 0,
                "A11Y-11 RunningBoard {size:?} SmallTarget must be 0, got {counts:?}"
            );
        }
    }

    #[inline(never)]
    fn assert_rich_running_targets_and_overflow(viewport: (f32, f32), tag: &str) {
        let rt = run_rt(rich_running_state(), viewport);
        assert_no_horizontal_overflow(&rt, "workspace-board-running", tag);

        let small: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.rule == A11yAuditRule::SmallTarget
                    && i.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("running-"))
            })
            .collect();
        assert!(
            small.is_empty(),
            "A11Y-11 [{tag}] SmallTarget issues on running-* must be 0, got:\n{small:#?}"
        );

        for key in [
            "running-win-24h",
            "running-win-3d",
            "running-win-7d",
            "running-tl-toggle",
            "running-tl-range-24h",
            "running-tl-range-3d",
            "running-tl-range-7d",
            "running-tl-pin-402-sched-402-0",
            "running-detail-open-session",
            "running-matrix-open-401",
            "running-matrix-stop-401",
            "running-matrix-task-401-401-9",
            "running-matrix-sched-402-sched-402",
            "running-appr-review-appr-401",
            "running-working-open-401",
            "running-recent-402",
        ] {
            let r = rect_of(&rt, key);
            assert!(
                r[2] >= 24.0 && r[3] >= 24.0,
                "A11Y-11 [{tag}]: `{key}` target {r:?} must be at least 24x24 pt"
            );
        }
    }

    #[test]
    fn a11y11_running_targets_24pt() {
        assert_demo_running_targets_24pt();
        assert_rich_running_targets_and_overflow(WIDE, "a11y11-running-wide");
        assert_rich_running_targets_and_overflow(SMALL, "a11y11-running-small");
    }

    fn tab_until(rt: &mut Runtime<DesktopState>, clock: &mut f64, target_key: &str) {
        for _ in 0..400usize {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.focused && e.key.as_deref() == Some(target_key))
            {
                return;
            }
        }
        panic!("A11Y-11: Tab did not reach `{target_key}` within 400 presses");
    }

    #[inline(never)]
    fn assert_running_tab_walk_and_keys() {
        let st = demo_running_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_rt(st, WIDE);
        let mut clock = 2.0;

        let wide_stops = tab_walk_keys(&mut rt, &mut clock, "running-1280x800");
        for expected in [
            "running-win-24h",
            "running-win-3d",
            "running-win-7d",
            "running-tl-toggle",
            "running-tl-range-24h",
            "running-tl-range-3d",
            "running-tl-range-7d",
        ] {
            assert!(
                wide_stops.iter().any(|k| k == expected),
                "A11Y-11 wide Tab walk must reach `{expected}`, got: {wide_stops:?}"
            );
        }
        assert!(
            wide_stops.iter().any(|k| k.starts_with("running-matrix-open-")),
            "A11Y-11 wide Tab walk must reach running-matrix-open-*"
        );
        assert!(
            wide_stops.iter().any(|k| k.starts_with("running-matrix-stop-")),
            "A11Y-11 wide Tab walk must reach running-matrix-stop-*"
        );
        assert!(
            wide_stops.iter().any(|k| k.starts_with("running-appr-review-")),
            "A11Y-11 wide Tab walk must reach running-appr-review-*"
        );
        assert!(
            wide_stops.iter().any(|k| k.starts_with("running-working-open-")),
            "A11Y-11 wide Tab walk must reach running-working-open-*"
        );
        assert!(
            wide_stops.iter().any(|k| k.starts_with("running-recent-")),
            "A11Y-11 wide Tab walk must reach running-recent-*"
        );

        // Tab to running-win-3d, verify ring, and activate with Return.
        tab_until(&mut rt, &mut clock, "running-win-3d");
        assert!(
            has_focus_ring(&mut rt, clock + 0.05, ring_color),
            "A11Y-11: focused running-win-3d must draw the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.running_board_window_hours, 72,
            "A11Y-11: Return on running-win-3d must switch window to 72h"
        );

        // Tab to running-tl-range-7d, verify ring, and activate with Space.
        tab_until(&mut rt, &mut clock, "running-tl-range-7d");
        assert!(
            has_focus_ring(&mut rt, clock + 0.05, ring_color),
            "A11Y-11: focused running-tl-range-7d must draw the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.running_board_window_hours, 168,
            "A11Y-11: Space on running-tl-range-7d must switch window to 168h"
        );

        // Tab to running-working-open-101 and verify it draws the kit focus ring.
        tab_until(&mut rt, &mut clock, "running-working-open-101");
        assert!(
            has_focus_ring(&mut rt, clock + 0.05, ring_color),
            "A11Y-11: focused running-working-open-101 must draw the kit focus ring"
        );

        // Resize to 800x600 and verify Tab walk still reaches the controls cleanly.
        rt.set_viewport(SMALL, 1.0);
        for _ in 0..4 {
            clock += 0.05;
            rt.frame(clock);
        }
        let small_stops = tab_walk_keys(&mut rt, &mut clock, "running-800x600");
        assert!(
            small_stops.iter().any(|k| k == "running-tl-toggle")
                && small_stops.iter().any(|k| k == "running-win-24h")
                && small_stops.iter().any(|k| k.starts_with("running-working-open-")),
            "A11Y-11 800x600 Tab walk must still reach Running board controls"
        );
    }

    #[test]
    fn a11y11_running_tab_walk_and_keyboard_activation() {
        assert_running_tab_walk_and_keys();
    }
}
