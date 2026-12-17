use std::collections::HashSet;

use pp_protocol::types::ConversationId;
use pp_state::{AppAction, ColumnWidth, RoomState};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::{
    TEAM_BAR_ACTIVE_LIMIT, TEAM_BAR_FINISHED_LIMIT,
    TEAM_BAR_FINISHED_WINDOW_MS, TeamItem, TeamKind, WorkState, action_chip,
    icon_action_chip, lookup_approval_id, model_badge, peek_snippet,
    reference_now_ms, strip_markdown_preview, work_state_icon,
};

// ===========================================================================
// 1. In-Session Work / Team Bar (mounted directly above Composer)
// ===========================================================================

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

