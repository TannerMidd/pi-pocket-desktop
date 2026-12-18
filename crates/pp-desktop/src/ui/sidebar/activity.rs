use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, RunningBoard, RunningBoardTask, SessionListItem};
use pp_state::family::FamilyIndex;
use pp_state::group_sessions_priority;
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::row::render_session_row_with_family;
use super::{render_empty_list, render_section_header, render_sidebar_section_label};

/// Internal plumbing task kinds hidden from the Running Board unless held or errored
/// (mirrors `INTERNAL_TASKS` in `web/running-board.js` and `ui/boards/running.rs`).
fn is_internal_task_kind(kind: &str) -> bool {
    matches!(
        kind,
        "pocket.subagent-stall-watch"
            | "pocket.linked-stall-watch"
            | "pocket.subagent-reporter"
            | "pocket.subagent-courier"
    )
}

/// Mirrors `visibleTask` in `web/running-board.js` and `is_visible_board_task` in
/// `ui/boards/running.rs`.
fn is_visible_board_task(task: &RunningBoardTask) -> bool {
    if task.kind == "pocket.schedule" {
        return false;
    }
    if !is_internal_task_kind(task.kind.as_str()) {
        return true;
    }
    task.status.eq_ignore_ascii_case("error")
        || task.status.eq_ignore_ascii_case("failed")
        || task.status.eq_ignore_ascii_case("held")
        || task.label.starts_with("holding subagents' reports:")
}

fn is_schedule_paused(sv: &serde_json::Value) -> bool {
    sv.get("paused").is_some_and(|v| !v.is_null() && v != false)
}

