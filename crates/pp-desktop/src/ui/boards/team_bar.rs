use std::collections::HashSet;

use pp_protocol::types::{
    ApprovalRequest, ConversationId, SessionApprovalBrief, SessionListItem,
};
use pp_state::{AppAction, ColumnWidth, RoomState};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};
use crate::ui::working_mark::{WorkingKind, working_mark};
use crate::worker::BackendCommand;

use super::{
    TEAM_BAR_ACTIVE_LIMIT, TEAM_BAR_FINISHED_LIMIT,
    TEAM_BAR_FINISHED_WINDOW_MS, TeamItem, TeamKind, WorkState, action_chip,
    icon_action_chip, model_badge, open_room, peek_snippet,
    reference_now_ms, strip_markdown_preview, work_state_icon,
};

/// Matches web `ALLOW_LENGTH` / `wholeOnTile` (`web/peeks.js:46, 548-549`):
/// a call may be allowed inline only when its whole subject fits on one line.
const TILE_ALLOW_MAX_CHARS: usize = 80;

pub(crate) fn whole_on_tile(subject: &str) -> bool {
    subject.chars().count() <= TILE_ALLOW_MAX_CHARS
        && !subject.contains('\n')
        && !subject.contains('\r')
}

/// Viewers read and chat; they never steer Pi (`canSteer` in `web/people-state.js`).
pub(crate) fn can_steer(s: &DesktopState) -> bool {
    !s.app.user.role.eq_ignore_ascii_case("viewer")
}

#[derive(Debug, Clone)]
struct TeamApproval {
    id: String,
    conversation_id: ConversationId,
    tool: String,
    subject: String,
    requested_by: Option<String>,
    is_form: bool,
    owner_only: bool,
}

impl TeamApproval {
    fn from_request(a: &ApprovalRequest, fallback_conv_id: ConversationId) -> Self {
        let subject = if !a.subject.is_empty() {
            a.subject.clone()
        } else {
            a.command.clone().unwrap_or_default()
        };
        let is_form = a
            .form
            .as_ref()
            .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false));
        let conversation_id = a
            .conversation_id
            .filter(|&id| id != 0)
            .unwrap_or(fallback_conv_id);
        Self {
            id: a.id.clone(),
            conversation_id,
            tool: a.tool.clone(),
            subject,
            requested_by: a.requested_by.clone(),
            is_form,
            owner_only: a.owner_only.unwrap_or(false),
        }
    }

    fn from_brief(a: &SessionApprovalBrief, fallback_conv_id: ConversationId) -> Self {
        let conversation_id = if a.conversation_id != 0 {
            a.conversation_id
        } else {
            fallback_conv_id
        };
        Self {
            id: a.id.clone(),
            conversation_id,
            tool: a.tool.clone(),
            subject: a.subject.clone(),
            requested_by: a.requested_by.clone(),
            is_form: a.form == Some(true),
            owner_only: false,
        }
    }

    fn display_label(&self) -> String {
        if !self.subject.trim().is_empty() {
            format!("{} · {}", self.tool, self.subject)
        } else {
            self.tool.clone()
        }
    }

    fn is_whole(&self) -> bool {
        whole_on_tile(&self.subject)
    }
}

/// The approval that `conv_id` waits on: from the open `room` (the full card), else from the
/// session list (its own row, or the oldest call of the open room's session, web `team-bar.js`
/// `subagentCall`). Never from a room that the person left: it gets no views (X-236).
fn lookup_team_approval(
    s: &DesktopState,
    room: Option<&RoomState>,
    conv_id: ConversationId,
) -> Option<TeamApproval> {
    if let Some(r) = room
        && let Some(a) = r.approvals.iter().find(|a| a.conversation_id == Some(conv_id))
    {
        return Some(TeamApproval::from_request(a, conv_id));
    }
    if let Some(target_room) = open_room(s, conv_id)
        && let Some(a) = target_room
            .approvals
            .iter()
            .find(|a| a.conversation_id == Some(conv_id))
            .or_else(|| target_room.approvals.first())
    {
        return Some(TeamApproval::from_request(a, conv_id));
    }
    if let Some(sess) = s.app.session_by_id(conv_id)
        && let Some(a) = &sess.approval
    {
        return Some(TeamApproval::from_brief(a, conv_id));
    }
    if let Some(r) = room
        && let Some(parent_sess) = s.app.session_by_id(r.header.id)
        && let Some(a) = &parent_sess.approval
        && a.conversation_id == conv_id
    {
        return Some(TeamApproval::from_brief(a, conv_id));
    }
    None
}

/// Non-owners cannot allow a call triggered by their own message when `approvalRule === "others"`.
pub(crate) fn is_own_call(s: &DesktopState, requested_by: Option<&str>) -> bool {
    s.app.server_meta.approval_rule.as_deref() == Some("others")
        && !s.app.user.role.eq_ignore_ascii_case("owner")
        && !s.app.user.id.is_empty()
        && requested_by == Some(s.app.user.id.as_str())
}

fn is_own_approval(s: &DesktopState, approval: &TeamApproval) -> bool {
    is_own_call(s, approval.requested_by.as_deref())
}

fn is_owner_blocked(s: &DesktopState, approval: &TeamApproval) -> bool {
    approval.owner_only && !s.app.user.role.eq_ignore_ascii_case("owner")
}

#[derive(Debug, Clone)]
struct LiveJob {
    command: String,
    queued: bool,
}

/// The jobs of worker `conv_id` that run now. Outside Stop confirm, the team bar uses only
/// `session.background` from the session list (web `team-bar.js` `workerItem(session, undefined)`),
/// never a stale left room (X-236) or an old Running board fetch (X-256). When Stop confirm is
/// open, it reads the lazily loaded room background list (web `team-bar.js` `StopConfirm`).
fn worker_live_jobs(s: &DesktopState, conv_id: ConversationId) -> Vec<LiveJob> {
    let listed = if s.team_bar_stop_confirm == Some(conv_id) {
        s.app.rooms.get(&conv_id)
    } else {
        open_room(s, conv_id)
    };
    if let Some(r) = listed {
        return r
            .background
            .iter()
            .filter(|t| matches!(t.status.as_str(), "running" | "starting"))
            .map(|t| LiveJob {
                command: t.command.clone(),
                queued: t.queued,
            })
            .collect();
    }
    Vec::new()
}

fn worker_job_count(s: &DesktopState, conv_id: ConversationId, live_jobs: &[LiveJob]) -> usize {
    let reported = s
        .app
        .session_by_id(conv_id)
        .and_then(|sess| sess.background)
        .unwrap_or(0) as usize;
    live_jobs.len().max(reported)
}

fn is_item_busy(s: &DesktopState, item: &TeamItem) -> bool {
    match item.kind {
        TeamKind::Subagent => matches!(item.state, WorkState::Waiting | WorkState::Working),
        TeamKind::LinkedWorker => s.app.session_by_id(item.conv_id).is_some_and(|sess| {
            sess.busy || sess.waiting || sess.approval.is_some() || sess.limited.is_some()
        }),
    }
}

fn format_job_words(live_jobs: &[LiveJob], job_count: usize) -> String {
    if live_jobs.len() == 1 && !live_jobs[0].command.trim().is_empty() {
        format!("its job {}", live_jobs[0].command.trim())
    } else if job_count == 1 {
        "its 1 job".to_string()
    } else {
        format!("its {job_count} jobs")
    }
}

/// Draws the focus ring inside full-bleed rows so a rounded card or scroll clip never cuts it.
fn inset_focus_ring(content: El, k: &Kit) -> El {
    let width = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k))
        .width;
    content.focus_ring(width, -width, k.c.border_focus)
}

