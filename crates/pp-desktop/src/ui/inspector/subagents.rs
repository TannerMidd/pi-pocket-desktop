use pp_protocol::types::{
    SessionListItem, SubagentBoardEntry, SubagentSummary,
};
use pp_state::{AppAction, InspectorTab, RoomState};
use rune::{
    Cursor, El, ScrollSpec, TextStyle, col, el, row, text,
};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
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
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .flex_wrap()
        .gaps(6.0, 6.0)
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
            .min_w(0.0)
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

    let mut content = col()
        .key("subagents-content")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(12.0);

    if !room_subs.is_empty() {
        let mut group = col()
            .key("subagents-room-group")
            .w_full()
            .min_w(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sub) in room_subs.iter().enumerate() {
            if i > 0 {
                group = group.child(
                    el().key(format!("subagent-div-{}", sub.conversation_id))
                        .w_full()
                        .h(1.0)
                        .fill(t.hair),
                );
            }
            group = group.child(render_subagent_row(sub, k, t));
        }
        content = content.child(
            col()
                .key("subagents-section-room")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::CPU, 12.0, t.faint))
                        .child(
                            text(format!("ROOM SUBAGENTS ({})", room_subs.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint)
                                .truncate()
                                .fluid(),
                        ),
                )
                .child(group),
        );
    }

    if !board_subs.is_empty() {
        let mut group = col()
            .key("subagents-workspace-group")
            .w_full()
            .min_w(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sub) in board_subs.iter().take(24).enumerate() {
            if i > 0 {
                let div_cid = if sub.conversation_id != 0 {
                    sub.conversation_id
                } else {
                    sub.id
                };
                group = group.child(
                    el().key(format!("board-sub-div-{div_cid}"))
                        .w_full()
                        .h(1.0)
                        .fill(t.hair),
                );
            }
            group = group.child(render_board_subagent_row(sub, k, t));
        }
        content = content.child(
            col()
                .key("subagents-section-workspace")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::LAYERS, 12.0, t.faint))
                        .child(
                            text(format!("WORKSPACE SUBAGENTS ({})", board_subs.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint)
                                .truncate()
                                .fluid(),
                        ),
                )
                .child(group),
        );
    }

    if !running_sessions.is_empty() {
        let mut group = col()
            .key("subagents-running-group")
            .w_full()
            .min_w(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sess) in running_sessions.iter().enumerate() {
            if i > 0 {
                group = group.child(
                    el().key(format!("running-sess-div-{}", sess.id))
                        .w_full()
                        .h(1.0)
                        .fill(t.hair),
                );
            }
            group = group.child(render_running_session_row(sess, k, t));
        }
        content = content.child(
            col()
                .key("subagents-section-running")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::PULSE, 12.0, t.faint))
                        .child(
                            text(format!("RUNNING SESSIONS ({})", running_sessions.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint)
                                .truncate()
                                .fluid(),
                        ),
                )
                .child(group),
        );
    }

    col()
        .key("subagents-tab")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(board_bar)
        .child(
            col()
                .key("subagents-scroll")
                .w_full()
                .min_w(0.0)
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

    // Line 1: crisp state icon + wrapped bold name + optional model badge + right actions
    let mut title_col = col()
        .grow(1.0)
        .fluid()
        .gap(3.0)
        .child(
            text(name)
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .flow(),
        );

    if let Some(model) = sub.model.as_deref().filter(|m| !m.is_empty()) {
        title_col = title_col.child(
            row()
                .w_full()
                .min_w(0.0)
                .child(badge_pill(model, t.muted, t.well, k, t)),
        );
    }

    let title_click = row()
        .key(format!("subagent-open-title-{cid}"))
        .grow(1.0)
        .fluid()
        .gap(6.0)
        .items_start()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.open_subagent(cid);
        })
        .child(
            el().size(16.0, 16.0)
                .mt(1.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(title_col);

    let mut actions = row().gap(4.0).items_center();
    if is_active {
        actions = actions.child(compact_icon_action(
            format!("subagent-stop-{cid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop subagent",
            k,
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
            k,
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
        k,
        move |st: &mut DesktopState| {
            st.open_subagent(cid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_start()
        .child(title_click)
        .child(actions);

    let raw_preview = sub
        .error
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| sub.task.as_deref().filter(|s| !s.trim().is_empty()))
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
                        .flow(),
                ),
        );
    }

    row_col
}

fn render_board_subagent_row(sub: &SubagentBoardEntry, k: &Kit, t: &PocketTokens) -> El {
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
        .fluid()
        .gap(6.0)
        .items_start()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.open_subagent(cid);
        })
        .child(
            el().size(16.0, 16.0)
                .mt(1.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(
            col().grow(1.0).fluid().child(
                text(name)
                    .font(TextStyle::new(12.5, 600.0).lh(16.0))
                    .color(t.text)
                    .flow(),
            ),
        );

    let mut actions = row().gap(4.0).items_center();
    if is_active {
        actions = actions.child(compact_icon_action(
            format!("board-sub-stop-{cid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop subagent",
            k,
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
            k,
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
        k,
        move |st: &mut DesktopState| {
            st.open_subagent(cid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_start()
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
                        .flow(),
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

    let mut title_col = col()
        .grow(1.0)
        .fluid()
        .gap(3.0)
        .child(
            text(sess.display_title())
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .flow(),
        );

    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        title_col = title_col.child(
            row()
                .w_full()
                .min_w(0.0)
                .child(badge_pill(model, t.muted, t.well, k, t)),
        );
    }

    let title_click = row()
        .key(format!("running-sess-title-{sid}"))
        .grow(1.0)
        .fluid()
        .gap(6.0)
        .items_start()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.select_session(sid);
        })
        .child(
            el().size(16.0, 16.0)
                .mt(1.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(title_col);

    let mut actions = row().gap(4.0).items_center();
    if sess.busy || sess.waiting {
        actions = actions.child(compact_icon_action(
            format!("running-sess-stop-{sid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop session",
            k,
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
        k,
        move |st: &mut DesktopState| {
            st.select_session(sid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_start()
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
                        .flow(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{SessionListItem, SessionStep, SubagentBoardEntry, SubagentSummary};
    use pp_state::InspectorTab;
    use rune::{Env, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

    fn run_inspector(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn agents_inspector_state(inspector_width: f32) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.inspector = InspectorTab::Subagents;
        st.inspector_pane.set_width(inspector_width);

        // 120-character unbroken token + 600-character multi-word prompt.
        let unbroken_120 = format!("tok_{}", "0123456789abcdef".repeat(7)) + "wxyz";
        assert_eq!(unbroken_120.len(), 120);

        let mut prompt_600 = String::from(
            "Audit the desktop app repository for wrapping bugs, layout overflow, and subagent API \
             errors across narrow inspector panes and small desktop windows. ",
        );
        while prompt_600.len() < 480 {
            prompt_600.push_str(
                "Verify every prompt paragraph, error line, and session subtitle wraps cleanly \
                 within its card bounds without pushing the inspector wider. ",
            );
        }
        prompt_600.push_str(&unbroken_120);
        assert!(prompt_600.len() >= 600);

        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.subagents = vec![SubagentSummary {
                conversation_id: 8001,
                name: format!("room-subagent-{unbroken_120}"),
                model: Some("claude-sonnet-4-6-with-extra-model-qualifier".into()),
                task: Some(prompt_600.clone()),
                busy: true,
                ..Default::default()
            }];
        }

        st.app.subagents_board = vec![SubagentBoardEntry {
            id: 101,
            conversation_id: 8002,
            name: format!("workspace-subagent-{unbroken_120}"),
            asked: Some(prompt_600.clone()),
            failed: Some(true),
            answered_at: Some(1_797_536_470_000),
            ..Default::default()
        }];

        st.app.sessions.push(SessionListItem {
            id: 8003,
            title: Some(format!("Running session with {unbroken_120}")),
            cwd: "/mnt/games/Development/pi-pocket-desktop-polish".into(),
            busy: true,
            model: Some("claude-sonnet-4-6".into()),
            step: Some(SessionStep {
                text: prompt_600,
                at: 1_797_536_470_000,
                eta: None,
            }),
            ..Default::default()
        });

        st
    }

    #[test]
    fn b108d_l015_agents_inspector_wraps_long_prompt_and_unbroken_token() {
        for insp_w in [280.0_f32, 420.0_f32] {
            let label = format!("L-015 agents inspector width={insp_w}");
            let rt = run_inspector(agents_inspector_state(insp_w), (1280.0, 900.0));

            let slot = rect_of(&rt, "inspector-slot");
            assert!(
                (slot[2] - insp_w).abs() <= 1.0,
                "{label}: tab content forced inspector wider: slot={slot:?}, expected w={insp_w}"
            );

            assert_no_horizontal_overflow(&rt, "subagents-tab", &label);

            let tab = rect_of(&rt, "subagents-tab");
            for key in [
                "subagent-open-8001",
                "subagent-stop-8001",
                "board-sub-open-8002",
                "board-sub-dismiss-8002",
                "running-sess-open-8003",
                "running-sess-stop-8003",
            ] {
                let r = rect_of(&rt, key);
                assert!(
                    r[0] >= tab[0] - 1.0 && r[0] + r[2] <= tab[0] + tab[2] + 1.0,
                    "{label}: button `{key}` {r:?} escapes tab {tab:?}"
                );
            }

            // Prompts and long unbroken titles inside `subagents-tab` must wrap onto multiple lines.
            let prompt_rects: Vec<[f32; 4]> = rt
                .elements()
                .into_iter()
                .filter(|e| {
                    !e.exiting
                        && e.rect[0] >= tab[0] - 1.0
                        && e.text
                            .as_deref()
                            .is_some_and(|t| t.starts_with("Audit the desktop app repository"))
                })
                .map(|e| e.rect)
                .collect();
            assert!(
                prompt_rects.len() >= 2,
                "{label}: expected room & workspace prompt texts inside tab, got {}",
                prompt_rects.len()
            );
            for pr in prompt_rects {
                assert!(
                    pr[3] >= 40.0,
                    "{label}: 600-char prompt was clipped to single line instead of wrapping: {pr:?}"
                );
                assert!(
                    pr[0] + pr[2] <= tab[0] + tab[2] + 1.0,
                    "{label}: prompt {pr:?} overflows tab {tab:?}"
                );
            }

            for title_prefix in ["room-subagent-tok_", "workspace-subagent-tok_"] {
                let tr = rt
                    .elements()
                    .into_iter()
                    .find(|e| {
                        !e.exiting
                            && e.rect[0] >= tab[0] - 1.0
                            && e.text
                                .as_deref()
                                .is_some_and(|t| t.starts_with(title_prefix))
                    })
                    .unwrap_or_else(|| panic!("{label}: missing title `{title_prefix}`"))
                    .rect;
                assert!(
                    tr[3] >= 28.0,
                    "{label}: long unbroken title `{title_prefix}` did not wrap: {tr:?}"
                );
                assert!(
                    tr[0] + tr[2] <= tab[0] + tab[2] + 1.0,
                    "{label}: title `{title_prefix}` {tr:?} overflows tab {tab:?}"
                );
            }
        }

        // Also check Running tab mode and empty tab at 280pt inspector width.
        let mut running_st = agents_inspector_state(280.0);
        running_st.app.inspector = InspectorTab::Running;
        let rt_running = run_inspector(running_st, (1280.0, 900.0));
        assert_no_horizontal_overflow(&rt_running, "subagents-tab", "L-015 running tab 280pt");

        let mut empty_st = DesktopState::new_with_demo(None, None, true);
        empty_st.apply_scene("chat");
        empty_st.app.inspector = InspectorTab::Subagents;
        empty_st.inspector_pane.set_width(280.0);
        empty_st.app.subagents_board.clear();
        empty_st.app.sessions.iter_mut().for_each(|s| {
            s.busy = false;
            s.waiting = false;
            s.approval = None;
        });
        if let Some(room) = empty_st.app.rooms.get_mut(&101) {
            room.subagents.clear();
        }
        let rt_empty = run_inspector(empty_st, (1280.0, 900.0));
        assert_no_horizontal_overflow(&rt_empty, "subagents-tab-empty", "L-015 empty tab 280pt");
    }

    #[inline(never)]
    fn sk06_approval_agents_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.inspector = InspectorTab::Subagents;
        st.inspector_pane.set_width(360.0);
        st.app.subagents_board.clear();
        for sess in &mut st.app.sessions {
            sess.busy = false;
            sess.waiting = false;
            sess.approval = None;
        }
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.subagents = vec![SubagentSummary {
                conversation_id: 9101,
                name: "Room worker".into(),
                busy: false,
                ..Default::default()
            }];
        }
        st.app.sessions.push(SessionListItem {
            id: 9102,
            title: Some("Guard Approval Check".into()),
            cwd: "/mnt/games/Development/pi-pocket-desktop-polish".into(),
            waiting: true,
            approval: Some(pp_protocol::types::SessionApprovalBrief {
                id: "appr-sk06".into(),
                conversation_id: 9102,
                tool: "bash".into(),
                subject: "ls".into(),
                reason: "Needs approval".into(),
                requested_by: None,
                form: None,
                at: 1_797_536_470_000,
                count: 1,
            }),
            ..Default::default()
        });
        st
    }

    #[test]
    fn t120_sk06_removing_running_section_prints_no_unkeyed_shift() {
        let mut rt = Runtime::new(
            sk06_approval_agents_state(),
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.enable_key_warnings();
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }

        // Verify both ROOM SUBAGENTS and RUNNING SESSIONS are rendered initially.
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("subagent-card-9101")),
            "SK-06 setup: room subagent card must render"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("running-sess-9102")),
            "SK-06 setup: running session with pending approval must render"
        );

        // Answer the approval so RUNNING SESSIONS disappears while Agents tab stays open,
        // and update the remaining room subagent's preview (mirroring live SSE updates that
        // resize the surviving #0 section when the sibling count drops 2 -> 1).
        if let Some(sess) = rt.state.app.sessions.iter_mut().find(|s| s.id == 9102) {
            sess.approval = None;
            sess.waiting = false;
            sess.busy = false;
        }
        if let Some(room) = rt.state.app.rooms.get_mut(&101)
            && let Some(sub) = room.subagents.first_mut()
        {
            sub.task = Some("Completed approval check and wrote summary.".into());
        }
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        rt.frame(1.25);
        let warnings_after_remove: Vec<String> = rt
            .key_warnings()
            .unwrap_or(&[])
            .to_vec();
        rt.frame(1.50);
        let warnings_next_frame: Vec<String> = rt
            .key_warnings()
            .unwrap_or(&[])
            .to_vec();

        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("running-sess-9102")),
            "SK-06: running session card must disappear after approval is answered"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("subagent-card-9101")),
            "SK-06: room subagent card must remain rendered"
        );
        assert!(
            warnings_after_remove.is_empty() && warnings_next_frame.is_empty(),
            "SK-06: removing RUNNING SESSIONS must emit no key warnings (unkeyed sibling shift), \
             got frame1={warnings_after_remove:?}, frame2={warnings_next_frame:?}"
        );

        // Also verify direct children of the scroll content column are explicitly keyed.
        let all = rt.elements();
        let scroll_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("subagents-scroll"))
            .expect("SK-06: subagents-scroll must exist");
        let content_idx = all
            .iter()
            .position(|e| !e.exiting && e.parent == Some(scroll_idx))
            .expect("SK-06: scroll content column must exist");
        let section_children: Vec<_> = all
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(content_idx))
            .collect();
        assert!(!section_children.is_empty(), "SK-06: at least one section must render");
        for child in section_children {
            assert!(
                child.key.is_some(),
                "SK-06: every section inside subagents-scroll content must carry .key(..), \
                 found unkeyed child at {}",
                child.path
            );
        }
    }
}

