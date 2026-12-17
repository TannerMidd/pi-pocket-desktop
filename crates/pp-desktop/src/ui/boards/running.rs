use std::collections::HashSet;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{at_work, relative_age};
use pp_state::AppAction;
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::{
    WorkState, action_chip, format_future_delta,
    icon_action_chip, model_badge,
    reference_now_ms, small_pill, strip_markdown_preview, work_state_icon,
};

// ---------------------------------------------------------------------------
// 2B. Running Board
// ---------------------------------------------------------------------------

fn render_lane_header(
    icon: &'static Icon,
    title: &str,
    count: usize,
    accent: Color,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icons::svg(icon, 14.0, accent))
        .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
        .child(small_pill(
            count.to_string(),
            accent,
            accent.alpha(0.14),
            accent.alpha(0.35),
            t,
        ))
}

pub(super) fn render_running_board(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let now_ms = reference_now_ms(s, None);
    let win_hours = s.running_board_window_hours;
    let window_ms = (win_hours as u64).saturating_mul(3_600_000);

    // Header: Title, window selector (24h | 3d | 7d), Refresh, Close
    let mut win_seg = row()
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

    let header = row()
        .key("running-board-header")
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(
                    el().size(30.0, 30.0)
                        .center()
                        .radius(8.0)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(icons::svg(&icons::PULSE, 15.0, t.brand)),
                )
                .child(
                    col()
                        .gap(1.0)
                        .child(
                            text("Running Board")
                                .font(TextStyle::new(14.5, 640.0).lh(18.0))
                                .color(t.text),
                        )
                        .child(
                            text("Live sessions, approvals, background jobs, schedules & recent runs")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                ),
        )
        .child(el().grow(1.0))
        .child(win_seg)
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
    for (&cid, room) in &s.app.rooms {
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
                    .first()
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

    // Lane 3: Background jobs
    struct BgJobRow {
        conv_id: ConversationId,
        task_id: u64,
        session_title: String,
        label: String,
        status: String,
    }
    let mut bg_rows: Vec<BgJobRow> = Vec::new();
    let mut seen_bg: HashSet<(ConversationId, u64)> = HashSet::new();
    if let Some(rb) = &s.app.running_board {
        for rs in &rb.sessions {
            for task in &rs.tasks {
                if seen_bg.insert((rs.id, task.id)) {
                    bg_rows.push(BgJobRow {
                        conv_id: rs.id,
                        task_id: task.id,
                        session_title: if rs.title.trim().is_empty() {
                            format!("Session #{}", rs.id)
                        } else {
                            rs.title.clone()
                        },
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
    for (&cid, room) in &s.app.rooms {
        for task in &room.background {
            let is_running = task.status.eq_ignore_ascii_case("running") || task.queued;
            if is_running && seen_bg.insert((cid, task.task_id)) {
                bg_rows.push(BgJobRow {
                    conv_id: cid,
                    task_id: task.task_id,
                    session_title: room.display_title().to_string(),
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
    let mut seen_sched: HashSet<String> = HashSet::new();
    if let Some(rb) = &s.app.running_board {
        for sv in &rb.schedules {
            let sched_id = sv
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if sched_id.is_empty() || !seen_sched.insert(sched_id.clone()) {
                continue;
            }
            let conv_id = sv
                .get("conversationId")
                .or_else(|| sv.get("session"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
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
    for (&cid, room) in &s.app.rooms {
        for sc in &room.schedules {
            if seen_sched.insert(sc.id.clone()) {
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
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(16.0);

    // Render Waiting for approval lane (if non-empty, place at top for urgency)
    if !approval_rows.is_empty() {
        let mut lane = col()
            .key("running-lane-approvals")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(render_lane_header(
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
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                            .child(
                                text(&ar.session_title)
                                    .font(k.ty.ui_medium)
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(
                                text(format!("{} · {}", ar.tool, ar.subject))
                                    .font(TextStyle::new(11.5, 500.0).mono().lh(15.0))
                                    .color(t.warn)
                                    .truncate(),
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
            &icons::PULSE,
            "Working now",
            working_rows.len(),
            t.brand,
            &t,
            k,
        ));

    if working_rows.is_empty() {
        working_lane = working_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No sessions are actively generating right now.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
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
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                .child(text(&wr.title).font(k.ty.ui_medium).color(t.text).truncate())
                .child(
                    text(meta_parts.join(" · "))
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                );
            if !wr.step.is_empty() {
                info_col = info_col.child(
                    text(strip_markdown_preview(&wr.step))
                        .font(TextStyle::new(11.0, 480.0).mono().lh(14.0))
                        .color(t.faint)
                        .truncate(),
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

    // Render Background Jobs lane
    let mut bg_lane = col()
        .key("running-lane-bg")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(render_lane_header(
            &icons::TERMINAL,
            "Background jobs",
            bg_rows.len(),
            t.link,
            &t,
            k,
        ));

    if bg_rows.is_empty() {
        bg_lane = bg_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No active background commands.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for bg in bg_rows {
            let cid = bg.conv_id;
            let tid = bg.task_id;
            bg_lane = bg_lane.child(
                row()
                    .key(format!("running-bg-{cid}-{tid}"))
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
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| s.switch_to_session(cid))
                            .child(
                                text(strip_markdown_preview(&bg.label))
                                    .font(TextStyle::new(12.0, 520.0).mono().lh(15.0))
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(
                                text(&bg.session_title)
                                    .font(k.ty.small)
                                    .color(t.muted)
                                    .truncate(),
                            ),
                    )
                    .child(small_pill(
                        bg.status,
                        t.link,
                        t.link.alpha(0.14),
                        t.link.alpha(0.35),
                        &t,
                    ))
                    .child(action_chip(
                        format!("running-bg-stop-{cid}-{tid}"),
                        "Stop",
                        t.err,
                        t.err_soft,
                        t.err.alpha(0.40),
                        t.err.alpha(0.22),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.dispatch(AppAction::StopBackground {
                                id: cid,
                                task_id: tid,
                            });
                        },
                    )),
            );
        }
    }
    body = body.child(bg_lane);

    // Render Upcoming Schedules lane
    let mut sched_lane = col()
        .key("running-lane-schedules")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(render_lane_header(
            &icons::CLOCK,
            "Upcoming schedules",
            sched_rows.len(),
            t.spark,
            &t,
            k,
        ));

    if sched_rows.is_empty() {
        sched_lane = sched_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No upcoming scheduled runs.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for sc in sched_rows {
            let cid = sc.conv_id;
            let sid_pause = sc.sched_id.clone();
            let sid_cancel = sc.sched_id.clone();
            let next_paused = !sc.paused;
            let when_txt = if sc.paused {
                "paused".to_string()
            } else {
                format_future_delta(sc.next, now_ms)
            };

            let mut sub_txt = sc.session_title.clone();
            if let Some(rep) = sc.repeat.as_deref().filter(|x| !x.is_empty()) {
                sub_txt.push_str(&format!(" · {rep}"));
            }

            sched_lane = sched_lane.child(
                row()
                    .key(format!("running-sched-{}", sc.sched_id))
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
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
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
                                    .truncate(),
                            )
                            .child(text(sub_txt).font(k.ty.small).color(t.muted).truncate()),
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
                    ))
                    .child(action_chip(
                        format!("running-sched-pause-{}", sc.sched_id),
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
                    .child(action_chip(
                        format!("running-sched-cancel-{}", sc.sched_id),
                        "Cancel",
                        t.err,
                        t.well,
                        t.hair,
                        t.err_soft,
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            if cid != 0 {
                                s.dispatch(AppAction::CancelSchedule {
                                    id: cid,
                                    schedule_id: sid_cancel.clone(),
                                });
                            }
                        },
                    )),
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
            &icons::CHECK,
            &format!("Recent runs ({}h)", win_hours),
            recent_runs.len(),
            t.ok,
            &t,
            k,
        ));

    if recent_runs.is_empty() {
        recent_lane = recent_lane.child(
            el().w_full()
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No runs recorded in this time window.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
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

            let mut r = row()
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
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui)
                        .color(t.text)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(sess.folder_basename())
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                );

            if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
                r = r.child(model_badge(model.to_string(), false, &t));
            }
            if let Some(sp) = sess.spend.filter(|&x| x >= 0.01) {
                r = r.child(
                    text(format!("${sp:.2}"))
                        .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                        .color(t.muted),
                );
            }
            if !age.is_empty() {
                r = r.child(
                    text(age)
                        .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                        .color(t.faint),
                );
            }
            recent_lane = recent_lane.child(r);
        }
    }
    body = body.child(recent_lane);

    col()
        .key("workspace-board-running")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(body.scroll_bar(k))
}