/// Counts active items from `RunningBoard` matching what the Running Board shows:
/// active runs (`rs.busy`), visible tasks (shell commands, background jobs, extension
/// commands, and held/errored internal tasks), and active (non-paused) scheduled jobs.
fn running_board_active_count(rb: &RunningBoard) -> usize {
    let mut seen_runs: HashSet<ConversationId> = HashSet::new();
    let mut seen_tasks: HashSet<(ConversationId, u64)> = HashSet::new();
    for rs in &rb.sessions {
        if rs.busy {
            seen_runs.insert(rs.id);
        }
        for task in &rs.tasks {
            if !is_visible_board_task(task) {
                continue;
            }
            let task_cid = task.conversation_id.unwrap_or(rs.id);
            seen_tasks.insert((task_cid, task.id));
        }
    }

    let mut seen_scheds: HashSet<(ConversationId, String)> = HashSet::new();
    for sv in &rb.schedules {
        if is_schedule_paused(sv) {
            continue;
        }
        let sched_id = sv.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if sched_id.is_empty() {
            continue;
        }
        let conv_id = sv
            .get("conversationId")
            .or_else(|| sv.get("session"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        seen_scheds.insert((conv_id, sched_id.to_string()));
    }

    seen_runs.len() + seen_tasks.len() + seen_scheds.len()
}

fn running_board_subtitle(board: Option<&RunningBoard>) -> String {
    match board.map(running_board_active_count) {
        None => "…".to_string(),
        Some(1) => "1 active run or scheduled job".to_string(),
        Some(n) => format!("{n} active runs & scheduled jobs"),
    }
}

/// Compact memo key for the Activity page's board tiles (`running_board` active count,
/// active subagents count, and which workspace board is open). Returns `None` outside
/// the Activity page so other sidebar tabs pay zero work, and ignores unchanged poll
/// fields (such as `running_board.now`) so unchanged polls never rebuild the sidebar.
pub(crate) fn activity_boards_memo_key(s: &DesktopState) -> Option<(Option<usize>, usize, u8)> {
    if s.app.rail_dest != pp_state::RailDestination::Activity {
        return None;
    }
    let running_count = s.app.running_board.as_ref().map(running_board_active_count);
    let subagents_active = s
        .app
        .subagents_board
        .iter()
        .filter(|sub| matches!(sub.derived_state(), "working" | "waiting"))
        .count();
    let open_board = match s.workspace_board {
        Some(WorkspaceBoard::Subagents) => 1,
        Some(WorkspaceBoard::Running) => 2,
        _ => 0,
    };
    Some((running_count, subagents_active, open_board))
}

fn render_stat_tile(label: &str, value: usize, accent: Color, t: &PocketTokens, k: &Kit) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .padding(8.0)
        .gap(2.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            text(value.to_string())
                .font(TextStyle::new(16.0, 620.0).mono().lh(20.0))
                .color(accent),
        )
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
}

pub(super) fn render_activity_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let buckets = group_sessions_priority(&s.app);
    let family = FamilyIndex::build(&s.app.sessions);
    let by_id: HashMap<ConversationId, &SessionListItem> =
        s.app.sessions.iter().map(|sess| (sess.id, sess)).collect();
    let ref_now_ms = s
        .app
        .sessions
        .iter()
        .map(|x| x.updated_at)
        .max()
        .unwrap_or(0);

    let failed_count = buckets
        .needs_you
        .iter()
        .filter(|x| x.is_failed() || x.has_failed_agents())
        .count();
    let active_total = buckets.needs_you.len() + buckets.working.len();
    let subagents_active = s
        .app
        .subagents_board
        .iter()
        .filter(|sub| matches!(sub.derived_state(), "working" | "waiting"))
        .count();
    let subagents_board_open = matches!(s.workspace_board, Some(WorkspaceBoard::Subagents));
    let running_board_open = matches!(s.workspace_board, Some(WorkspaceBoard::Running));

    let header = row()
        .key("sidebar-activity-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .gap(8.0)
        .items_center()
        .child(
            text("Activity")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        )
        .child(
            el().px(6.0)
                .py(1.5)
                .radius(t.r_pill)
                .fill(if active_total > 0 {
                    t.brand_soft
                } else {
                    t.well
                })
                .child(
                    text(active_total.to_string())
                        .font(TextStyle::new(10.5, 560.0).mono().lh(13.0))
                        .color(if active_total > 0 { t.brand } else { t.muted }),
                ),
        );

    let stats_row = row()
        .w_full()
        .px(12.0)
        .pb(8.0)
        .gap(6.0)
        .child(render_stat_tile(
            "Waiting",
            buckets.needs_you.len(),
            t.warn,
            t,
            k,
        ))
        .child(render_stat_tile(
            "Working",
            buckets.working.len(),
            t.brand,
            t,
            k,
        ))
        .child(render_stat_tile("Failed", failed_count, t.err, t, k));

    // Sleek borderless quick-launch Workspace Board rows
    let board_rows = col()
        .key("activity-board-cards")
        .w_full()
        .px(8.0)
        .pb(8.0)
        .gap(2.0)
        .child(render_sidebar_section_label("BOARDS", false, t))
        .child(
            row()
                .key("activity-board-subagents")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .fill(if subagents_board_open {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.open_workspace_board(WorkspaceBoard::Subagents);
                })
                .child(el().w(18.0).center().child(icons::svg(
                    &icons::LAYERS,
                    15.0,
                    if subagents_board_open {
                        t.brand
                    } else {
                        t.muted
                    },
                )))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(1.5)
                        .child(
                            text("Subagents Board")
                                .font(TextStyle::new(12.5, 540.0).lh(16.0))
                                .color(if subagents_board_open {
                                    t.brand
                                } else {
                                    t.text
                                })
                                .truncate(),
                        )
                        .child(
                            text(if subagents_active > 0 {
                                format!("{subagents_active} active across workspace")
                            } else {
                                "Monitor, steer & dismiss subagents".to_string()
                            })
                            .font(TextStyle::new(11.0, 420.0).lh(14.5))
                            .color(t.muted)
                            .truncate(),
                        ),
                )
                .child(icons::svg(
                    &icons::ARROW_UP_RIGHT,
                    13.0,
                    if subagents_board_open {
                        t.brand
                    } else {
                        t.faint
                    },
                )),
        )
        .child(
            row()
                .key("activity-board-running")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .fill(if running_board_open {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.open_workspace_board(WorkspaceBoard::Running);
                })
                .child(el().w(18.0).center().child(icons::svg(
                    &icons::PULSE,
                    15.0,
                    if running_board_open { t.brand } else { t.muted },
                )))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(1.5)
                        .child(
                            text("Running Board")
                                .font(TextStyle::new(12.5, 540.0).lh(16.0))
                                .color(if running_board_open { t.brand } else { t.text })
                                .truncate(),
                        )
                        .child(
                            text(running_board_subtitle(s.app.running_board.as_ref()))
                                .font(TextStyle::new(11.0, 420.0).lh(14.5))
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(icons::svg(
                    &icons::ARROW_UP_RIGHT,
                    13.0,
                    if running_board_open { t.brand } else { t.faint },
                )),
        );

    let mut body_inner = col().w_full().px(8.0).py(8.0).gap(4.0);

    if buckets.needs_you.is_empty() && buckets.working.is_empty() {
        body_inner = body_inner.child(render_empty_list(
            "All quiet — no approvals or active runs",
            t,
            k,
        ));
    } else {
        if !buckets.needs_you.is_empty() {
            body_inner = body_inner.child(render_section_header(
                "act-needs".to_string(),
                "Needs attention",
                buckets.needs_you.len(),
                t.warn,
                Some(t.warn),
                t,
                k,
            ));
            for sess in buckets.needs_you {
                body_inner = body_inner.child(render_session_row_with_family(
                    s,
                    sess,
                    &family,
                    &by_id,
                    ref_now_ms,
                    "act-needs",
                    true,
                    false,
                    false,
                    false,
                    t,
                    k,
                ));
            }
        }
        if !buckets.working.is_empty() {
            body_inner = body_inner.child(render_section_header(
                "act-working".to_string(),
                "In progress",
                buckets.working.len(),
                t.brand,
                Some(t.brand),
                t,
                k,
            ));
            for sess in buckets.working {
                body_inner = body_inner.child(render_session_row_with_family(
                    s,
                    sess,
                    &family,
                    &by_id,
                    ref_now_ms,
                    "act-working",
                    false,
                    false,
                    false,
                    false,
                    t,
                    k,
                ));
            }
        }
    }

    let body = col()
        .key("sidebar-activity-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .scroll_bar(k);

    col()
        .key("sidebar-activity-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_mount(|st: &mut DesktopState, tx: &mut Tx| {
            if st.app.running_board.is_none() {
                st.send_command(BackendCommand::LoadRunningBoard);
            }
            tx.live_only();
        })
        .child(header)
        .child(stats_row)
        .child(board_rows)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(body)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{RunningBoard, RunningBoardSession, RunningBoardTask, ServerEvent};
    use pp_state::RailDestination;
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    fn run_activity(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        rt
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn texts_inside(rt: &Runtime<DesktopState>, container_key: &str) -> Vec<String> {
        let all = rt.elements();
        let Some(root_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(container_key))
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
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
                out.push(txt.clone());
            }
        }
        out
    }

    #[test]
    fn b226h_l025_activity_tile_counts_running_board_runs_and_jobs() {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.rail_dest = RailDestination::Activity;
        st.app.sidebar_folded = false;
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![
                RunningBoardSession {
                    id: 101,
                    title: "Active run".into(),
                    busy: true,
                    approvals: 0,
                    cwd: "/repo/app".into(),
                    model: Some("faux-1".into()),
                    spent: 0.12,
                    tasks: vec![],
                },
                RunningBoardSession {
                    id: 102,
                    title: "Background jobs".into(),
                    busy: false,
                    approvals: 0,
                    cwd: "/repo/app".into(),
                    model: Some("faux-1".into()),
                    spent: 0.0,
                    tasks: vec![
                        RunningBoardTask {
                            id: 11,
                            kind: "pocket.background".into(),
                            label: "running in the background: cargo test".into(),
                            status: "running".into(),
                            ..RunningBoardTask::default()
                        },
                        RunningBoardTask {
                            id: 12,
                            kind: "pocket.background".into(),
                            label: "running in the background: npm run build".into(),
                            status: "queued".into(),
                            ..RunningBoardTask::default()
                        },
                    ],
                },
            ],
            schedules: vec![],
        });

        let rt = run_activity(st, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "sidebar-activity-page", "activity-1-run-2-jobs");

        let tile_texts = texts_inside(&rt, "activity-board-running");
        assert!(
            tile_texts
                .iter()
                .any(|t| t == "3 active runs & scheduled jobs"),
            "expected '3 active runs & scheduled jobs' in activity-board-running, got: {tile_texts:?}"
        );
    }

    #[test]
    fn b226h_l025_activity_page_loads_running_board_once_and_shows_ellipsis() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.rail_dest = RailDestination::Sessions;
        st.app.sidebar_folded = false;
        assert!(st.app.running_board.is_none());

        let mut rt = run_activity(st, (1280.0, 800.0));
        let before_cmds = drain_cmds(&mut rx);
        assert!(
            !before_cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadRunningBoard)),
            "Sessions page must not load RunningBoard: {before_cmds:?}"
        );

        // Open the Activity page from the rail.
        rt.click("rail-dest-Activity");
        for step in 0..6 {
            rt.frame(1.0 + step as f64 * 0.016);
        }
        assert_eq!(rt.state.app.rail_dest, RailDestination::Activity);
        assert_no_horizontal_overflow(&rt, "sidebar-activity-page", "activity-loading");

        let cmds = drain_cmds(&mut rx);
        let load_count = cmds
            .iter()
            .filter(|c| matches!(c, BackendCommand::LoadRunningBoard))
            .count();
        assert_eq!(
            load_count, 1,
            "opening Activity with unloaded board must dispatch LoadRunningBoard once, got: {cmds:?}"
        );

        let loading_texts = texts_inside(&rt, "activity-board-running");
        assert!(
            loading_texts.iter().any(|t| t == "…"),
            "unloaded Running Board tile must show '…', got: {loading_texts:?}"
        );

        // Additional frames while still loading must not re-dispatch LoadRunningBoard.
        for step in 0..4 {
            rt.frame(2.0 + step as f64 * 0.016);
        }
        let extra_cmds = drain_cmds(&mut rx);
        assert!(
            !extra_cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadRunningBoard)),
            "staying on Activity page must not dispatch LoadRunningBoard again: {extra_cmds:?}"
        );

        // Delivering RunningBoardLoaded immediately refreshes the open Activity sidebar
        // without needing to navigate away, and reopening Activity must not re-fetch.
        rt.update(|s, _tx| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::RunningBoardLoaded(
                RunningBoard {
                    now: 1_760_000_000_000,
                    sessions: vec![RunningBoardSession {
                        id: 201,
                        title: "Audit".into(),
                        busy: false,
                        approvals: 0,
                        cwd: "/repo/app".into(),
                        model: None,
                        spent: 0.0,
                        tasks: vec![
                            RunningBoardTask {
                                id: 1,
                                kind: "pocket.background".into(),
                                label: "running in the background: job 1".into(),
                                status: "running".into(),
                                ..RunningBoardTask::default()
                            },
                            RunningBoardTask {
                                id: 2,
                                kind: "pocket.background".into(),
                                label: "running in the background: job 2".into(),
                                status: "running".into(),
                                ..RunningBoardTask::default()
                            },
                        ],
                    }],
                    schedules: vec![],
                },
            )));
        });
        rt.frame(3.0);

        let loaded_texts = texts_inside(&rt, "activity-board-running");
        assert!(
            loaded_texts
                .iter()
                .any(|t| t == "2 active runs & scheduled jobs"),
            "after RunningBoardLoaded, tile must show '2 active runs & scheduled jobs', got: {loaded_texts:?}"
        );

        // Leaving and reopening Activity with the board already loaded must not re-fetch.
        rt.click("rail-dest-Sessions");
        rt.frame(4.0);
        rt.click("rail-dest-Activity");
        rt.frame(5.0);
        let reopen_cmds = drain_cmds(&mut rx);
        assert!(
            !reopen_cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadRunningBoard)),
            "reopening Activity with board already loaded must not dispatch LoadRunningBoard: {reopen_cmds:?}"
        );
    }

    #[test]
    fn b226h_l025_live_running_board_loaded_invalidates_open_activity_sidebar() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.rail_dest = RailDestination::Activity;
        st.app.sidebar_folded = false;

        let mut rt = run_activity(st, (1280.0, 800.0));
        drain_cmds(&mut rx);
        assert!(
            texts_inside(&rt, "activity-board-running")
                .iter()
                .any(|t| t == "…")
        );

        rt.update(|s, _tx| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::RunningBoardLoaded(
                RunningBoard {
                    now: 1_760_000_000_000,
                    sessions: vec![RunningBoardSession {
                        id: 201,
                        title: "Audit".into(),
                        busy: false,
                        approvals: 0,
                        cwd: "/repo/app".into(),
                        model: None,
                        spent: 0.0,
                        tasks: vec![RunningBoardTask {
                            id: 1,
                            kind: "pocket.background".into(),
                            label: "running in the background: job 1".into(),
                            status: "running".into(),
                            ..RunningBoardTask::default()
                        }],
                    }],
                    schedules: vec![],
                },
            )));
        });
        rt.frame(2.0);

        let texts = texts_inside(&rt, "activity-board-running");
        assert!(
            texts.iter().any(|t| t == "1 active run or scheduled job"),
            "open Activity sidebar must refresh immediately on RunningBoardLoaded, got: {texts:?}"
        );
    }

    #[test]
    fn b226h_l025_sidebar_ver_tracks_boards_and_stays_stable_across_unchanged_polls() {
        use pp_protocol::types::SubagentBoardEntry;

        use crate::app_state::WorkspaceBoard;
        use crate::ui::sidebar_memo_version;

        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.rail_dest = RailDestination::Activity;
        st.app.sidebar_folded = false;

        let mut rt = run_activity(st, (1280.0, 800.0));
        let v_unloaded_1 = sidebar_memo_version(&rt.state);
        rt.frame(1.0);
        let v_unloaded_2 = sidebar_memo_version(&rt.state);
        assert_eq!(
            v_unloaded_1, v_unloaded_2,
            "2 frames with the same unloaded board must produce the same sidebar_ver"
        );

        let board_at = |now: u64, task_count: usize| RunningBoard {
            now,
            sessions: vec![RunningBoardSession {
                id: 201,
                title: "Audit".into(),
                busy: false,
                approvals: 0,
                cwd: "/repo/app".into(),
                model: None,
                spent: 0.0,
                tasks: (0..task_count)
                    .map(|idx| RunningBoardTask {
                        id: idx as u64 + 1,
                        kind: "pocket.background".into(),
                        label: format!("running in the background: job {}", idx + 1),
                        status: "running".into(),
                        ..RunningBoardTask::default()
                    })
                    .collect(),
            }],
            schedules: vec![],
        };

        // RunningBoardLoaded changes sidebar_ver from unloaded to loaded (even for 0 items).
        rt.update(|s, _tx| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::RunningBoardLoaded(
                board_at(1_760_000_000_000, 0),
            )));
        });
        rt.frame(2.0);
        let v_zero_1 = sidebar_memo_version(&rt.state);
        assert_ne!(
            v_zero_1, v_unloaded_1,
            "unloaded -> 0 loaded must invalidate"
        );
        assert!(
            texts_inside(&rt, "activity-board-running")
                .iter()
                .any(|t| t == "0 active runs & scheduled jobs")
        );

        // Two frames (and a poll tick with a newer `now` and identical counts) keep the same sidebar_ver.
        rt.frame(3.0);
        assert_eq!(
            sidebar_memo_version(&rt.state),
            v_zero_1,
            "2 frames with the same board must give the same sidebar_ver"
        );
        rt.update(|s, _tx| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::RunningBoardLoaded(
                board_at(1_760_000_002_000, 0),
            )));
        });
        rt.frame(4.0);
        assert_eq!(
            sidebar_memo_version(&rt.state),
            v_zero_1,
            "unchanged poll tick (newer board.now, same counts) must not change sidebar_ver"
        );

        // Count change invalidates sidebar_ver.
        rt.update(|s, _tx| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::RunningBoardLoaded(
                board_at(1_760_000_004_000, 2),
            )));
        });
        rt.frame(5.0);
        let v_two = sidebar_memo_version(&rt.state);
        assert_ne!(v_two, v_zero_1, "0 -> 2 running board jobs must invalidate");

        // SubagentsBoardLoaded invalidates sidebar_ver and refreshes the Subagents Board tile.
        rt.update(|s, _tx| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::SubagentsBoardLoaded(
                vec![SubagentBoardEntry {
                    id: 501,
                    name: "helper".into(),
                    conversation_id: 201,
                    busy: true,
                    ..SubagentBoardEntry::default()
                }],
            )));
        });
        rt.frame(6.0);
        let v_sub = sidebar_memo_version(&rt.state);
        assert_ne!(
            v_sub, v_two,
            "SubagentsBoardLoaded active count must invalidate"
        );
        assert!(
            texts_inside(&rt, "activity-board-subagents")
                .iter()
                .any(|t| t == "1 active across workspace"),
            "open Activity sidebar must refresh Subagents Board tile on SubagentsBoardLoaded"
        );

        // Workspace board change invalidates sidebar_ver.
        rt.update(|s, _tx| {
            s.workspace_board = Some(WorkspaceBoard::Running);
        });
        rt.frame(7.0);
        let v_open_running = sidebar_memo_version(&rt.state);
        assert_ne!(
            v_open_running, v_sub,
            "opening WorkspaceBoard::Running must invalidate sidebar_ver"
        );
    }

    #[test]
    fn b226h_l025_singular_zero_schedules_and_internal_task_filtering() {
        // 0 active items: healthy internal watchers, pocket.schedule task, and paused schedule do not count.
        let mut st_zero = DesktopState::new_with_demo(None, None, false);
        st_zero.app.rail_dest = RailDestination::Activity;
        st_zero.app.sidebar_folded = false;
        st_zero.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![RunningBoardSession {
                id: 301,
                title: "Idle with watchers".into(),
                busy: false,
                approvals: 0,
                cwd: "/repo/app".into(),
                model: None,
                spent: 0.0,
                tasks: vec![
                    RunningBoardTask {
                        id: 1,
                        kind: "pocket.subagent-stall-watch".into(),
                        label: "watching subagents for work with no progress".into(),
                        status: "sleeping".into(),
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 2,
                        kind: "pocket.linked-stall-watch".into(),
                        label: "watching linked sessions for work with no progress".into(),
                        status: "sleeping".into(),
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 3,
                        kind: "pocket.schedule".into(),
                        label: "scheduled prompt".into(),
                        status: "sleeping".into(),
                        ..RunningBoardTask::default()
                    },
                ],
            }],
            schedules: vec![json!({
                "id": "sched-paused",
                "session": 301,
                "text": "Paused job",
                "next": 1_760_000_600_000u64,
                "paused": 1_760_000_000_000u64
            })],
        });
        let rt_zero = run_activity(st_zero, (900.0, 700.0));
        assert_no_horizontal_overflow(&rt_zero, "sidebar-activity-page", "activity-zero-900");
        let zero_texts = texts_inside(&rt_zero, "activity-board-running");
        assert!(
            zero_texts
                .iter()
                .any(|t| t == "0 active runs & scheduled jobs"),
            "expected '0 active runs & scheduled jobs', got: {zero_texts:?}"
        );

        // 1 active item (singular): 1 active scheduled job.
        let mut st_one = DesktopState::new_with_demo(None, None, false);
        st_one.app.rail_dest = RailDestination::Activity;
        st_one.app.sidebar_folded = false;
        st_one.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![],
            schedules: vec![json!({
                "id": "sched-1",
                "session": 301,
                "text": "Nightly check",
                "next": 1_760_000_600_000u64
            })],
        });
        let rt_one = run_activity(st_one, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt_one, "sidebar-activity-page", "activity-one-1280");
        let one_texts = texts_inside(&rt_one, "activity-board-running");
        assert!(
            one_texts
                .iter()
                .any(|t| t == "1 active run or scheduled job"),
            "expected singular '1 active run or scheduled job', got: {one_texts:?}"
        );

        // Mixed: 1 busy run + 1 shell task + 1 errored internal task + 1 active schedule = 4
        // (paused schedule & duplicate task ignored).
        let mut st_mix = DesktopState::new_with_demo(None, None, false);
        st_mix.app.rail_dest = RailDestination::Activity;
        st_mix.app.sidebar_folded = false;
        st_mix.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![RunningBoardSession {
                id: 302,
                title: "Mixed".into(),
                busy: true,
                approvals: 0,
                cwd: "/repo/app".into(),
                model: None,
                spent: 0.0,
                tasks: vec![
                    RunningBoardTask {
                        id: 10,
                        kind: "pocket.shell".into(),
                        label: "!cargo check".into(),
                        status: "running".into(),
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 10,
                        kind: "pocket.shell".into(),
                        label: "!cargo check".into(),
                        status: "running".into(),
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 11,
                        kind: "pocket.subagent-stall-watch".into(),
                        label: "watching subagents".into(),
                        status: "error".into(),
                        ..RunningBoardTask::default()
                    },
                    RunningBoardTask {
                        id: 12,
                        kind: "pocket.subagent-reporter".into(),
                        label: "healthy reporter".into(),
                        status: "running".into(),
                        ..RunningBoardTask::default()
                    },
                ],
            }],
            schedules: vec![
                json!({
                    "id": "sched-active",
                    "session": 302,
                    "text": "Active check",
                    "next": 1_760_000_600_000u64
                }),
                json!({
                    "id": "sched-paused",
                    "session": 302,
                    "text": "Paused check",
                    "next": 1_760_000_900_000u64,
                    "paused": true
                }),
            ],
        });
        let rt_mix = run_activity(st_mix, (1280.0, 800.0));
        let mix_texts = texts_inside(&rt_mix, "activity-board-running");
        assert!(
            mix_texts
                .iter()
                .any(|t| t == "4 active runs & scheduled jobs"),
            "expected '4 active runs & scheduled jobs', got: {mix_texts:?}"
        );
    }
}
