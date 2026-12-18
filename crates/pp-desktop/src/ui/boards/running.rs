use std::collections::HashSet;

use pp_protocol::types::{ConversationId, RunningBoardTask, SessionListItem};
use pp_state::AppAction;
use pp_state::family::{at_work, relative_age};
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextStyle, Tx, WakeKey, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

use super::{
    WorkState, action_chip, format_future_delta, icon_action_chip, model_badge, open_room,
    reference_now_ms, small_pill, strip_markdown_preview, work_state_icon,
};

// ---------------------------------------------------------------------------
// 2B. Running Board
// ---------------------------------------------------------------------------

/// Board width below which the header moves the window selector (`24h | 3d | 7d`)
/// onto a second line below the title so `Refresh` and `Close` never get pushed out.
const NARROW_HEADER_WIDTH: f32 = 560.0;

/// Confirmation window in seconds for two-step schedule deletion (`web/running-board.js`).
const DELETE_SCHEDULE_CONFIRM_SECS: f64 = 4.0;

/// Namespace inside `DesktopState::surface_pending` for armed schedule-delete timestamps.
const RUNNING_SCHED_CONFIRM_SCOPE: &str = "__board:running-sched-delete-confirm";

/// Keyed wake handle for expiring armed schedule-delete confirmations.
const RUNNING_SCHED_WAKE_KEY: WakeKey = WakeKey::new(0x5255_4E53_4348);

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
    let narrow_header = running_board_width(s) < NARROW_HEADER_WIDTH;

    // Header: Title, window selector (24h | 3d | 7d), Refresh, Close
    let mut win_seg = row()
        .key("running-win-seg")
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
                .radius(8.0)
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
                        .font(TextStyle::new(14.5, 640.0).lh(18.0))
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
                    .gap(8.0)
                    .items_center()
                    .flex_wrap()
                    .child(win_seg),
            );
    } else {
        header = header.child(
            row()
                .key("running-board-header-top")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .child(title_block)
                .child(win_seg)
                .child(actions_row),
        );
    }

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
    // A room that the person left gets no views (X-236): only the open room adds its approvals.
    let open = s
        .app
        .active_session
        .and_then(|cid| open_room(s, cid).map(|room| (cid, room)));
    if let Some((cid, room)) = open {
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
        text: String,
        next: u64,
        repeat: Option<String>,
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
    if let Some((cid, room)) = open {
        for sc in &room.schedules {
            if seen_sched.insert((cid, sc.id.clone())) {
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
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .padding(if narrow_header { 14.0 } else { 20.0 })
        .gap(16.0);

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
                            .fluid()
                            .gap(2.0)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                            .child(
                                text(&ar.session_title)
                                    .font(k.ty.ui_medium)
                                    .color(t.text)
                                    .truncate()
                                    .fluid(),
                            )
                            .child(
                                text(format!("{} · {}", ar.tool, ar.subject))
                                    .font(TextStyle::new(11.5, 500.0).mono().lh(15.0))
                                    .color(t.warn)
                                    .truncate()
                                    .fluid(),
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

            let mut info_col = col()
                .grow(1.0)
                .fluid()
                .gap(2.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                .child(
                    text(&wr.title)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate()
                        .fluid(),
                )
                .child(
                    text(meta_parts.join(" · "))
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            if !wr.step.is_empty() {
                info_col = info_col.child(
                    text(strip_markdown_preview(&wr.step))
                        .font(TextStyle::new(11.0, 480.0).mono().lh(14.0))
                        .color(t.faint)
                        .truncate()
                        .fluid(),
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

    // Render Active Tasks lanes grouped by kind (Shell, Background, Extension commands, Other)
    if task_rows.is_empty() {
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
            let group_items: Vec<&TaskRow> =
                task_rows.iter().filter(|r| r.group == group).collect();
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
                let open_a11y = format!("{task_label_preview} — {sub_line}");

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
                                .gap(2.0)
                                .child(
                                    text(&task_label_preview)
                                        .font(TextStyle::new(12.0, 520.0).mono().lh(15.0))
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
            sched_rows.len(),
            t.spark,
            &t,
            k,
        ));

    if sched_rows.is_empty() {
        sched_lane = sched_lane.child(render_empty_card(
            "running-lane-schedules-empty",
            "No upcoming scheduled runs.",
            &t,
            k,
        ));
    } else {
        for sc in sched_rows {
            let cid = sc.conv_id;
            let sid_pause = sc.sched_id.clone();
            let sid_cancel = sc.sched_id.clone();
            let next_paused = !sc.paused;
            let confirming = is_schedule_delete_armed(s, cid, &sc.sched_id);
            let when_txt = if sc.paused {
                "paused".to_string()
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

            let delete_btn = el()
                .key(format!("running-sched-cancel-{cid}-{}", sc.sched_id))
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
                .child(text(delete_label).font(k.ty.small_medium).color(t.err));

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
                    .border(1.0, t.hair)
                    .hover_fill(t.card_raised)
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(8.0)
                            .items_center()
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
                                    .truncate()
                                    .grow(1.0)
                                    .fluid(),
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
                            )),
                    )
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
                top_row = top_row.child(
                    text(age)
                        .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                        .color(t.faint),
                );
            }

            let mut meta_row = row()
                .w_full()
                .min_w(0.0)
                .gaps(4.0, 8.0)
                .items_center()
                .flex_wrap();
            let folder = sess.folder_basename();
            if !folder.is_empty() {
                meta_row = meta_row.child(
                    text(folder)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            }
            if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
                meta_row = meta_row.child(model_badge(model.to_string(), false, &t));
            }
            if let Some(sp) = sess.spend.filter(|&x| x >= 0.01) {
                meta_row = meta_row.child(
                    text(format!("${sp:.2}"))
                        .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                        .color(t.muted),
                );
            }

            let card = row()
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
                .child(col().grow(1.0).fluid().gap(3.0).child(top_row).child(meta_row));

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
        .child(body.scroll_bar(k))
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
}