/// Disclosure button (role button, expanded state, focus ring, Return and Space).
fn disclosure_button(
    content: El,
    label: impl Into<String>,
    expanded: bool,
    inset: bool,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let hit = content.cursor(Cursor::Pointer).hit();
    let ringed = if inset {
        inset_focus_ring(hit, k)
    } else {
        kit_focus_ring(hit, k)
    };
    headless::Button::new(ringed)
        .label(label)
        .expanded(expanded)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

/// Full-bleed action button inside the clipped team-bar card with an inset focus ring.
fn inset_button(
    content: El,
    label: impl Into<String>,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let ringed = inset_focus_ring(content.cursor(Cursor::Pointer).hit(), k);
    headless::Button::new(ringed)
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

fn open_team_target(
    s: &mut DesktopState,
    kind: TeamKind,
    item_id: ConversationId,
    target_id: ConversationId,
) {
    if kind == TeamKind::Subagent && target_id == item_id {
        s.open_subagent(target_id);
    } else {
        s.switch_to_session(target_id);
    }
}

// ===========================================================================
// 1. In-Session Work / Team Bar (mounted directly above Composer)
// ===========================================================================

/// The step of a live worker (`web/team-bar.js` `stepOf`): its text, cut to 80 characters with
/// an ellipsis, and its ETA. A step from an earlier run says nothing of this one.
fn worker_step(sess: &SessionListItem, state: WorkState) -> Option<super::TeamStep> {
    if !matches!(
        state,
        WorkState::Waiting | WorkState::Working | WorkState::Queued
    ) {
        return None;
    }
    let step = sess.step.as_ref()?;
    if step.text.trim().is_empty() {
        return None;
    }
    if let Some(run_at) = sess.run_at
        && step.at < run_at
    {
        return None;
    }
    let text = if step.text.chars().count() >= 80 && !step.text.ends_with(['.', '!', '?', '…']) {
        format!("{}…", step.text)
    } else {
        step.text.clone()
    };
    Some(super::TeamStep {
        text,
        eta: step.eta,
    })
}

/// A linked worker's git worktree branch tag.
fn worker_worktree(sess: &SessionListItem) -> Option<String> {
    sess.worktree
        .as_ref()
        .map(|w| w.branch.trim().to_string())
        .filter(|branch| !branch.is_empty())
}

/// A linked worker's row tags, in the web's order (`web/team-bar.js`): waiting messages,
/// running jobs, queued heavy jobs, and spend from $0.01.
fn worker_tags(sess: &SessionListItem, state: WorkState) -> Vec<String> {
    let running = sess.background.unwrap_or(0);
    let queued_heavy = sess.background_queued.unwrap_or(0);
    let active_jobs = running.saturating_sub(queued_heavy);
    let mut tags = Vec::new();
    let waiting = sess.queued.unwrap_or(0);
    if waiting > 0 {
        tags.push(if waiting == 1 {
            "1 message waits".to_string()
        } else {
            format!("{waiting} messages wait")
        });
    }
    if active_jobs > 0 {
        tags.push(if active_jobs == 1 {
            "1 job runs".to_string()
        } else {
            format!("{active_jobs} jobs run")
        });
    }
    if queued_heavy > 0 && state != WorkState::Queued {
        tags.push(if queued_heavy == 1 {
            "1 heavy job queued".to_string()
        } else {
            format!("{queued_heavy} heavy jobs queued")
        });
    }
    let spend = sess.spend.unwrap_or(0.0);
    if spend >= 0.01 {
        tags.push(format!("${spend:.2}"));
    }
    tags
}

/// Minutes left of a step ETA, as the row draws it (`web/team-bar.js` `leftOf`): overdue steps
/// show "+Xm over" once past 2 minutes.
fn step_eta_label(eta_ms: u64, now_ms: u64) -> String {
    let diff = eta_ms as i128 - now_ms as i128;
    let left = ((diff as f64) / 60_000.0 + 0.5).floor() as i64;
    if left >= 1 {
        format!("~{left} min left")
    } else if left <= -2 {
        format!("+{}m over", left.abs())
    } else {
        "due now".to_string()
    }
}

pub(super) fn collect_team_bar_items(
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

        let asked = sub
            .asked
            .as_deref()
            .or(sub.task.as_deref())
            .map(strip_markdown_preview)
            .filter(|a| !a.is_empty());
        let approval_hit = lookup_team_approval(s, Some(room), sub.conversation_id);
        let snippet = if let Some(err) = sub.error.as_deref().filter(|e| !e.trim().is_empty()) {
            strip_markdown_preview(err)
        } else if let Some(ref appr) = approval_hit {
            appr.display_label()
        } else if let Some(ab) = &sub.approval {
            if !ab.subject.trim().is_empty() {
                format!("{} · {}", ab.tool, ab.subject)
            } else {
                ab.tool.clone()
            }
        } else if state == WorkState::Working && sub.limited.is_some() {
            "Waiting to retry".to_string()
        } else if state == WorkState::Working {
            // A working subagent says what it does now, its task under it (web `nowDoing`, CH-01).
            peek_snippet(s, sub.conversation_id, true).unwrap_or_default()
        } else {
            asked.clone().unwrap_or_default()
        };
        let asked = asked.filter(|a| *a != snippet);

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
            asked,
            approval_id: approval_hit.map(|a| a.id),
            unresolved_failure: unresolved,
            dismiss_at: ts,
            timestamp: ts,
            spend,
            step: None,
            worktree: None,
            tags: Vec::new(),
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

        let live_jobs = worker_live_jobs(s, sess.id);
        let has_bg = worker_job_count(s, sess.id, &live_jobs) > 0;
        let has_bg_queued = sess.background_queued.unwrap_or(0) > 0
            || live_jobs.iter().any(|job| job.queued);
        let state = if sess.approval.is_some() || sess.waiting {
            WorkState::Waiting
        } else if sess.busy || sess.limited.is_some() {
            WorkState::Working
        } else if has_bg_queued || sess.queued.unwrap_or(0) > 0 {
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

        let approval_hit = lookup_team_approval(s, Some(room), sess.id);
        let snippet = if let Some(fail) = sess.failure.as_deref().filter(|f| !f.trim().is_empty())
        {
            strip_markdown_preview(fail)
        } else if let Some(ref appr) = approval_hit {
            appr.display_label()
        } else if let Some(card) = sess.card.as_ref().filter(|c| !c.title.trim().is_empty()) {
            format!("card: {}", strip_markdown_preview(&card.title))
        } else if sess.limited.is_some() {
            "Waiting to retry".to_string()
        } else {
            peek_snippet(s, sess.id, state == WorkState::Working).unwrap_or_default()
        };

        let item = TeamItem {
            conv_id: sess.id,
            kind: TeamKind::LinkedWorker,
            name: sess.display_title().to_string(),
            state,
            runs_on: None,
            model_fallback: sess.model.clone(),
            snippet,
            asked: None,
            approval_id: approval_hit.map(|a| a.id),
            unresolved_failure: unresolved,
            dismiss_at: ts,
            timestamp: ts,
            spend: sess.spend.unwrap_or(0.0),
            step: worker_step(sess, state),
            worktree: worker_worktree(sess),
            tags: worker_tags(sess, state),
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

/// How many linked sessions of `room` the team bar shows.
pub(crate) fn team_bar_links(s: &DesktopState, room: &RoomState) -> usize {
    let (active, finished) = collect_team_bar_items(s, room, reference_now_ms(s, Some(room)));
    active
        .iter()
        .chain(&finished)
        .filter(|item| item.kind == TeamKind::LinkedWorker)
        .count()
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
        return el().h(0.0);
    }

    let t = k.ext::<PocketTokens>();
    let is_finished_only = active_items.is_empty() && !held;

    let mut c_waiting = 0usize;
    let mut c_working = 0usize;
    let mut c_queued = 0usize;
    let mut c_jobs = 0usize;
    let mut c_failed_active = 0usize;
    let mut total_spend = 0.0f64;
    let mut max_item_ts = 0u64;

    for it in &active_items {
        match it.state {
            WorkState::Waiting => c_waiting += 1,
            WorkState::Working => c_working += 1,
            WorkState::Queued => c_queued += 1,
            WorkState::Failed => c_failed_active += 1,
            WorkState::Stopped | WorkState::Done => {
                if it.kind == TeamKind::LinkedWorker {
                    let jobs = worker_live_jobs(s, it.conv_id);
                    if worker_job_count(s, it.conv_id, &jobs) > 0 {
                        c_jobs += 1;
                    }
                }
            }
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
        let mut toggle_parts = vec!["Team".to_string()];
        if !finished_summary.is_empty() {
            toggle_parts.push(finished_summary.clone());
        }
        if total_spend >= 0.01 {
            toggle_parts.push(format!("${total_spend:.2}"));
        }
        let toggle_label = toggle_parts.join(" ");

        let mut toggle_area = row()
            .key(format!("team-bar-toggle-{conv_id}"))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(24.0)
            .py(2.0)
            .gap(7.0)
            .items_center()
            .radius(t.r_row)
            .child(icons::svg(&icons::FORK, 13.0, t.muted).a11y_hidden())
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

        let toggle_btn = disclosure_button(
            toggle_area,
            toggle_label,
            is_open,
            false,
            k,
            move |s: &mut DesktopState| {
                let cur = s
                    .team_bar_open
                    .get(&conv_id)
                    .copied()
                    .unwrap_or(default_open);
                s.team_bar_open.insert(conv_id, !cur);
            },
        );

        let clear_ghost = sheet_button(
            el().key(format!("team-bar-clear-ghost-{conv_id}"))
                .min_w(24.0)
                .min_h(24.0)
                .h(24.0)
                .px(7.0)
                .center()
                .radius(t.r_row)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.well)
                .child(text("Clear").font(k.ty.small_medium).color(t.muted)),
            "Clear",
            false,
            k,
            move |s: &mut DesktopState| {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                let cutoff = now_ms
                    .max(ref_now_ms)
                    .max(max_item_ts.saturating_add(1));
                s.app.work_cleared_at.insert(conv_id, cutoff);
                s.team_bar_open.remove(&conv_id);
                s.save_prefs();
            },
        );

        let chevron_label = if is_open { "Hide team" } else { "Show team" };
        let chevron_btn = disclosure_button(
            row()
                .key(format!("team-bar-chevron-{conv_id}"))
                .size(24.0, 24.0)
                .center()
                .radius(t.r_row)
                .hover_fill(t.well)
                .help(chevron_label)
                .child(
                    icons::svg(
                        if is_open {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        14.0,
                        t.muted,
                    )
                    .a11y_hidden(),
                ),
            chevron_label,
            is_open,
            false,
            k,
            move |s: &mut DesktopState| {
                let cur = s
                    .team_bar_open
                    .get(&conv_id)
                    .copied()
                    .unwrap_or(default_open);
                s.team_bar_open.insert(conv_id, !cur);
            },
        );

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
            .child(toggle_btn)
            .child(clear_ghost)
            .child(chevron_btn)
    } else {
        // Folded header (BarSummary): up to 6 clean 7px status dots + natural counts + lead snippet
        let mut dots = row().gap(4.0).items_center().a11y_hidden();
        for it in active_items.iter().take(6) {
            let runs_jobs = matches!(it.state, WorkState::Stopped | WorkState::Done)
                && it.kind == TeamKind::LinkedWorker
                && {
                    let jobs = worker_live_jobs(s, it.conv_id);
                    worker_job_count(s, it.conv_id, &jobs) > 0
                };
            let dot_col = if runs_jobs {
                t.brand
            } else {
                it.state.dot_color(&t)
            };
            // OWN-1c: working, waiting and job-running dots pulse, 1.4 s
            // (`web/team-bar.js:835-842`, `web/style.css:24491-24494`, `:31304-31307`).
            let pulses = runs_jobs || matches!(it.state, WorkState::Working | WorkState::Waiting);
            dots = dots.child(if pulses {
                working_mark(
                    WorkingKind::Pulse,
                    7.0,
                    dot_col,
                    &format!("team-dot-{conv_id}-{}", it.conv_id),
                    &t,
                )
            } else {
                el().size(7.0, 7.0).radius(t.r_round).fill(dot_col)
            });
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
            let lbl = if !can_steer(s) {
                format!("{c_waiting} waiting")
            } else if c_waiting == 1 {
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
        if c_jobs > 0 {
            let lbl = if c_jobs == 1 {
                "1 runs a job".to_string()
            } else {
                format!("{c_jobs} run jobs")
            };
            count_segments.push((lbl, t.brand));
        }
        if c_failed_active > 0 {
            count_segments.push((format!("{c_failed_active} failed"), t.err));
        }
        if count_segments.is_empty() && held {
            count_segments.push(("Reports held".to_string(), t.warn));
        }

        let counts_text = count_segments
            .iter()
            .map(|(lbl, _)| lbl.as_str())
            .collect::<Vec<_>>()
            .join(" · ");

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

        let mut summary_parts = Vec::new();
        if !counts_text.is_empty() {
            summary_parts.push(counts_text);
        }
        if !lead_snippet.is_empty() {
            summary_parts.push(lead_snippet.clone());
        }
        if total_spend >= 0.01 {
            summary_parts.push(format!("${total_spend:.2}"));
        }
        let summary_label = if summary_parts.is_empty() {
            if is_open { "Hide team" } else { "Show team" }.to_string()
        } else {
            summary_parts.join(" ")
        };

        let mut bar = row()
            .key(format!("team-bar-summary-{conv_id}"))
            .w_full()
            .min_w(24.0)
            .min_h(34.0)
            .px(12.0)
            .py(6.0)
            .gap(9.0)
            .items_center()
            .fill(t.card)
            .hover_fill(t.card_raised);

        if !active_items.is_empty() {
            bar = bar.child(dots);
        }
        bar = bar.child(counts_row);

        if !lead_snippet.is_empty() {
            let mut snippet = text(lead_snippet)
                .font(k.ty.small)
                .color(t.faint)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0);
            if let Some(item) = active_items
                .first()
                .filter(|it| it.state == WorkState::Working)
            {
                snippet = crate::app_state::PeekTarget::Summary(conv_id, item.conv_id)
                    .watch(snippet.key(format!("team-folded-peek-{}", item.conv_id)));
            }
            bar = bar.child(snippet);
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

        let bar = bar.child(
            icons::svg(
                if is_open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                },
                14.0,
                t.muted,
            )
            .a11y_hidden(),
        );

        disclosure_button(
            bar,
            summary_label,
            is_open,
            true,
            k,
            move |s: &mut DesktopState| {
                let cur = s
                    .team_bar_open
                    .get(&conv_id)
                    .copied()
                    .unwrap_or(default_open);
                s.team_bar_open.insert(conv_id, !cur);
            },
        )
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
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, border_color)
        .clip_rounded(t.r_card);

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
                rows_col = rows_col.child(render_team_item_row(s, room, item, &t, k));
            }

            let footer = if finished_items.len() > TEAM_BAR_FINISHED_LIMIT {
                let extra = finished_items.len() - TEAM_BAR_FINISHED_LIMIT;
                let more_label = format!("{extra} more · Open Subagents Board");
                inset_button(
                    row()
                        .key(format!("team-bar-more-finished-{conv_id}"))
                        .w_full()
                        .min_h(24.0)
                        .px(12.0)
                        .py(7.0)
                        .gap(5.0)
                        .items_center()
                        .fill(t.well)
                        .hover_fill(t.card_raised)
                        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                        .child(
                            text(&more_label)
                                .font(k.ty.small_medium)
                                .color(t.link),
                        )
                        .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link).a11y_hidden()),
                    more_label,
                    k,
                    |s: &mut DesktopState| {
                        s.open_workspace_board(WorkspaceBoard::Subagents);
                    },
                )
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
                    .child(sheet_button(
                        row()
                            .key(format!("team-bar-board-link-{conv_id}"))
                            .min_w(24.0)
                            .min_h(24.0)
                            .px(7.0)
                            .py(3.0)
                            .gap(4.0)
                            .items_center()
                            .radius(t.r_row)
                            .hover_fill(t.card_raised)
                            .child(
                                text("Open Subagents Board")
                                    .font(k.ty.small_medium)
                                    .color(t.link),
                            )
                            .child(
                                icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link).a11y_hidden(),
                            ),
                        "Open Subagents Board",
                        false,
                        k,
                        |s: &mut DesktopState| {
                            s.open_workspace_board(WorkspaceBoard::Subagents);
                        },
                    ))
            };

            card = card
                .child(el().w_full().h(1.0).fill(t.hair))
                .child(rows_col.pocket_scroll_bar(k))
                .child(footer);
        } else {
            let mut rendered_any = false;
            for item in active_items.iter().take(TEAM_BAR_ACTIVE_LIMIT) {
                if rendered_any {
                    rows_col = rows_col.child(el().w_full().h(1.0).fill(t.hair));
                }
                rows_col = rows_col.child(render_team_item_row(s, room, item, &t, k));
                rendered_any = true;
            }

            if active_items.len() > TEAM_BAR_ACTIVE_LIMIT {
                if rendered_any {
                    rows_col = rows_col.child(el().w_full().h(1.0).fill(t.hair));
                }
                let more_active_label = format!("Show all {} active", active_items.len());
                rows_col = rows_col.child(inset_button(
                    row()
                        .key(format!("team-bar-more-active-{conv_id}"))
                        .w_full()
                        .min_h(24.0)
                        .px(12.0)
                        .py(8.0)
                        .gap(6.0)
                        .items_center()
                        .hover_fill(t.card_raised)
                        .child(
                            text(&more_active_label)
                                .font(k.ty.small_medium)
                                .color(t.link),
                        )
                        .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link).a11y_hidden()),
                    more_active_label,
                    k,
                    |s: &mut DesktopState| {
                        s.open_workspace_board(WorkspaceBoard::Subagents);
                    },
                ));
                rendered_any = true;
            }

            if show_finished && !finished_items.is_empty() {
                for item in finished_items.iter().take(TEAM_BAR_FINISHED_LIMIT) {
                    if rendered_any {
                        rows_col = rows_col.child(el().w_full().h(1.0).fill(t.hair));
                    }
                    rows_col = rows_col.child(render_team_item_row(s, room, item, &t, k));
                    rendered_any = true;
                }

                if finished_items.len() > TEAM_BAR_FINISHED_LIMIT {
                    let extra = finished_items.len() - TEAM_BAR_FINISHED_LIMIT;
                    let more_fin_label = format!("{extra} more · Open Subagents Board");
                    rows_col = rows_col
                        .child(el().w_full().h(1.0).fill(t.hair))
                        .child(inset_button(
                            row()
                                .key(format!("team-bar-more-finished-{conv_id}"))
                                .w_full()
                                .min_h(24.0)
                                .px(12.0)
                                .py(8.0)
                                .gap(6.0)
                                .items_center()
                                .hover_fill(t.card_raised)
                                .child(
                                    text(&more_fin_label)
                                        .font(k.ty.small_medium)
                                        .color(t.link),
                                )
                                .child(
                                    icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link)
                                        .a11y_hidden(),
                                ),
                            more_fin_label,
                            k,
                            |s: &mut DesktopState| {
                                s.open_workspace_board(WorkspaceBoard::Subagents);
                            },
                        ));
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

            footer = footer.child(el().grow(1.0)).child(sheet_button(
                row()
                    .key(format!("team-bar-board-link-{conv_id}"))
                    .min_w(24.0)
                    .min_h(24.0)
                    .px(7.0)
                    .py(3.0)
                    .gap(4.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(t.card_raised)
                    .child(
                        text("Subagents board")
                            .font(k.ty.small_medium)
                            .color(t.link),
                    )
                    .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link).a11y_hidden()),
                "Subagents board",
                false,
                k,
                |s: &mut DesktopState| {
                    s.open_workspace_board(WorkspaceBoard::Subagents);
                },
            ));

            card = card
                .child(el().w_full().h(1.0).fill(t.hair))
                .child(rows_col.pocket_scroll_bar(k))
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

fn team_tag(label: &str, mono: bool, t: &PocketTokens) -> El {
    let mut style = TextStyle::new(11.0, 420.0).lh(16.0);
    if mono {
        style = style.mono();
    }
    text(label)
        .font(style)
        .color(t.muted)
        .px(7.0)
        .py(1.0)
        .radius(t.r_pill)
        .border(1.0, t.hair_strong)
}

fn render_team_item_row(
    s: &DesktopState,
    room: &RoomState,
    item: &TeamItem,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let item_id = item.conv_id;
    let kind = item.kind;
    let steer = can_steer(s);
    let stop_armed = s.team_bar_stop_confirm == Some(item_id);

    let approval = lookup_team_approval(s, Some(room), item_id).or_else(|| {
        item.approval_id.as_ref().map(|aid| TeamApproval {
            id: aid.clone(),
            conversation_id: item_id,
            tool: String::new(),
            subject: item.snippet.clone(),
            requested_by: None,
            is_form: false,
            owner_only: false,
        })
    });
    let whole_approval = approval.as_ref().is_some_and(|a| !a.is_form && a.is_whole());

    let live_jobs = if kind == TeamKind::LinkedWorker {
        worker_live_jobs(s, item_id)
    } else {
        Vec::new()
    };
    let job_count = if kind == TeamKind::LinkedWorker {
        worker_job_count(s, item_id, &live_jobs)
    } else {
        0
    };
    let is_busy = is_item_busy(s, item);
    let idle_with_jobs = !is_busy && job_count > 0;
    let stoppable = steer && (is_busy || job_count > 0);

    // Line 1: crisp status icon + optional fork icon + bold name + model badge + right actions
    let model_disp = item.model_display();
    let title_label = match &model_disp {
        Some((model_name, _)) => format!("{} {model_name}", item.name),
        None => item.name.clone(),
    };
    let mut title_click = row()
        .key(format!("team-row-open-{item_id}"))
        .grow(1.0)
        .fluid()
        .min_h(24.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_row)
        .child(el().size(16.0, 16.0).center().a11y_hidden().child(
            if item.state == WorkState::Working {
                // OWN-1c: a working row shows the spinner (`web/team-bar.js:540-546`).
                working_mark(
                    WorkingKind::Spinner,
                    12.0,
                    t.brand,
                    &format!("team-row-spinner-{item_id}"),
                    t,
                )
            } else {
                work_state_icon(item.state, 14.0, t)
            },
        ));

    if kind == TeamKind::LinkedWorker {
        title_click = title_click.child(icons::svg(&icons::FORK, 12.0, t.muted).a11y_hidden());
    }

    title_click = title_click.child(
        text(&item.name)
            .font(TextStyle::new(12.5, 600.0).lh(16.0))
            .color(t.text)
            .truncate()
            .fluid(),
    );

    if let Some((model_name, other)) = model_disp {
        title_click = title_click.child(model_badge(model_name, other, t));
    }

    let title_btn = sheet_button(
        title_click,
        title_label,
        false,
        k,
        move |s: &mut DesktopState| open_team_target(s, kind, item_id, item_id),
    );

    let mut actions = row()
        .key(format!("team-row-actions-{item_id}"))
        .gap(5.0)
        .items_center();
    let mut showed_primary_open = false;

    // Inline approval controls:
    // Allow / Deny only for a whole, non-form approval that this person may decide;
    // otherwise Open (opening the session at the approval) plus Decline (form) or Deny (when allowed).
    if let Some(appr) = &approval {
        let target_cid = appr.conversation_id;
        let aid = appr.id.clone();
        let owner_blocked = is_owner_blocked(s, appr);
        let own_call = is_own_approval(s, appr);

        if !steer || owner_blocked {
            actions = actions.child(action_chip(
                format!("team-approval-open-{item_id}"),
                "Open",
                t.brand_fill_ink,
                t.brand_fill,
                t.brand_fill,
                t.brand_fill_hover,
                t,
                k,
                move |s: &mut DesktopState| open_team_target(s, kind, item_id, target_cid),
            ));
            showed_primary_open = true;
        } else if appr.is_form {
            actions = actions
                .child(action_chip(
                    format!("team-decline-{item_id}"),
                    "Decline",
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.45),
                    t.err.alpha(0.22),
                    t,
                    k,
                    move |s: &mut DesktopState| {
                        s.send_command(BackendCommand::RespondApprovalWithValues {
                            id: aid.clone(),
                            allow: false,
                            values: None,
                        });
                    },
                ))
                .child(action_chip(
                    format!("team-approval-open-{item_id}"),
                    "Open",
                    t.brand_fill_ink,
                    t.brand_fill,
                    t.brand_fill,
                    t.brand_fill_hover,
                    t,
                    k,
                    move |s: &mut DesktopState| open_team_target(s, kind, item_id, target_cid),
                ));
            showed_primary_open = true;
        } else if !appr.is_whole() || own_call {
            actions = actions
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
                            id: aid.clone(),
                            allow: false,
                            values: None,
                        });
                    },
                ))
                .child(action_chip(
                    format!("team-approval-open-{item_id}"),
                    "Open",
                    t.brand_fill_ink,
                    t.brand_fill,
                    t.brand_fill,
                    t.brand_fill_hover,
                    t,
                    k,
                    move |s: &mut DesktopState| open_team_target(s, kind, item_id, target_cid),
                ));
            showed_primary_open = true;
        } else {
            let aid_allow = aid.clone();
            let aid_deny = aid;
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
    } else if item.state == WorkState::Waiting {
        let card_target = if kind == TeamKind::LinkedWorker {
            s.app
                .session_by_id(item_id)
                .and_then(|sess| sess.card.as_ref())
                .map(|c| {
                    if c.conversation_id != 0 {
                        c.conversation_id
                    } else {
                        item_id
                    }
                })
        } else {
            None
        };
        if let Some(card_cid) = card_target {
            actions = actions.child(action_chip(
                format!("team-card-open-{item_id}"),
                "Open card",
                t.brand_fill_ink,
                t.brand_fill,
                t.brand_fill,
                t.brand_fill_hover,
                t,
                k,
                move |s: &mut DesktopState| s.switch_to_session(card_cid),
            ));
        } else {
            actions = actions.child(action_chip(
                format!("team-approval-open-{item_id}"),
                "Open",
                t.brand_fill_ink,
                t.brand_fill,
                t.brand_fill,
                t.brand_fill_hover,
                t,
                k,
                move |s: &mut DesktopState| open_team_target(s, kind, item_id, item_id),
            ));
        }
        showed_primary_open = true;
    }

    // Stop / Stop jobs button (toggles inline confirm panel below the row)
    if stoppable {
        let stop_label = if idle_with_jobs { "Stop jobs" } else { "Stop" };
        let has_jobs = job_count > 0;
        let needs_bg_load = has_jobs && live_jobs.is_empty();
        actions = actions.child(action_chip(
            format!("team-stop-{item_id}"),
            stop_label,
            t.err,
            if stop_armed {
                t.err_soft
            } else {
                Color::TRANSPARENT
            },
            if stop_armed { t.err.alpha(0.45) } else { t.hair },
            t.err_soft,
            t,
            k,
            move |s: &mut DesktopState| {
                if s.team_bar_stop_confirm == Some(item_id) {
                    s.team_bar_stop_confirm = None;
                    s.team_bar_stop_jobs = false;
                } else {
                    s.team_bar_stop_confirm = Some(item_id);
                    s.team_bar_stop_jobs = has_jobs;
                    if needs_bg_load {
                        s.dispatch(AppAction::LoadBackground(item_id));
                    }
                }
            },
        ));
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

    // Subtle Open action with vector arrow (omitted when a primary Open button is already shown)
    if !showed_primary_open {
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
            move |s: &mut DesktopState| open_team_target(s, kind, item_id, item_id),
        ));
    }

    let line_one = row()
        .key(format!("team-row-head-{item_id}"))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(title_btn)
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

    // Step line: a live worker's step and its ETA (`web/team-bar.js` `team-step`).
    if let Some(step) = &item.step {
        let mut step_row = row()
            .key(format!("team-row-step-{item_id}"))
            .w_full()
            .min_w(0.0)
            .pl(22.0)
            .gap(8.0)
            .items_center()
            .child(
                text("Step")
                    .font(TextStyle::new(10.5, 600.0).lh(14.0))
                    .color(t.muted),
            )
            .child(
                text(&step.text)
                    .font(TextStyle::new(12.5, 420.0).lh(16.0))
                    .color(t.text)
                    .truncate()
                    .fluid(),
            );
        if let Some(eta) = step.eta {
            let local_now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            let now_ms = s
                .app
                .seen_clock
                .server_now(local_now)
                .unwrap_or(local_now);
            step_row = step_row.child(
                text(step_eta_label(eta, now_ms))
                    .font(TextStyle::new(12.0, 420.0).mono().lh(16.0))
                    .color(t.muted),
            );
        }
        item_col = item_col.child(step_row);
    }

    // Line 2: indented 22px cleanly under the title (never cut for a whole inline approval)
    if !item.snippet.is_empty() {
        let snippet_color = if item.state == WorkState::Failed {
            t.err
        } else if item.state == WorkState::Waiting {
            t.warn
        } else {
            t.muted
        };
        let snippet_text = if whole_approval {
            text(&item.snippet)
                .font(TextStyle::new(12.0, 420.0).mono().lh(16.0))
                .color(snippet_color)
                .flow()
        } else {
            text(&item.snippet)
                .font(TextStyle::new(12.0, 420.0).lh(16.0))
                .color(snippet_color)
                .truncate()
                .fluid()
        };
        item_col = item_col.child(sheet_button(
            col()
                .key(format!("team-row-snippet-{item_id}"))
                .w_full()
                .min_w(0.0)
                .min_h(24.0)
                .justify_center()
                .pl(22.0)
                .radius(t.r_row)
                .child(snippet_text),
            item.snippet.clone(),
            false,
            k,
            move |s: &mut DesktopState| open_team_target(s, kind, item_id, item_id),
        ));
    }
    if let Some(asked) = item.asked.as_deref() {
        item_col = item_col.child(
            col()
                .key(format!("team-row-asked-{item_id}"))
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .child(
                    text(asked)
                        .font(TextStyle::new(12.0, 420.0).lh(16.0))
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                ),
        );
    }

    // Row tags (`web/team-bar.js` `team-tags`): worker tags, then its git worktree branch.
    if !item.tags.is_empty() || item.worktree.is_some() {
        let mut tags_row = row()
            .key(format!("team-row-tags-{item_id}"))
            .w_full()
            .min_w(0.0)
            .pl(22.0)
            .gap(6.0)
            .items_center()
            .flex_wrap();
        for tag in &item.tags {
            tags_row = tags_row.child(team_tag(tag, false, t));
        }
        if let Some(branch) = &item.worktree {
            let worktree_tag = row()
                .gap(4.0)
                .items_center()
                .px(7.0)
                .py(1.5)
                .radius(t.r_control)
                .border(1.0, t.hair_strong)
                .child(icons::svg(&icons::FORK, 10.0, t.muted).a11y_hidden())
                .child(
                    text(branch)
                        .font(TextStyle::new(11.0, 420.0).mono().lh(16.0))
                        .color(t.muted),
                )
                .help("Its git worktree");
            tags_row = tags_row.child(worktree_tag);
        }
        item_col = item_col.child(tags_row);
    }

    // Inline Stop confirm panel (question + optional "Also stop its jobs" + Keep / Stop)
    if stop_armed && stoppable {
        let job_words = format_job_words(&live_jobs, job_count);
        let question = if idle_with_jobs {
            format!("Stop {job_words}? The worker hears that you stopped it.")
        } else if kind == TeamKind::LinkedWorker {
            format!(
                "Stop “{}”? Pi will be notified and won’t retry it.",
                item.name
            )
        } else {
            format!("Stop {}? Pi hears that you stopped it.", item.name)
        };

        let mut confirm_box = col()
            .key(format!("team-stop-confirm-box-{item_id}"))
            .w_full()
            .min_w(0.0)
            .mt(4.0)
            .padding(8.0)
            .gap(6.0)
            .radius(t.r_row)
            .fill(t.well)
            .border(1.0, t.err.alpha(0.32))
            .child(
                text(question)
                    .key(format!("team-stop-question-{item_id}"))
                    .font(k.ty.small)
                    .color(t.text)
                    .flow(),
            );

        if !idle_with_jobs && job_count > 0 {
            let checked = s.team_bar_stop_jobs;
            let mut checkbox = el()
                .key(format!("team-stop-also-jobs-box-{item_id}"))
                .size(14.0, 14.0)
                .mt(1.0)
                .center()
                .radius(t.r_row)
                .fill(if checked { t.brand_fill } else { t.card })
                .border(1.0, if checked { t.brand_fill } else { t.hair_strong });
            if checked {
                checkbox = checkbox.child(
                    icons::svg(&icons::CHECK, 10.0, t.brand_fill_ink)
                        .key(format!("team-stop-also-jobs-check-{item_id}"))
                        .a11y_hidden(),
                );
            }
            let cb_label = format!("Also stop {job_words}");
            let cb_row = row()
                .key(format!("team-stop-also-jobs-{item_id}"))
                .w_full()
                .min_w(0.0)
                .min_h(24.0)
                .py(4.0)
                .gap(6.0)
                .items_start()
                .radius(t.r_row)
                .cursor(Cursor::Pointer)
                .hit()
                .child(checkbox)
                .child(
                    text(&cb_label)
                        .font(k.ty.small)
                        .color(t.text)
                        .flow(),
                );
            let cb = headless::Checkbox::new(checked, kit_focus_ring(cb_row, k))
                .label(cb_label)
                .on_toggle(move |s: &mut DesktopState| {
                    s.team_bar_stop_jobs = !s.team_bar_stop_jobs;
                    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
                })
                .build()
                .press_on_return();
            confirm_box = confirm_box.child(cb);
        }

        let confirm_label = if idle_with_jobs { "Stop jobs" } else { "Stop" };
        let confirm_actions = row()
            .key(format!("team-stop-actions-{item_id}"))
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .items_center()
            .child(action_chip(
                format!("team-stop-cancel-{item_id}"),
                "Keep",
                t.muted,
                t.card,
                t.hair,
                t.card_raised,
                t,
                k,
                |s: &mut DesktopState| {
                    s.team_bar_stop_confirm = None;
                    s.team_bar_stop_jobs = false;
                },
            ))
            .child(icon_action_chip(
                format!("team-stop-confirm-{item_id}"),
                Some(&icons::STOP),
                confirm_label,
                None,
                t.ink_on(t.err),
                t.err,
                t.err,
                t.err.alpha(0.85),
                t,
                k,
                move |s: &mut DesktopState| {
                    let also_jobs = s.team_bar_stop_jobs;
                    s.team_bar_stop_confirm = None;
                    s.team_bar_stop_jobs = false;

                    if !idle_with_jobs {
                        s.dispatch(AppAction::Abort(item_id));
                    }

                    // The worker reads the job list itself, after the Abort: a confirm before
                    // `LoadBackground` returns still stops the jobs (X-102).
                    if kind == TeamKind::LinkedWorker && (idle_with_jobs || also_jobs) {
                        s.send_command(BackendCommand::StopWorkerBackgroundJobs {
                            conv_id: item_id,
                        });
                    }
                },
            ));

        item_col = item_col.child(confirm_box.child(confirm_actions));
    }

    if item.state == WorkState::Working {
        crate::app_state::PeekTarget::Team(room.header.id, item_id).watch(
            col()
                .key(format!("team-peek-{item_id}"))
                .w_full()
                .min_w(0.0)
                .child(item_col),
        )
    } else {
        item_col
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ApprovalRequest, BackgroundTaskItem, ConversationId, LinkRef, SessionApprovalBrief,
        SessionListItem, SubagentSummary,
    };
    use pp_state::{AppAction, RoomState};
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::horizontal_overflows;
    use crate::worker::BackendCommand;

    const PARENT_ID: ConversationId = 101;
    const NOW_MS: u64 = 1_760_000_000_000;

    fn run_app(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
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

    fn base_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_session = Some(PARENT_ID);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.team_bar_open.insert(PARENT_ID, true);

        let mut parent_room = RoomState::default();
        parent_room.header.id = PARENT_ID;
        parent_room.header.title = "Lead session".into();
        st.app.rooms.insert(PARENT_ID, parent_room);

        st.app.sessions.push(SessionListItem {
            id: PARENT_ID,
            title: Some("Lead session".into()),
            updated_at: NOW_MS,
            ..Default::default()
        });
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        (st, rx)
    }

    fn linked_worker(id: ConversationId, title: &str) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(title.into()),
            linked_from: Some(LinkRef { id: PARENT_ID }),
            updated_at: NOW_MS,
            ..Default::default()
        }
    }

    fn brief_approval(
        id: &str,
        conv_id: ConversationId,
        tool: &str,
        subject: &str,
        form: Option<bool>,
        requested_by: Option<&str>,
    ) -> SessionApprovalBrief {
        SessionApprovalBrief {
            id: id.into(),
            conversation_id: conv_id,
            tool: tool.into(),
            subject: subject.into(),
            reason: "Needs confirmation".into(),
            requested_by: requested_by.map(str::to_string),
            form,
            at: NOW_MS,
            count: 1,
        }
    }

    #[test]
    fn b108b_p188_form_approval_shows_open_and_decline_no_allow() {
        let (mut st, mut rx) = base_state();

        // Worker 201 waiting on a form approval via SessionApprovalBrief
        let mut w = linked_worker(201, "Deploy worker");
        w.waiting = true;
        w.busy = true;
        w.approval = Some(brief_approval(
            "appr-form-worker",
            201,
            "ask",
            "Choose deploy target",
            Some(true),
            None,
        ));
        st.app.sessions.push(w);

        // Subagent 202 waiting on a form approval via room.approvals
        let room = st.app.rooms.get_mut(&PARENT_ID).expect("parent room");
        room.subagents.push(SubagentSummary {
            conversation_id: 202,
            name: "planner".into(),
            waiting: Some(true),
            asked_at: Some(NOW_MS),
            ..Default::default()
        });
        room.approvals.push(ApprovalRequest {
            id: "appr-form-sub".into(),
            conversation_id: Some(202),
            tool: "ask".into(),
            subject: "Pick database migration strategy".into(),
            form: Some(json!({ "submit": "Send", "fields": [] })),
            ..Default::default()
        });

        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        // Neither form approval may offer Allow
        assert!(
            !has_key(&rt, "team-allow-201"),
            "form approval on worker must NOT render Allow"
        );
        assert!(
            !has_key(&rt, "team-allow-202"),
            "form approval on subagent must NOT render Allow"
        );
        assert!(
            !element_text_inside(&rt, "team-row-201").contains("Allow"),
            "worker form row must not contain Allow text"
        );
        assert!(
            !element_text_inside(&rt, "team-row-202").contains("Allow"),
            "subagent form row must not contain Allow text"
        );

        // Both must offer Open and Decline
        assert!(
            has_key(&rt, "team-approval-open-201"),
            "worker form approval must render Open button"
        );
        assert!(
            has_key(&rt, "team-approval-open-202"),
            "subagent form approval must render Open button"
        );
        assert_eq!(
            element_text_inside(&rt, "team-approval-open-201"),
            "Open"
        );
        assert!(
            has_key(&rt, "team-decline-201"),
            "worker form approval must render Decline button"
        );
        assert!(
            has_key(&rt, "team-decline-202"),
            "subagent form approval must render Decline button"
        );

        // Clicking Decline sends allow: false
        rt.click("team-decline-202");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: false,
                    values: None,
                } if id == "appr-form-sub"
            )),
            "Decline must send allow=false for appr-form-sub, got: {cmds:?}"
        );

        // Clicking Open navigates to the session where the approval waits
        rt.click("team-approval-open-201");
        rt.frame(0.016);
        assert_eq!(
            rt.state.app.active_session,
            Some(201),
            "Open on form approval must switch to the worker session"
        );
    }

    #[test]
    fn b108b_p188_plain_whole_approval_shows_allow_and_deny() {
        let (mut st, mut rx) = base_state();

        let mut w = linked_worker(201, "Build worker");
        w.waiting = true;
        w.busy = true;
        w.approval = Some(brief_approval(
            "appr-plain",
            201,
            "bash",
            "git status",
            None,
            None,
        ));
        st.app.sessions.push(w);

        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        assert!(
            has_key(&rt, "team-allow-201"),
            "plain whole approval must render Allow"
        );
        assert!(
            has_key(&rt, "team-deny-201"),
            "plain whole approval must render Deny"
        );
        assert!(
            !has_key(&rt, "team-approval-open-201"),
            "plain whole approval should not show approval Open override"
        );

        rt.click("team-allow-201");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: true,
                    values: None,
                } if id == "appr-plain"
            )),
            "Allow must send allow=true, got: {cmds:?}"
        );

        rt.click("team-deny-201");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: false,
                    values: None,
                } if id == "appr-plain"
            )),
            "Deny must send allow=false, got: {cmds:?}"
        );
    }

    #[test]
    fn b108b_p188_non_whole_approval_shows_open_no_allow() {
        let (mut st, mut rx) = base_state();

        // > 80 char single-line command whose approval lives in nested subagent 301
        let mut w1 = linked_worker(201, "Long cmd worker");
        w1.waiting = true;
        w1.busy = true;
        w1.approval = Some(brief_approval(
            "appr-long",
            301,
            "bash",
            &"a".repeat(85),
            None,
            None,
        ));
        st.app.sessions.push(w1);

        // Multiline command
        let mut w2 = linked_worker(202, "Multiline worker");
        w2.waiting = true;
        w2.busy = true;
        w2.approval = Some(brief_approval(
            "appr-multi",
            202,
            "bash",
            "echo first\necho second",
            None,
            None,
        ));
        st.app.sessions.push(w2);

        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        for id in [201u64, 202u64] {
            assert!(
                !has_key(&rt, &format!("team-allow-{id}")),
                "non-whole approval {id} must NOT render Allow"
            );
            assert!(
                has_key(&rt, &format!("team-approval-open-{id}")),
                "non-whole approval {id} must render Open"
            );
            assert!(
                has_key(&rt, &format!("team-deny-{id}")),
                "non-whole approval {id} must still render Deny"
            );
        }

        // Open navigates to approval.conversation_id (301), not just the worker row id (201)
        rt.click("team-approval-open-201");
        rt.frame(0.016);
        assert_eq!(
            rt.state.app.active_session,
            Some(301),
            "Open must navigate to approval.conversation_id"
        );
    }

    #[test]
    fn b108b_p188_own_approval_and_viewer_rules() {
        // 1) Non-owner member with approval_rule = "others" and own requested_by -> Open + Deny, NO Allow
        let (mut st, _rx) = base_state();
        st.app.server_meta.approval_rule = Some("others".into());
        st.app.user.id = "u-alice".into();
        st.app.user.role = "member".into();

        let mut w = linked_worker(201, "Alice worker");
        w.waiting = true;
        w.busy = true;
        w.approval = Some(brief_approval(
            "appr-own",
            201,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        ));
        st.app.sessions.push(w);

        let rt = run_app(st, (1280.0, 900.0));
        assert!(
            !has_key(&rt, "team-allow-201"),
            "non-owner must NOT get Allow on own call when approval_rule=others"
        );
        assert!(
            has_key(&rt, "team-approval-open-201"),
            "own-call blocked approval must offer Open"
        );
        assert!(
            has_key(&rt, "team-deny-201"),
            "non-owner may still Deny own call"
        );

        // 2) Owner with same approval_rule = "others" and own requested_by -> gets Allow + Deny
        let (mut st_owner, _rx2) = base_state();
        st_owner.app.server_meta.approval_rule = Some("others".into());
        st_owner.app.user.id = "u-alice".into();
        st_owner.app.user.role = "owner".into();
        let mut w_owner = linked_worker(201, "Alice worker");
        w_owner.waiting = true;
        w_owner.busy = true;
        w_owner.approval = Some(brief_approval(
            "appr-own",
            201,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        ));
        st_owner.app.sessions.push(w_owner);

        let rt_owner = run_app(st_owner, (1280.0, 900.0));
        assert!(
            has_key(&rt_owner, "team-allow-201"),
            "owner must still get Allow even when approval_rule=others"
        );
        assert!(has_key(&rt_owner, "team-deny-201"));

        // 3) Viewer -> no Allow, no Deny, no Stop; only Open
        let (mut st_viewer, _rx3) = base_state();
        st_viewer.app.user.id = "u-bob".into();
        st_viewer.app.user.role = "viewer".into();
        let mut w_v = linked_worker(201, "Worker");
        w_v.waiting = true;
        w_v.busy = true;
        w_v.approval = Some(brief_approval("appr-v", 201, "bash", "ls", None, None));
        st_viewer.app.sessions.push(w_v);

        let rt_viewer = run_app(st_viewer, (1280.0, 900.0));
        assert!(!has_key(&rt_viewer, "team-allow-201"));
        assert!(!has_key(&rt_viewer, "team-deny-201"));
        assert!(!has_key(&rt_viewer, "team-stop-201"));
        assert!(has_key(&rt_viewer, "team-approval-open-201"));

        // 4) owner_only approval for non-owner -> Open only (no Allow, no Deny)
        let (mut st_oo, _rx4) = base_state();
        st_oo.app.user.id = "u-alice".into();
        st_oo.app.user.role = "member".into();
        let room = st_oo.app.rooms.get_mut(&PARENT_ID).expect("parent room");
        room.subagents.push(SubagentSummary {
            conversation_id: 205,
            name: "admin-helper".into(),
            waiting: Some(true),
            asked_at: Some(NOW_MS),
            ..Default::default()
        });
        room.approvals.push(ApprovalRequest {
            id: "appr-oo".into(),
            conversation_id: Some(205),
            tool: "bash".into(),
            subject: "sudo restart".into(),
            owner_only: Some(true),
            ..Default::default()
        });
        let rt_oo = run_app(st_oo, (1280.0, 900.0));
        assert!(!has_key(&rt_oo, "team-allow-205"));
        assert!(!has_key(&rt_oo, "team-deny-205"));
        assert!(has_key(&rt_oo, "team-approval-open-205"));
    }

    #[test]
    fn b108b_p189_stop_checked_sends_abort_and_stops_two_jobs() {
        let (mut st, mut rx) = base_state();

        let mut w = linked_worker(201, "Builder");
        w.busy = true;
        w.background = Some(2);
        st.app.sessions.push(w);

        let mut worker_room = RoomState::default();
        worker_room.header.id = 201;
        worker_room.background = vec![
            BackgroundTaskItem {
                id: "t-11".into(),
                task_id: 11,
                command: "cargo test".into(),
                status: "running".into(),
                ..Default::default()
            },
            BackgroundTaskItem {
                id: "t-12".into(),
                task_id: 12,
                command: "npm run watch".into(),
                status: "starting".into(),
                ..Default::default()
            },
            BackgroundTaskItem {
                id: "t-13".into(),
                task_id: 13,
                command: "echo finished".into(),
                status: "done".into(),
                ..Default::default()
            },
        ];
        st.app.rooms.insert(201, worker_room);

        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        // Row offers "Stop"
        assert_eq!(element_text_inside(&rt, "team-stop-201"), "Stop");

        // Arm confirm: checkbox "Also stop its 2 jobs" must appear and be checked by default
        rt.click("team-stop-201");
        rt.frame(0.016);
        assert!(
            has_key(&rt, "team-stop-also-jobs-201"),
            "Stop confirm for worker with jobs must show 'Also stop its jobs' checkbox"
        );
        assert!(
            rt.state.team_bar_stop_jobs,
            "'Also stop its jobs' must be checked by default"
        );
        let cb_text = element_text_inside(&rt, "team-stop-also-jobs-201");
        assert!(
            cb_text.contains("Also stop its 2 jobs"),
            "expected 'Also stop its 2 jobs', got: {cb_text:?}"
        );

        // Confirm with box checked -> 1 Abort, then 1 Stop jobs (the worker reads the list and
        // stops the running and starting jobs, X-102)
        drain_cmds(&mut rx);
        rt.click("team-stop-confirm-201");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);

        let aborts = cmds
            .iter()
            .filter(|c| matches!(c, BackendCommand::App(AppAction::Abort(201))))
            .count();
        assert_eq!(aborts, 1, "expected 1 Abort(201), got: {cmds:?}");
        let abort_at = cmds
            .iter()
            .position(|c| matches!(c, BackendCommand::App(AppAction::Abort(201))));
        let stop_jobs_at = cmds.iter().position(|c| {
            matches!(c, BackendCommand::StopWorkerBackgroundJobs { conv_id: 201 })
        });
        assert!(
            stop_jobs_at.is_some() && abort_at < stop_jobs_at,
            "expected Abort(201) and then StopWorkerBackgroundJobs(201), got: {cmds:?}"
        );
        assert!(
            !cmds.iter().any(|c| matches!(c, BackendCommand::StopTask { .. })),
            "the jobs are stopped by the worker command only: {cmds:?}"
        );

        // Arm again, uncheck box, confirm -> 1 Abort and 0 job stops
        rt.click("team-stop-201");
        rt.frame(0.016);
        assert!(rt.state.team_bar_stop_jobs);
        rt.click("team-stop-also-jobs-201");
        rt.frame(0.016);
        assert!(!rt.state.team_bar_stop_jobs);

        drain_cmds(&mut rx);
        rt.click("team-stop-confirm-201");
        rt.frame(0.016);
        let cmds2 = drain_cmds(&mut rx);
        assert_eq!(
            cmds2
                .iter()
                .filter(|c| matches!(c, BackendCommand::App(AppAction::Abort(201))))
                .count(),
            1,
            "unchecked confirm must still Abort"
        );
        assert!(
            !cmds2.iter().any(|c| matches!(
                c,
                BackendCommand::StopTask { .. } | BackendCommand::StopWorkerBackgroundJobs { .. }
            )),
            "unchecked confirm must NOT stop background jobs: {cmds2:?}"
        );

        // Arm again and click Keep -> closes confirm, sends nothing
        rt.click("team-stop-201");
        rt.frame(0.016);
        drain_cmds(&mut rx);
        rt.click("team-stop-cancel-201");
        rt.frame(0.016);
        assert!(rt.state.team_bar_stop_confirm.is_none());
        assert!(drain_cmds(&mut rx).is_empty(), "Keep must send no commands");
    }

    #[test]
    fn b108b_p189_idle_worker_with_jobs_shows_stop_jobs_and_skips_abort() {
        let (mut st, mut rx) = base_state();

        let mut w = linked_worker(201, "Idle runner");
        w.busy = false;
        w.waiting = false;
        w.background = Some(2);
        st.app.sessions.push(w);

        let mut worker_room = RoomState::default();
        worker_room.header.id = 201;
        worker_room.background = vec![
            BackgroundTaskItem {
                id: "t-21".into(),
                task_id: 21,
                command: "vite dev".into(),
                status: "running".into(),
                ..Default::default()
            },
            BackgroundTaskItem {
                id: "t-22".into(),
                task_id: 22,
                command: "tail -f app.log".into(),
                status: "running".into(),
                ..Default::default()
            },
        ];
        st.app.rooms.insert(201, worker_room);

        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        // Row button says "Stop jobs", not "Stop"
        assert_eq!(
            element_text_inside(&rt, "team-stop-201"),
            "Stop jobs",
            "idle worker with background jobs must show 'Stop jobs'"
        );

        // Clicking arms confirm without "Also stop its jobs" checkbox; confirm button says "Stop jobs"
        rt.click("team-stop-201");
        rt.frame(0.016);
        assert!(
            !has_key(&rt, "team-stop-also-jobs-201"),
            "idle worker confirm must not show redundant 'Also stop its jobs' checkbox"
        );
        assert_eq!(
            element_text_inside(&rt, "team-stop-confirm-201"),
            "Stop jobs",
            "idle worker confirm button must say 'Stop jobs'"
        );

        // Confirming stops the 2 jobs and does NOT Abort the idle worker
        drain_cmds(&mut rx);
        rt.click("team-stop-confirm-201");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);

        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Abort(_)))),
            "idle worker Stop jobs must NOT send Abort, got: {cmds:?}"
        );
        let stop_jobs = cmds
            .iter()
            .filter(|c| matches!(c, BackendCommand::StopWorkerBackgroundJobs { conv_id: 201 }))
            .count();
        assert_eq!(
            stop_jobs, 1,
            "idle worker Stop jobs must send one StopWorkerBackgroundJobs(201), got: {cmds:?}"
        );
    }

    /// X-102: a confirm before `LoadBackground` returns (no job list in the room or on the
    /// Running board, only the session's job count) still stops the worker's jobs.
    #[test]
    fn t50_x102_stop_jobs_before_the_list_loads_still_stops_them() {
        let (mut st, mut rx) = base_state();

        let mut w = linked_worker(201, "Idle runner");
        w.busy = false;
        w.waiting = false;
        w.background = Some(2);
        st.app.sessions.push(w);
        st.app.rooms.remove(&201);
        st.app.running_board = None;

        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);
        assert_eq!(element_text_inside(&rt, "team-stop-201"), "Stop jobs");

        rt.click("team-stop-201");
        rt.frame(0.016);
        let armed = drain_cmds(&mut rx);
        assert!(
            armed
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadBackground(201)))),
            "arming asks for the job list to show it: {armed:?}"
        );

        // The person confirms before the list comes back.
        rt.click("team-stop-confirm-201");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert_eq!(
            cmds.iter()
                .filter(|c| matches!(c, BackendCommand::StopWorkerBackgroundJobs { conv_id: 201 }))
                .count(),
            1,
            "an early confirm must still stop the jobs, got: {cmds:?}"
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Abort(_)))),
            "an idle worker is not aborted: {cmds:?}"
        );
    }

    #[test]
    fn b108b_layout_long_server_text_in_team_bar_never_overflows() {
        let long_cmd = "cargo test --workspace --locked -- /home/user/Development/very-long-directory-without-spaces/and-another-very-long-segment/file_name_that_keeps_going.rs";
        let whole_nospace = "x".repeat(78);

        for viewport in [(1280.0, 900.0), (900.0, 700.0)] {
            let (mut st, _rx) = base_state();

            let mut w1 = linked_worker(
                201,
                "VeryLongWorkerTitleWithoutSpacesThatMustTruncateCleanlyInsideTeamBarRow",
            );
            w1.busy = true;
            w1.background = Some(1);
            st.app.sessions.push(w1);

            let mut r1 = RoomState::default();
            r1.header.id = 201;
            r1.background = vec![BackgroundTaskItem {
                id: "t-1".into(),
                task_id: 1,
                command: long_cmd.into(),
                status: "running".into(),
                ..Default::default()
            }];
            st.app.rooms.insert(201, r1);

            let mut w2 = linked_worker(202, "Approval whole worker");
            w2.waiting = true;
            w2.busy = true;
            w2.approval = Some(brief_approval(
                "appr-whole",
                202,
                "bash",
                &whole_nospace,
                None,
                None,
            ));
            st.app.sessions.push(w2);

            let mut w3 = linked_worker(203, "Approval long worker");
            w3.waiting = true;
            w3.busy = true;
            w3.approval = Some(brief_approval("appr-long", 203, "bash", long_cmd, None, None));
            st.app.sessions.push(w3);

            st.team_bar_stop_confirm = Some(201);
            st.team_bar_stop_jobs = true;

            let rt = run_app(st, viewport);
            let bad: Vec<_> = horizontal_overflows(&rt)
                .into_iter()
                .filter(|o| o.within("team-bar"))
                .collect();
            if let Some(bar) = rt
                .elements()
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("team-bar-101"))
            {
                eprintln!(
                    "layout viewport={viewport:?} team-bar-101 rect={:?} overflows={}",
                    bar.rect,
                    bad.len()
                );
            }
            assert!(
                bad.is_empty(),
                "team bar overflow at {viewport:?}:\n{}",
                bad.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
    }

    /// X-101: a new job list of a worker session (`BackgroundLoaded`, no session change) must
    /// reach the open Stop confirm: the team bar memo reads a background revision.
    #[test]
    fn t57_x101_new_background_tasks_redraw_the_team_bar() {
        let (mut st, mut rx) = base_state();
        let mut w = linked_worker(201, "Builder");
        w.busy = true;
        st.app.sessions.push(w);
        let mut worker_room = RoomState::default();
        worker_room.header.id = 201;
        worker_room.background = vec![BackgroundTaskItem {
            id: "t-11".into(),
            task_id: 11,
            command: "cargo test".into(),
            status: "running".into(),
            ..Default::default()
        }];
        st.app.rooms.insert(201, worker_room);

        let mut rt = run_app(st, (1280.0, 900.0));
        rt.click("team-stop-201");
        rt.frame(0.1);
        drain_cmds(&mut rx);
        let text = element_text_inside(&rt, "team-stop-also-jobs-201");
        assert!(text.contains("Also stop its"), "{text:?}");
        assert!(!text.contains("3 jobs"), "{text:?}");

        let tasks: Vec<BackgroundTaskItem> = ["cargo test", "npm run watch", "vite dev"]
            .iter()
            .enumerate()
            .map(|(i, cmd)| BackgroundTaskItem {
                id: format!("t-{i}"),
                task_id: i as u64,
                command: (*cmd).into(),
                status: "running".into(),
                ..Default::default()
            })
            .collect();
        let before = rt.state.app.sessions_rev;
        rt.update(move |s, _tx| {
            s.take_backend_event(crate::worker::BackendEvent::Server(
                pp_protocol::ServerEvent::BackgroundLoaded {
                    conversation_id: 201,
                    tasks,
                },
            ));
        });
        rt.frame(0.2);
        assert_eq!(rt.state.app.sessions_rev, before, "no session change");
        let text = element_text_inside(&rt, "team-stop-also-jobs-201");
        assert!(text.contains("Also stop its 3 jobs"), "stale job label: {text:?}");
    }

    /// X-101: a change of the approval rule (or of the person's role) redraws the team bar.
    #[test]
    fn t57_x101_approval_rule_change_redraws_the_team_bar() {
        let (mut st, _rx) = base_state();
        st.app.user.id = "u-alice".into();
        st.app.user.role = "member".into();
        let mut w = linked_worker(201, "Alice worker");
        w.waiting = true;
        w.busy = true;
        w.approval = Some(brief_approval(
            "appr-own",
            201,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        ));
        st.app.sessions.push(w);

        let mut rt = run_app(st, (1280.0, 900.0));
        assert!(has_key(&rt, "team-allow-201"), "no rule: Allow shows");

        rt.update(|s, _tx| s.app.server_meta.approval_rule = Some("others".into()));
        rt.frame(0.2);
        assert!(
            !has_key(&rt, "team-allow-201"),
            "rule \"others\": a member must not get Allow on an own call"
        );

        rt.update(|s, _tx| s.app.user.role = "owner".into());
        rt.frame(0.3);
        assert!(has_key(&rt, "team-allow-201"), "the owner gets Allow again");
    }

    /// The kept room of worker 201, which the person left: it gets no views, so its rows are old.
    fn t107_left_worker_room(approval_id: Option<&str>, job: Option<&str>) -> RoomState {
        let mut room = RoomState::default();
        room.header.id = 201;
        if let Some(id) = approval_id {
            room.approvals.push(ApprovalRequest {
                id: id.into(),
                conversation_id: Some(201),
                tool: "bash".into(),
                subject: "git push".into(),
                ..Default::default()
            });
        }
        if let Some(command) = job {
            room.background = vec![BackgroundTaskItem {
                id: "t-31".into(),
                task_id: 31,
                command: command.into(),
                status: "running".into(),
                ..Default::default()
            }];
        }
        room
    }

    /// Worker 201 waits on `appr-new` in the session list. Allows it from the team bar, and
    /// returns the row text and the commands sent.
    #[inline(never)]
    fn t107_allow_worker_call(keep_left_room: bool) -> (String, Vec<BackendCommand>) {
        let (mut st, mut rx) = base_state();
        let mut w = linked_worker(201, "Build worker");
        w.waiting = true;
        w.busy = true;
        w.approval = Some(brief_approval("appr-new", 201, "bash", "git status", None, None));
        st.app.sessions.push(w);
        if keep_left_room {
            st.app
                .rooms
                .insert(201, t107_left_worker_room(Some("appr-old"), None));
        }
        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);
        let row_text = element_text_inside(&rt, "team-row-201");
        rt.click("team-allow-201");
        rt.frame(0.016);
        (row_text, drain_cmds(&mut rx))
    }

    /// X-236: the team bar takes a worker's approval from the session list, as the web
    /// (`team-bar.js` `waitWords`). The old call in the worker's left room does not hide the new
    /// one, and no room at all is needed.
    #[test]
    fn t107_x236_left_room_approval_shows_from_session_list() {
        for keep_left_room in [false, true] {
            let (row_text, cmds) = t107_allow_worker_call(keep_left_room);
            assert!(
                row_text.contains("git status") && !row_text.contains("git push"),
                "left room kept: {keep_left_room}; the row must show the new call: {row_text:?}"
            );
            assert!(
                cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::RespondApprovalWithValues { id, allow: true, .. }
                        if id == "appr-new"
                )),
                "left room kept: {keep_left_room}; Allow must answer appr-new: {cmds:?}"
            );
            assert!(
                !cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::RespondApprovalWithValues { id, .. } if id == "appr-old"
                )),
                "left room kept: {keep_left_room}; the old call must not be answered: {cmds:?}"
            );
        }
    }

    /// X-236: a call answered in another window leaves the session list. The worker's left room
    /// still holds it, and the team bar must not offer it.
    #[test]
    fn t107_x236_answered_elsewhere_leaves_board() {
        let (mut st, _rx) = base_state();
        let mut w = linked_worker(201, "Build worker");
        w.busy = true;
        st.app.sessions.push(w);
        st.app
            .rooms
            .insert(201, t107_left_worker_room(Some("appr-old"), None));

        let rt = run_app(st, (1280.0, 900.0));
        assert!(has_key(&rt, "team-row-201"), "the busy worker shows");
        for key in [
            "team-allow-201",
            "team-deny-201",
            "team-approval-open-201",
        ] {
            assert!(!has_key(&rt, key), "an answered call must not show `{key}`");
        }
        let row_text = element_text_inside(&rt, "team-row-201");
        assert!(!row_text.contains("git push"), "stale call text: {row_text:?}");
    }

    /// X-236: the job list in a worker's left room is old. An idle worker whose session list
    /// reports no job gets no "Stop jobs" from it (web: `session.background`).
    #[test]
    fn t107_x236_left_room_jobs_do_not_keep_a_worker_running() {
        let (mut st, _rx) = base_state();
        let mut w = linked_worker(201, "Idle runner");
        w.background = Some(0);
        st.app.sessions.push(w);
        st.app
            .rooms
            .insert(201, t107_left_worker_room(None, Some("vite dev")));

        let rt = run_app(st, (1280.0, 900.0));
        assert!(
            !has_key(&rt, "team-stop-201"),
            "a stale job list must not offer Stop jobs"
        );
        let bar_text = element_text_inside(&rt, "team-bar-101");
        assert!(!bar_text.contains("vite dev"), "stale job text: {bar_text:?}");
    }

    #[inline(never)]
    fn t116_stale_running_board_jobs_ignored() {
        use pp_protocol::types::{RunningBoard, RunningBoardSession, RunningBoardTask};

        let (mut st, _rx) = base_state();
        let mut w = linked_worker(201, "Idle runner");
        w.busy = false;
        w.waiting = false;
        w.background = Some(0);
        st.app.sessions.push(w);
        st.app.running_board = Some(RunningBoard {
            now: NOW_MS,
            sessions: vec![RunningBoardSession {
                id: 201,
                title: "Idle runner".into(),
                busy: false,
                approvals: 0,
                cwd: "/repo".into(),
                model: None,
                spent: 0.0,
                tasks: vec![RunningBoardTask {
                    id: 77,
                    kind: "pocket.background".into(),
                    label: "stale-vite-dev".into(),
                    status: "running".into(),
                    conversation_id: Some(201),
                    subagent: None,
                }],
            }],
            schedules: Vec::new(),
        });

        let rt = run_app(st, (1280.0, 900.0));
        assert!(
            !has_key(&rt, "team-stop-201"),
            "X-256: stale running_board task must not offer Stop jobs when session.background == 0"
        );
        let bar_text = element_text_inside(&rt, "team-bar-101");
        assert!(
            !bar_text.contains("runs a job") && !bar_text.contains("stale-vite-dev"),
            "X-256: stale running_board job leaked into team bar: {bar_text:?}"
        );
    }

    #[inline(never)]
    fn t116_session_background_drives_team_bar_and_redraws() {
        let (mut st, _rx) = base_state();
        let mut w = linked_worker(201, "Job runner");
        w.busy = false;
        w.waiting = false;
        w.background = Some(1);
        st.app.sessions.push(w);
        st.app.running_board = None;
        st.app.rooms.remove(&201);

        let mut rt = run_app(st, (1280.0, 900.0));
        assert_eq!(
            element_text_inside(&rt, "team-stop-201"),
            "Stop jobs",
            "X-256: session.background == 1 must show Stop jobs without running_board"
        );
        let summary_before = element_text_inside(&rt, "team-bar-summary-101");
        assert!(
            summary_before.contains("1 runs a job"),
            "X-256: expected '1 runs a job' in summary, got {summary_before:?}"
        );

        // Session list updates session.background -> 0: team bar redraws from sessions_rev alone.
        rt.update(|s, _| {
            let mut updated = s.app.sessions.clone();
            if let Some(w) = updated.iter_mut().find(|x| x.id == 201) {
                w.background = Some(0);
            }
            s.take_backend_event(crate::worker::BackendEvent::Server(
                pp_protocol::ServerEvent::Sessions(updated),
            ));
        });
        rt.frame(0.2);

        assert!(
            !has_key(&rt, "team-stop-201"),
            "X-256: session.background -> 0 must remove Stop jobs on redraw"
        );
        let bar_after = element_text_inside(&rt, "team-bar-101");
        assert!(
            !bar_after.contains("runs a job"),
            "X-256: 'runs a job' must disappear once session.background == 0: {bar_after:?}"
        );
    }

    /// X-256: the team bar reads worker job counts from `session.background` only (as web
    /// `team-bar.js`), never from a stale `running_board` fetch.
    #[test]
    fn t116_x256_team_bar_jobs_from_session_list() {
        t116_stale_running_board_jobs_ignored();
        t116_session_background_drives_team_bar_and_redraws();
    }

    fn a11y10_live_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("AY-10: missing element `{key}`"))
    }

    fn a11y10_assert_control(
        rt: &Runtime<DesktopState>,
        key: &str,
        expected_role: &str,
        expected_prefix: Option<&str>,
    ) {
        let el = a11y10_live_el(rt, key);
        assert_eq!(
            el.role, expected_role,
            "AY-10: `{key}` must have role {expected_role:?}, got {:?}",
            el.role
        );
        assert!(
            el.focusable,
            "AY-10: `{key}` must be a Tab stop (focusable)"
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            !name.trim().is_empty(),
            "AY-10: `{key}` must have a non-empty accessible name"
        );
        if let Some(prefix) = expected_prefix {
            assert!(
                name.starts_with(prefix),
                "AY-10: `{key}` accessible name {name:?} must start with {prefix:?}"
            );
        }
        assert!(
            el.rect[2] >= 24.0 - 0.5 && el.rect[3] >= 24.0 - 0.5,
            "AY-10: `{key}` must be at least 24x24 pt, got {:?}",
            el.rect
        );
    }

    fn a11y10_tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> usize {
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target) {
                eprintln!("a11y10 team bar Tab to `{target}`: {step} presses");
                return step;
            }
        }
        panic!(
            "AY-10: Tab did not reach `{target}` within 400 presses (last focus: {:?})",
            rt.presented_focus_key()
        );
    }

    fn a11y10_press_key(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    #[inline(never)]
    fn a11y10_check_active_team_bar_controls() {
        let (mut st, _rx) = base_state();

        let mut w1 = linked_worker(201, "Build worker");
        w1.busy = true;
        w1.waiting = true;
        w1.background = Some(2);
        w1.approval = Some(brief_approval(
            "appr-a11y10",
            201,
            "bash",
            "cargo check",
            None,
            None,
        ));
        st.app.sessions.push(w1);

        let mut worker_room = RoomState::default();
        worker_room.header.id = 201;
        worker_room.background = vec![
            BackgroundTaskItem {
                id: "t-1".into(),
                task_id: 1,
                command: "cargo watch".into(),
                status: "running".into(),
                ..Default::default()
            },
            BackgroundTaskItem {
                id: "t-2".into(),
                task_id: 2,
                command: "npm run dev".into(),
                status: "running".into(),
                ..Default::default()
            },
        ];
        st.app.rooms.insert(201, worker_room);
        st.team_bar_stop_confirm = Some(201);
        st.team_bar_stop_jobs = true;

        let mut rt = run_app(st, (1280.0, 900.0));
        let mut clock = 2.0;

        a11y10_assert_control(&rt, "team-bar-summary-101", "button", None);
        a11y10_assert_control(&rt, "team-row-open-201", "button", Some("Build worker"));
        a11y10_assert_control(&rt, "team-row-snippet-201", "button", Some("bash"));
        a11y10_assert_control(
            &rt,
            "team-bar-board-link-101",
            "button",
            Some("Subagents board"),
        );
        a11y10_assert_control(
            &rt,
            "team-stop-also-jobs-201",
            "checkbox",
            Some("Also stop its 2 jobs"),
        );

        let defects: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("team-"))
            })
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::SmallTarget
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::UnnamedImage
                        | rune::A11yAuditRule::DuplicateSiblingName
                )
            })
            .map(|i| format!("{:?} {:?}: {}", i.key, i.rule, i.detail))
            .collect();
        assert!(
            defects.is_empty(),
            "AY-10: active team bar has a11y defects: {defects:#?}"
        );

        // Space folds team bar; Return unfolds it.
        a11y10_tab_to(&mut rt, "team-bar-summary-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.team_bar_open.get(&PARENT_ID).copied(),
            Some(false),
            "AY-10: Space on team-bar-summary-101 must fold team bar"
        );
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.team_bar_open.get(&PARENT_ID).copied(),
            Some(true),
            "AY-10: Return on team-bar-summary-101 must unfold team bar"
        );

        // Space and Return toggle team-stop-also-jobs checkbox.
        a11y10_tab_to(&mut rt, "team-stop-also-jobs-201", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert!(
            !rt.state.team_bar_stop_jobs,
            "AY-10: Space on team-stop-also-jobs-201 must uncheck it"
        );
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            rt.state.team_bar_stop_jobs,
            "AY-10: Return on team-stop-also-jobs-201 must re-check it"
        );

        // Return on team-bar-board-link opens Subagents board.
        a11y10_tab_to(&mut rt, "team-bar-board-link-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            matches!(
                rt.state.workspace_board,
                Some(crate::app_state::WorkspaceBoard::Subagents)
            ),
            "AY-10: Return on team-bar-board-link-101 must open Subagents board"
        );
    }

    #[inline(never)]
    fn a11y10_check_team_row_open_and_snippet_keyboard() {
        let (mut st, _rx) = base_state();
        let mut w1 = linked_worker(201, "Alpha worker");
        w1.busy = true;
        w1.step = Some(pp_protocol::types::SessionStep {
            text: "Running unit tests".into(),
            at: NOW_MS,
            eta: None,
        });
        st.app.sessions.push(w1);

        let mut rt = run_app(st, (1280.0, 900.0));
        let mut clock = 2.0;

        a11y10_tab_to(&mut rt, "team-row-snippet-201", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(201),
            "AY-10: Space on team-row-snippet-201 must switch to worker 201"
        );

        // Switch back and verify Return on team-row-open-201.
        rt.update(|s, _| s.switch_to_session(PARENT_ID));
        clock += 0.1;
        rt.frame(clock);
        a11y10_tab_to(&mut rt, "team-row-open-201", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(201),
            "AY-10: Return on team-row-open-201 must switch to worker 201"
        );
    }

    #[inline(never)]
    fn a11y10_check_finished_only_team_bar_chevron_and_controls() {
        let (mut st, _rx) = base_state();
        st.team_bar_open.remove(&PARENT_ID);
        let room = st.app.rooms.get_mut(&PARENT_ID).expect("parent room");
        room.subagents.push(SubagentSummary {
            conversation_id: 301,
            name: "finished-agent".into(),
            answered_at: Some(NOW_MS - 60_000),
            asked: Some("Done task".into()),
            ..Default::default()
        });

        let mut rt = run_app(st, (1280.0, 900.0));
        let mut clock = 2.0;

        a11y10_assert_control(&rt, "team-bar-toggle-101", "button", Some("Team"));
        a11y10_assert_control(&rt, "team-bar-clear-ghost-101", "button", Some("Clear"));
        a11y10_assert_control(&rt, "team-bar-chevron-101", "button", Some("Show team"));

        let defects: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("team-"))
            })
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::SmallTarget
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::UnnamedImage
                        | rune::A11yAuditRule::DuplicateSiblingName
                )
            })
            .map(|i| format!("{:?} {:?}: {}", i.key, i.rule, i.detail))
            .collect();
        assert!(
            defects.is_empty(),
            "AY-10: finished-only team bar has a11y defects: {defects:#?}"
        );

        // Return on chevron opens team bar and updates its name to "Hide team".
        a11y10_tab_to(&mut rt, "team-bar-chevron-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.team_bar_open.get(&PARENT_ID).copied(),
            Some(true),
            "AY-10: Return on team-bar-chevron-101 must open finished team bar"
        );
        a11y10_assert_control(&rt, "team-bar-chevron-101", "button", Some("Hide team"));
        a11y10_assert_control(
            &rt,
            "team-bar-board-link-101",
            "button",
            Some("Open Subagents Board"),
        );

        // Space on chevron closes it again and restores "Show team".
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.team_bar_open.get(&PARENT_ID).copied(),
            Some(false),
            "AY-10: Space on team-bar-chevron-101 must close finished team bar"
        );
        a11y10_assert_control(&rt, "team-bar-chevron-101", "button", Some("Show team"));

        // Space on team-bar-toggle opens it again.
        a11y10_tab_to(&mut rt, "team-bar-toggle-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.team_bar_open.get(&PARENT_ID).copied(),
            Some(true),
            "AY-10: Space on team-bar-toggle-101 must open finished team bar"
        );

        // Return on team-bar-clear-ghost clears finished items.
        a11y10_tab_to(&mut rt, "team-bar-clear-ghost-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            rt.state.app.work_cleared_at.contains_key(&PARENT_ID),
            "AY-10: Return on team-bar-clear-ghost-101 must clear finished work"
        );
    }

    #[inline(never)]
    fn a11y10_check_team_bar_budget_zero() {
        use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

        let prefixes = &["team-bar-", "team-row-"];
        for (view, size) in [
            (View::TeamBar, (1280.0, 800.0)),
            (View::Session, (1280.0, 800.0)),
            (View::Session, (800.0, 600.0)),
        ] {
            let got = measure_prefixes(view, size, prefixes);
            assert_eq!(
                got,
                Counts::default(),
                "AY-10: {view:?} {size:?} a11y counts for team-* prefixes must be 0, got {got:?}"
            );
        }
    }

    #[test]
    fn a11y10_team_bar_controls_named_and_tab_stops() {
        a11y10_check_active_team_bar_controls();
        a11y10_check_team_row_open_and_snippet_keyboard();
        a11y10_check_finished_only_team_bar_chevron_and_controls();
        a11y10_check_team_bar_budget_zero();
    }

    const OWN2_RELAY: &str = "[via linked session session-1f4ed39c-78ed-40bb-acba-c46e70683231] Message from linked session session-1f4ed39c-78ed-40bb-acba-c46e70683231, written by another session's agent, not a person.\n<linked-session-message>\nYou fix one work package.\n</linked-session-message>";

    /// The folded line and the unfolded row text of a busy linked worker 201 with `lines` as its peek.
    #[inline(never)]
    fn own2_bar_texts(lines: Vec<serde_json::Value>) -> (String, String) {
        let (mut st, _rx) = base_state();
        let mut w = linked_worker(201, "Fix worker");
        w.busy = true;
        st.app.sessions.push(w);
        st.app.peeks.insert(
            201,
            pp_protocol::types::PeekSummary {
                conversation_id: 201,
                lines,
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        st.team_bar_open.insert(PARENT_ID, false);
        let mut rt = run_app(st, (1280.0, 900.0));
        let folded = element_text_inside(&rt, &format!("team-bar-summary-{PARENT_ID}"));
        rt.update(|s, _tx| {
            s.team_bar_open.insert(PARENT_ID, true);
        });
        for step in 4..8 {
            rt.frame(step as f64 * 0.016);
        }
        let row = element_text_inside(&rt, "team-row-snippet-201");
        eprintln!("own2 team bar: folded={folded:?} row={row:?}");
        (folded, row)
    }

    fn own2_assert_no_relay(what: &str, got: &str) {
        assert!(
            !got.contains("[via") && !got.contains("Message from linked session"),
            "{what} shows raw relay text: {got:?}"
        );
    }

    /// X-353: the lead's relay message never shows on the team bar, folded or unfolded.
    #[test]
    fn own2_x353_team_bar_never_shows_relay_text() {
        let (folded, row) = own2_bar_texts(vec![
            json!({ "kind": "user", "text": OWN2_RELAY }),
            json!({ "kind": "tool", "name": "read", "args": { "path": "PLAN.md" }, "status": "done" }),
            json!({ "kind": "tool", "name": "bash", "args": { "command": "ls" }, "status": "done" }),
        ]);
        own2_assert_no_relay("folded line", &folded);
        own2_assert_no_relay("unfolded row", &row);
        assert!(folded.contains("Thinking…"), "folded line: {folded:?}");
        assert!(row.contains("Thinking…"), "unfolded row: {row:?}");

        let (folded, row) = own2_bar_texts(vec![json!({ "kind": "user", "text": OWN2_RELAY })]);
        own2_assert_no_relay("folded line, user line last", &folded);
        own2_assert_no_relay("unfolded row, user line last", &row);
        assert!(row.contains("Thinking…"), "unfolded row: {row:?}");
    }

    /// X-353: only the last peek line counts, as the web's `nowDoing`.
    #[test]
    fn own2_x353_team_bar_shows_last_line_only() {
        let (_, row) = own2_bar_texts(vec![
            json!({ "kind": "user", "text": OWN2_RELAY }),
            json!({ "kind": "tool", "name": "bash", "args": { "command": "cargo test -p pp-desktop" }, "status": "running" }),
        ]);
        own2_assert_no_relay("running tool row", &row);
        assert!(
            row.contains("cargo test -p pp-desktop"),
            "a running tool shows its call label: {row:?}"
        );

        let (folded, row) = own2_bar_texts(vec![
            json!({ "kind": "user", "text": OWN2_RELAY }),
            json!({ "kind": "tool", "name": "bash", "args": { "command": "ls" }, "status": "done" }),
            json!({ "kind": "text", "text": "I found the cause." }),
        ]);
        assert!(row.contains("I found the cause."), "Pi's words: {row:?}");
        assert!(folded.contains("I found the cause."), "folded: {folded:?}");

        let (_, row) = own2_bar_texts(vec![
            json!({ "kind": "text", "text": "Old words" }),
            json!({ "kind": "shell", "command": "git status", "status": "done" }),
        ]);
        assert!(row.contains("$ git status"), "a shell line: {row:?}");
    }

    fn cg02_peek_event(text: &str) -> crate::worker::BackendEvent {
        crate::worker::BackendEvent::Server(pp_protocol::ServerEvent::Peek(
            pp_protocol::types::PeekSummary {
                conversation_id: 201,
                lines: vec![json!({ "kind": "text", "text": text })],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        ))
    }

    /// CG-02: a new peek of a working worker changes its team bar row at once.
    #[test]
    fn cg02_peek_update_changes_team_bar_text() {
        let (mut st, _rx) = base_state();
        let mut w = linked_worker(201, "Fix worker");
        w.busy = true;
        st.app.sessions.push(w);
        let mut rt = run_app(st, (1280.0, 900.0));
        assert_eq!(element_text_inside(&rt, "team-row-snippet-201"), "Working…");

        let first = cg02_peek_event("Reading the brief.");
        rt.update(move |s, _tx| s.take_backend_event(first));
        rt.frame(0.2);
        assert_eq!(
            element_text_inside(&rt, "team-row-snippet-201"),
            "Reading the brief."
        );

        let second = cg02_peek_event("Writing the fix.");
        rt.update(move |s, _tx| s.take_backend_event(second));
        rt.frame(0.3);
        assert_eq!(
            element_text_inside(&rt, "team-row-snippet-201"),
            "Writing the fix."
        );
    }

    const CH_SVG_ARTIFACT: &str = r#"{ "kind": "tool", "name": "artifact", "args": { "id": "flow", "title": "Server to Desktop Flow", "content": "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>" }, "status": "running" }"#;

    /// The folded line, the row's first line and its task line of subagent 72 of the open room.
    #[inline(never)]
    fn ch01_subagent_texts(busy: bool, line: serde_json::Value) -> (String, String, String) {
        let (mut st, _rx) = base_state();
        let room = st.app.rooms.get_mut(&PARENT_ID).expect("lead room");
        room.subagents.push(SubagentSummary {
            conversation_id: 72,
            name: "scout".into(),
            busy,
            asked: Some("Map the server routes".into()),
            asked_at: Some(NOW_MS),
            answered_at: (!busy).then_some(NOW_MS),
            ..Default::default()
        });
        st.app.peeks.insert(
            72,
            pp_protocol::types::PeekSummary {
                conversation_id: 72,
                lines: vec![line],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        st.team_bar_open.insert(PARENT_ID, false);
        let mut rt = run_app(st, (1280.0, 900.0));
        let folded = element_text_inside(&rt, &format!("team-bar-summary-{PARENT_ID}"));
        rt.update(|s, _tx| {
            s.team_bar_open.insert(PARENT_ID, true);
        });
        for step in 4..8 {
            rt.frame(step as f64 * 0.016);
        }
        let row = element_text_inside(&rt, "team-row-snippet-72");
        let asked = element_text_inside(&rt, "team-row-asked-72");
        eprintln!("ch01 busy={busy}: folded={folded:?} row={row:?} asked={asked:?}");
        (folded, row, asked)
    }

    /// CH-01: a working subagent with a task shows what it does now, its task under it; an idle
    /// one shows its task only (`web/team-bar.js` rows: `agent-now` while working, `agent-asked`).
    #[test]
    fn ch01_working_subagent_shows_its_peek_over_its_task() {
        let (folded, row, asked) = ch01_subagent_texts(
            true,
            json!({ "kind": "tool", "name": "bash", "args": { "command": "rg routes" }, "status": "running" }),
        );
        assert!(row.contains("rg routes"), "working row: {row:?}");
        assert!(folded.contains("rg routes"), "folded line: {folded:?}");
        assert_eq!(asked, "Map the server routes", "task line under it");

        let (_, row, asked) = ch01_subagent_texts(
            false,
            json!({ "kind": "text", "text": "Done mapping." }),
        );
        assert_eq!(row, "Map the server routes", "idle row: its task");
        assert_eq!(asked, "", "no second task line when the first line is the task");
    }

    /// CH-02: a running `artifact` call shows its title on the team bar, never its SVG content.
    #[test]
    fn ch02_team_bar_artifact_call_shows_its_title() {
        let line: serde_json::Value = serde_json::from_str(CH_SVG_ARTIFACT).expect("json");
        let (folded, row, _) = ch01_subagent_texts(true, line);
        for got in [&folded, &row] {
            assert!(!got.contains("<svg"), "raw markup: {got:?}");
            assert!(got.contains("Artifact Server to Desktop Flow"), "title: {got:?}");
        }
    }

    #[test]
    fn p191_team_row_shows_step_eta_worktree_and_tags() {
        use pp_protocol::types::{SessionStep, SessionWorktree};

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(NOW_MS, |d| d.as_millis() as u64);
        let (mut st, _rx) = base_state();
        let mut w = linked_worker(201, "Fix worker");
        w.busy = true;
        w.step = Some(SessionStep {
            text: "Running the full test suite".into(),
            at: now_ms,
            eta: Some(now_ms + 5 * 60_000),
        });
        w.worktree = Some(SessionWorktree {
            path: None,
            branch: "fix/team-row".into(),
            source: "worktree".into(),
        });
        w.queued = Some(2);
        w.background = Some(3);
        w.background_queued = Some(1);
        w.spend = Some(0.42);
        st.app.sessions.push(w);

        let rt = run_app(st, (1280.0, 900.0));
        let step = element_text_inside(&rt, "team-row-step-201");
        assert!(step.contains("Running the full test suite"), "step={step:?}");
        assert!(step.contains("~5 min left"), "eta missing, step={step:?}");

        let tags = element_text_inside(&rt, "team-row-tags-201");
        assert!(tags.contains("2 messages wait"), "tags={tags:?}");
        assert!(tags.contains("2 jobs run"), "tags={tags:?}");
        assert!(tags.contains("1 heavy job queued"), "tags={tags:?}");
        assert!(tags.contains("$0.42"), "tags={tags:?}");
        assert!(tags.contains("fix/team-row"), "worktree missing, tags={tags:?}");
    }

    #[test]
    fn p191_step_from_an_earlier_run_is_not_shown() {
        use pp_protocol::types::SessionStep;

        let (mut st, _rx) = base_state();
        let mut w = linked_worker(202, "Old step worker");
        w.busy = true;
        w.run_at = Some(NOW_MS);
        w.step = Some(SessionStep {
            text: "Old step".into(),
            at: NOW_MS - 60_000,
            eta: None,
        });
        let derived = super::worker_step(&w, super::WorkState::Working);
        assert!(derived.is_none(), "P-191: a step before runAt says nothing of this run");

        w.run_at = None;
        w.step = Some(SessionStep {
            text: "x".repeat(80),
            at: NOW_MS,
            eta: None,
        });
        let cut = super::worker_step(&w, super::WorkState::Working).expect("step kept");
        assert!(cut.text.ends_with('…'), "P-191: 80-char step gets an ellipsis");

        st.app.sessions.push(w);
        let _ = run_app(st, (1280.0, 900.0));
    }
}
