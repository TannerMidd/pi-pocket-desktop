//! Memo versions of the root bars (`ui/mod.rs`): each one hashes every value its bar reads.
//!
//! A memo builds its bar again only when its version changes. A value that the bar shows but
//! that the version leaves out makes the bar stale (X-27). Keep each function in step with
//! the render function that it names.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use pp_protocol::types::ConversationId;
use pp_state::{InspectorTab, RoomState};

use crate::app_state::{DesktopState, Overlay};

fn has_extension(s: &DesktopState, slug: &str) -> bool {
    s.app.server_meta.extensions.iter().any(|e| {
        e.strip_suffix(".ts")
            .unwrap_or(e)
            .eq_ignore_ascii_case(slug)
    })
}

/// Hashes the entries of a map or set in an order that does not depend on the iteration order.
pub(super) fn unordered<T: Hash>(items: impl Iterator<Item = T>) -> u64 {
    let mut sum = 0u64;
    let mut n = 0u64;
    for item in items {
        let mut h = DefaultHasher::new();
        item.hash(&mut h);
        sum = sum.wrapping_add(h.finish());
        n += 1;
    }
    sum ^ n.rotate_left(32)
}

/// Code interactions belong to their Markdown view or tool step, never to the shell theme.
pub(super) fn code_version(s: &DesktopState, include: impl Fn(&str) -> bool) -> u64 {
    let copied = s
        .code_copied
        .as_ref()
        .filter(|(id, until)| s.now_secs < *until && include(id))
        .map(|(id, _)| id);
    let expanded = unordered(s.code_expanded.iter().filter(|id| include(id)));
    let mut h = DefaultHasher::new();
    (copied, expanded).hash(&mut h);
    h.finish()
}

/// The number of design artifacts of a session, as the top bar and the rail show it.
pub(super) fn design_count(s: &DesktopState, conv: Option<ConversationId>) -> usize {
    conv.map_or(0, |id| s.design_artifacts_for(id).len())
}

/// Every input of `topbar::render_topbar` for `room`, except the theme and the bar width
/// (the bar reads its own width with a tracked layout read).
pub(super) fn topbar_version(s: &DesktopState, room: &RoomState, rid: ConversationId) -> u64 {
    let mut h = DefaultHasher::new();
    let header = &room.header;
    rid.hash(&mut h);
    header.kind.hash(&mut h);
    header.title.hash(&mut h);
    room.missing.is_some().hash(&mut h);
    room.display_title().hash(&mut h);
    header.cwd.hash(&mut h);
    room.agent.cwd.hash(&mut h);
    room.plan.as_ref().map(|p| p.on).hash(&mut h);

    // Status dot.
    let sess = s.app.session_by_id(rid);
    sess.map(|x| {
        (
            x.approval.is_some(),
            x.waiting,
            x.is_failed(),
            x.limited.is_some(),
            x.busy,
            x.ended_at,
            x.chat_at,
        )
    })
    .hash(&mut h);
    s.app.seen_clock.is_unread(rid).hash(&mut h);
    s.app.seen_clock.since.hash(&mut h);
    room.approvals.len().hash(&mut h);
    room.live.limit.is_some().hash(&mut h);
    room.is_busy().hash(&mut h);
    // OWN-1c: the mark also follows live subagents, background commands and working linked
    // sessions, which the fields above do not cover.
    super::topbar::room_status_mark(s, room).shape().hash(&mut h);

    // Sub line: the parent link and model of a subagent, or folder, branch and worktree.
    let is_subagent = header.kind == "subagent" || header.parent.is_some();
    if is_subagent {
        match header.parent.as_ref() {
            Some(p) => {
                (p.id, p.title.as_str()).hash(&mut h);
                s.app
                    .session_by_id(p.id)
                    .map(|x| x.display_title().to_string())
                    .hash(&mut h);
            }
            None => s.app.sessions_rev.hash(&mut h),
        }
        room.agent.model_name.hash(&mut h);
        room.agent
            .model
            .as_ref()
            .map(|m| m.model_id.as_str())
            .hash(&mut h);
    }
    room.branch.as_ref().map(|b| b.label()).hash(&mut h);
    header
        .worktree
        .as_ref()
        .map(|w| w.branch.as_str())
        .hash(&mut h);

    // Buttons.
    s.app.topbar_layout.hash(&mut h);
    s.is_pip_board_open().hash(&mut h);
    room.artifacts.len().hash(&mut h);
    s.app.user.role.hash(&mut h);
    for run in &room.agy_runs {
        super::status_line::is_agy_run_active(run).hash(&mut h);
    }
    (s.app.inspector as u8).hash(&mut h);
    room.changed_files_count().hash(&mut h);
    room.changes
        .as_ref()
        .map(|c| {
            c.files.iter().fold((0u32, 0u32), |(a, d), f| {
                (a + f.added.unwrap_or(0), d + f.removed.unwrap_or(0))
            })
        })
        .hash(&mut h);
    for slug in ["pocket-browser", "pocket-design", "design", "session-tags"] {
        has_extension(s, slug).hash(&mut h);
    }
    room.browser
        .as_ref()
        .map(|b| (b.available, b.open))
        .hash(&mut h);
    design_count(s, Some(rid)).hash(&mut h);
    for sub in &room.subagents {
        (sub.busy, sub.waiting.unwrap_or(false)).hash(&mut h);
    }
    s.team_bar_open.get(&rid).hash(&mut h);
    s.app.session_tags.get(&rid).map_or(0, Vec::len).hash(&mut h);
    (s.overlay == Some(Overlay::EditTags)).hash(&mut h);
    (s.overlay == Some(Overlay::Find)).hash(&mut h);
    (room.presence.len(), room.viewers.len(), room.clients).hash(&mut h);
    s.app.seen_at.get(&rid).hash(&mut h);
    s.topbar_more_menu.hash(&mut h);
    super::server_compat::feature_mask(s).hash(&mut h);
    h.finish()
}

