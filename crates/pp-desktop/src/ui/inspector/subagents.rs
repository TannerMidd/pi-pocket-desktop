use pp_protocol::types::{
    SessionListItem, SubagentBoardEntry, SubagentSummary,
};
use pp_state::{AppAction, InspectorTab, RoomState};
use rune::{
    Cursor, El, ScrollSpec, TextStyle, col, el, row, text,
};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::widgets::{empty_state, badge_pill, trailing_icon_small_button, trailing_icon_primary_button, compact_icon_action, strip_markdown_preview};

// ---------------------------------------------------------------------------
// Subagents / Running Tab
// ---------------------------------------------------------------------------

pub(super) fn render_subagents_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_running_mode = s.app.inspector == InspectorTab::Running;
    let room_subs: &[SubagentSummary] = room.map_or(&[], |r| r.subagents.as_slice());
    let board_subs: &[SubagentBoardEntry] = s.app.subagents_board.as_slice();
    let running_sessions: Vec<&SessionListItem> = s
        .app
        .sessions
        .iter()
        .filter(|sess| {
            !sess.is_archived() && (sess.busy || sess.waiting || sess.approval.is_some())
        })
        .collect();

    let primary_board = if is_running_mode {
        WorkspaceBoard::Running
    } else {
        WorkspaceBoard::Subagents
    };
    let secondary_board = if is_running_mode {
        WorkspaceBoard::Subagents
    } else {
        WorkspaceBoard::Running
    };
    let secondary_label = if is_running_mode {
        "Subagents"
    } else {
        "Running"
    };

    let board_bar = row()
        .key("subagents-board-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(trailing_icon_primary_button(
            "Open full board",
            &icons::ARROW_UP_RIGHT,
            k,
            t,
            move |st: &mut DesktopState| {
                st.open_workspace_board(primary_board.clone());
            },
        ))
        .child(trailing_icon_small_button(
            secondary_label,
            &icons::ARROW_UP_RIGHT,
            k,
            t,
            move |st: &mut DesktopState| {
                st.open_workspace_board(secondary_board.clone());
            },
        ));

    if room_subs.is_empty() && board_subs.is_empty() && running_sessions.is_empty() {
        return col()
            .key("subagents-tab-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(board_bar)
            .child(empty_state(
                "No active subagents or runs",
                "Spawned subagents and active sessions across your workspace appear here.",
                k,
                t,
            ));
    }

    let mut content = col().w_full().padding(10.0).gap(12.0);

    if !room_subs.is_empty() {
        let mut group = col()
            .w_full()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sub) in room_subs.iter().enumerate() {
            if i > 0 {
                group = group.child(el().w_full().h(1.0).fill(t.hair));
            }
            group = group.child(render_subagent_row(sub, k, t));
        }
        content = content.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::CPU, 12.0, t.faint))
                        .child(
                            text(format!("ROOM SUBAGENTS ({})", room_subs.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        ),
                )
                .child(group),
        );
    }

    if !board_subs.is_empty() {
        let mut group = col()
            .w_full()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sub) in board_subs.iter().take(24).enumerate() {
            if i > 0 {
                group = group.child(el().w_full().h(1.0).fill(t.hair));
            }
            group = group.child(render_board_subagent_row(sub, k, t));
        }
        content = content.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::LAYERS, 12.0, t.faint))
                        .child(
                            text(format!("WORKSPACE SUBAGENTS ({})", board_subs.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        ),
                )
                .child(group),
        );
    }

    if !running_sessions.is_empty() {
        let mut group = col()
            .w_full()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sess) in running_sessions.iter().enumerate() {
            if i > 0 {
                group = group.child(el().w_full().h(1.0).fill(t.hair));
            }
            group = group.child(render_running_session_row(sess, k, t));
        }
        content = content.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::PULSE, 12.0, t.faint))
                        .child(
                            text(format!("RUNNING SESSIONS ({})", running_sessions.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        ),
                )
                .child(group),
        );
    }

    col()
        .key("subagents-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(board_bar)
        .child(
            col()
                .key("subagents-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .scroll_bar(k),
        )
}

fn state_icon_for_derived(state: &str, size: f32, t: &PocketTokens) -> El {
    match state.to_ascii_lowercase().as_str() {
        "waiting" | "approval" => icons::svg(&icons::ALERT, size, t.warn),
        "working" | "running" => el()
            .size(size, size)
            .center()
            .child(
                el().size((size * 0.92).max(12.0), (size * 0.92).max(12.0))
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .center()
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.brand)),
            ),
        "queued" | "pending" => icons::svg(&icons::CLOCK, (size - 0.5).max(11.0), t.muted),
        "failed" | "error" => icons::svg(&icons::CLOSE, size, t.err),
        "stopped" | "aborted" => icons::svg(&icons::STOP, (size - 1.5).max(10.0), t.muted),
        _ => icons::svg(&icons::CHECK, size, t.ok),
    }
}