/// Every input of `rail::render_rail`, except the theme.
pub(super) fn rail_version(s: &DesktopState) -> u64 {
    let mut h = DefaultHasher::new();
    s.app.sessions_rev.hash(&mut h);
    s.app.active_session.hash(&mut h);
    (s.app.rail_dest as u8).hash(&mut h);
    s.app.sidebar_folded.hash(&mut h);
    s.app.connection.label().hash(&mut h);
    s.app.user.name.hash(&mut h);
    crate::ui::account::rail_avatar_memo_key(s).hash(&mut h);
    s.workspace_board.is_some().hash(&mut h);
    matches!(
        s.workspace_board,
        Some(crate::app_state::WorkspaceBoard::Running)
    )
    .hash(&mut h);
    matches!(
        s.workspace_board,
        Some(crate::app_state::WorkspaceBoard::Subagents)
    )
    .hash(&mut h);
    (s.app.inspector == InspectorTab::Design).hash(&mut h);
    (s.app.inspector as u8).hash(&mut h);
    s.rail_pins.hash(&mut h);
    matches!(
        s.app.active_modal,
        Some(pp_state::ActiveModal::Extensions) | Some(pp_state::ActiveModal::Artifacts)
    )
    .hash(&mut h);
    design_count(s, s.app.active_session).hash(&mut h);
    if s.app.sidebar_folded {
        // The folded rail lists the first sessions in shortcut order with their unread dots.
        unordered(s.app.seen_at.iter()).hash(&mut h);
        s.app.pinned_sessions.hash(&mut h);
    }
    super::server_compat::feature_mask(s).hash(&mut h);
    h.finish()
}

/// Every input of `status_line::render_status_line`, except the theme and the bar width
/// (the line reads its own width with a tracked layout read).
pub(super) fn status_version(s: &DesktopState, room: Option<&RoomState>) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{:?}", s.app.connection).hash(&mut h);
    (
        s.app.connection_id.is_some(),
        s.app.connect_trial.is_some(),
        s.app.connect_keeps_current,
    )
        .hash(&mut h);
    s.app.demo_mode.hash(&mut h);
    s.app.status_order.hash(&mut h);
    s.app.status_hidden.hash(&mut h);
    super::server_compat::feature_mask(s).hash(&mut h);
    (s.app.guard.enabled, s.app.guard.ready, s.app.guard.available).hash(&mut h);
    if let Some(snap) = &s.app.usage_snapshot {
        snap.at.hash(&mut h);
        (super::usage_view::usage_server_now_ms(s, snap) / 60_000).hash(&mut h);
        for prov in &snap.providers {
            (
                &prov.id,
                &prov.name,
                &prov.status,
                prov.refreshable,
                &prov.held,
                &prov.model_holds,
            )
                .hash(&mut h);
            for win in &prov.windows {
                (
                    win.left,
                    win.tiny,
                    &win.tag,
                    &win.label,
                    &win.state,
                    win.reset_at,
                    &win.model,
                )
                    .hash(&mut h);
            }
        }
    }
    let Some(r) = room else {
        return h.finish();
    };
    r.header.id.hash(&mut h);
    r.agent
        .model
        .as_ref()
        .map(|m| (&m.provider, &m.model_id))
        .hash(&mut h);
    r.context_percent().map(f32::to_bits).hash(&mut h);
    r.stats.context_tokens.hash(&mut h);
    r.stats.ttft_ms.hash(&mut h);
    r.stats.tokens_per_sec.map(f64::to_bits).hash(&mut h);
    r.stats.cache_rate.map(f64::to_bits).hash(&mut h);
    r.stats.cost.to_bits().hash(&mut h);
    r.header.spend.spent.to_bits().hash(&mut h);
    r.header.spend.budget.map(f64::to_bits).hash(&mut h);
    s.app
        .active_session_item()
        .map(|item| {
            (
                item.budget.map(f64::to_bits),
                item.background,
                item.background_queued,
            )
        })
        .hash(&mut h);
    r.presence.len().hash(&mut h);
    for run in &r.agy_runs {
        (&run.id, &run.status, run.ended_at.is_some(), &run.outcome).hash(&mut h);
    }
    for q in &r.ask_someone_questions {
        (&q.status, q.answer.is_some(), q.used, q.link.is_some()).hash(&mut h);
    }
    (s.app.active_modal == Some(pp_state::ActiveModal::Background)).hash(&mut h);
    for job in &r.background {
        (&job.status, job.queued).hash(&mut h);
    }
    for item in &r.schedules {
        item.paused
            .as_ref()
            .is_none_or(|v| v.is_null() || v.as_bool() == Some(false))
            .hash(&mut h);
    }
    super::status_line::active_room_sandbox(s, r)
        .map(|sb| (sb.id.as_str(), sb.state.as_str()))
        .hash(&mut h);
    h.finish()
}