fn render_subagent_row(sub: &SubagentSummary, k: &Kit, t: &PocketTokens) -> El {
    let cid = sub.conversation_id;
    let derived = sub.derived_state();
    let is_active = matches!(derived, "working" | "waiting" | "running");
    let is_failed = matches!(derived, "failed" | "error") || sub.error.is_some();
    let is_waiting = matches!(derived, "waiting" | "approval");
    let can_dismiss = sub.is_unresolved_failure();
    let dismiss_at = sub.answered_at.or(sub.asked_at).unwrap_or(0);

    let name = if sub.name.is_empty() {
        format!("Subagent #{cid}")
    } else {
        sub.name.clone()
    };

    // Line 1: crisp state icon + bold name + optional model badge + right actions
    let mut title_click = row()
        .key(format!("subagent-open-title-{cid}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.open_subagent(cid);
        })
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(
            text(name)
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    if let Some(model) = sub.model.as_deref().filter(|m| !m.is_empty()) {
        title_click = title_click.child(badge_pill(model, t.muted, t.well, k, t));
    }

    let mut actions = row().gap(4.0).items_center();
    if is_active {
        actions = actions.child(compact_icon_action(
            format!("subagent-stop-{cid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop subagent",
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Abort(cid));
            },
        ));
    }
    if can_dismiss {
        actions = actions.child(compact_icon_action(
            format!("subagent-dismiss-{cid}"),
            &icons::CLOSE,
            t.muted,
            t.well,
            "Dismiss failure",
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::DismissSubagent {
                    conv_id: cid,
                    at: dismiss_at,
                });
            },
        ));
    }
    actions = actions.child(compact_icon_action(
        format!("subagent-open-{cid}"),
        &icons::ARROW_UP_RIGHT,
        t.muted,
        t.well,
        "Open subagent",
        move |st: &mut DesktopState| {
            st.open_subagent(cid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(title_click)
        .child(actions);

    let raw_preview = sub
        .error
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| sub.task.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let snippet = strip_markdown_preview(raw_preview);
    let snippet_color = if is_failed {
        t.err
    } else if is_waiting {
        t.warn
    } else {
        t.muted
    };

    let mut row_col = col()
        .key(format!("subagent-card-{cid}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.5)
        .gap(3.0)
        .hover_fill(t.card_raised)
        .child(line_one);

    if !snippet.is_empty() {
        row_col = row_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_subagent(cid);
                })
                .child(
                    text(snippet)
                        .font(TextStyle::new(11.5, 420.0).lh(15.0))
                        .color(snippet_color)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    row_col
}

fn render_board_subagent_row(sub: &SubagentBoardEntry, _k: &Kit, t: &PocketTokens) -> El {
    let cid = if sub.conversation_id != 0 {
        sub.conversation_id
    } else {
        sub.id
    };
    let derived = sub.derived_state();
    let is_active = matches!(derived, "working" | "waiting");
    let is_failed = matches!(derived, "failed" | "error") || sub.error.is_some();
    let is_waiting = matches!(derived, "waiting" | "approval");
    let can_dismiss = sub.is_unresolved_failure();
    let dismiss_at = sub.answered_at.or(sub.asked_at).unwrap_or(0);

    let name = if sub.name.is_empty() {
        format!("Subagent #{cid}")
    } else {
        sub.name.clone()
    };

    let title_click = row()
        .key(format!("board-sub-title-{cid}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.open_subagent(cid);
        })
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(
            text(name)
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    let mut actions = row().gap(4.0).items_center();
    if is_active {
        actions = actions.child(compact_icon_action(
            format!("board-sub-stop-{cid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop subagent",
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Abort(cid));
            },
        ));
    }
    if can_dismiss {
        actions = actions.child(compact_icon_action(
            format!("board-sub-dismiss-{cid}"),
            &icons::CLOSE,
            t.muted,
            t.well,
            "Dismiss failure",
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::DismissSubagent {
                    conv_id: cid,
                    at: dismiss_at,
                });
            },
        ));
    }
    actions = actions.child(compact_icon_action(
        format!("board-sub-open-{cid}"),
        &icons::ARROW_UP_RIGHT,
        t.muted,
        t.well,
        "Open subagent",
        move |st: &mut DesktopState| {
            st.open_subagent(cid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(title_click)
        .child(actions);

    let raw_preview = sub
        .error
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| sub.asked.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let snippet = strip_markdown_preview(raw_preview);
    let snippet_color = if is_failed {
        t.err
    } else if is_waiting {
        t.warn
    } else {
        t.muted
    };

    let mut row_col = col()
        .key(format!("board-sub-card-{cid}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.5)
        .gap(3.0)
        .hover_fill(t.card_raised)
        .child(line_one);

    if !snippet.is_empty() {
        row_col = row_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_subagent(cid);
                })
                .child(
                    text(snippet)
                        .font(TextStyle::new(11.5, 420.0).lh(15.0))
                        .color(snippet_color)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    row_col
}

fn render_running_session_row(sess: &SessionListItem, k: &Kit, t: &PocketTokens) -> El {
    let sid = sess.id;
    let derived = if sess.approval.is_some() {
        "approval"
    } else if sess.is_failed() {
        "failed"
    } else if sess.waiting {
        "waiting"
    } else if sess.busy {
        "working"
    } else {
        "done"
    };
    let is_waiting = sess.approval.is_some() || sess.waiting;

    let mut title_click = row()
        .key(format!("running-sess-title-{sid}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.select_session(sid);
        })
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(
            text(sess.display_title())
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        title_click = title_click.child(badge_pill(model, t.muted, t.well, k, t));
    }

    let mut actions = row().gap(4.0).items_center();
    if sess.busy || sess.waiting {
        actions = actions.child(compact_icon_action(
            format!("running-sess-stop-{sid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop session",
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Abort(sid));
            },
        ));
    }
    actions = actions.child(compact_icon_action(
        format!("running-sess-open-{sid}"),
        &icons::ARROW_UP_RIGHT,
        t.muted,
        t.well,
        "Open session",
        move |st: &mut DesktopState| {
            st.select_session(sid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(title_click)
        .child(actions);

    let step_clean = sess
        .step
        .as_ref()
        .map(|st| strip_markdown_preview(&st.text))
        .filter(|s| !s.is_empty());
    let subtitle = match step_clean {
        Some(step_txt) => format!("{} · {step_txt}", sess.folder_basename()),
        None => sess.folder_basename().to_string(),
    };

    col()
        .key(format!("running-sess-{sid}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.5)
        .gap(3.0)
        .hover_fill(t.card_raised)
        .child(line_one)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.select_session(sid);
                })
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.5, 420.0).lh(15.0))
                        .color(if is_waiting { t.warn } else { t.muted })
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
}

