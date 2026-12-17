use pp_protocol::types::{
    BackgroundTaskItem,
    ConversationId,
};
use pp_state::AppAction;
use rune::{
    El, ScrollSpec, col, row, text,
};
use rune_kit::{AnsiLog, AnsiLogView, Kit, ScrollBar};

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::widgets::{modal_header, empty_modal_body, badge_pill, badge_pill_icon, primary_icon_button, secondary_icon_button, danger_icon_button};

// ---------------------------------------------------------------------------
// 3. Background Jobs Modal
// ---------------------------------------------------------------------------

pub fn render_background_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(room) = s.app.active_room() else {
        return col()
            .key("bg-modal-empty")
            .w_full()
            .child(modal_header(&icons::TERMINAL, "Background Jobs", None, k, &t))
            .child(empty_modal_body(
                "No active session",
                "Open a session to inspect and control background shell jobs.",
                k,
                &t,
            ));
    };

    let cid = room.header.id;
    let running_count = room
        .background
        .iter()
        .filter(|b| b.status.eq_ignore_ascii_case("running") || b.queued)
        .count();
    let subtitle = format!(
        "{} · {} jobs ({running_count} active)",
        room.display_title(),
        room.background.len()
    );
    let header = modal_header(&icons::TERMINAL, "Background Jobs", Some(&subtitle), k, &t);

    let refresh_btn = secondary_icon_button(
        "bg-refresh-btn",
        &icons::RELOAD,
        13.5,
        "Refresh",
        k,
        &t,
        move |st| {
            st.dispatch(AppAction::LoadBackground(cid));
        },
    );

    let toolbar = row()
        .key("bg-toolbar")
        .w_full()
        .px(16.0)
        .py(9.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text(format!("{} background tasks", room.background.len()))
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(refresh_btn);

    // Task list (bounded 200px scroll)
    let mut tasks_inner = col().w_full().padding(12.0).gap(6.0);
    if room.background.is_empty() {
        tasks_inner = tasks_inner.child(
            col().w_full().py(28.0).center().child(
                text("No background tasks in this session.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, task) in room.background.iter().enumerate() {
            let selected = room.selected_bg_task == Some(task.task_id);
            tasks_inner = tasks_inner.child(render_bg_task_row(cid, idx, task, selected, k, &t));
        }
    }

    let task_scroll = col()
        .key("bg-tasks-scroll")
        .w_full()
        .h(200.0)
        .shrink()
        .min_h(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .scroll(ScrollSpec::default())
        .child(tasks_inner)
        .scroll_bar(k);

    // Live ANSI output box (bounded 240px scroll)
    let output_title = match room.selected_bg_task {
        Some(tid) => format!("Output · Task #{tid}"),
        None => "Task Output".to_string(),
    };

    let output_area = if let Some(raw) = room.selected_bg_output.as_deref()
        && !raw.is_empty()
    {
        let log = AnsiLog::parse(raw);
        let ansi_view = AnsiLogView::new(&log)
            .plain()
            .wrap_anywhere(true)
            .internal_scroll(false)
            .pad_x(10.0)
            .pad_y(8.0)
            .build(k);

        col()
            .key("bg-output-scroll")
            .w_full()
            .h(240.0)
            .shrink()
            .min_h(0.0)
            .radius(10.0)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .clip_rounded(10.0)
            .scroll(ScrollSpec::default())
            .child(ansi_view)
            .scroll_bar(k)
    } else {
        col()
            .key("bg-output-empty")
            .w_full()
            .h(240.0)
            .shrink()
            .min_h(0.0)
            .center()
            .radius(10.0)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .child(
                text(if room.selected_bg_task.is_some() {
                    "No output captured yet."
                } else {
                    "Click Output on any task above to inspect live logs."
                })
                .font(k.ty.small)
                .color(t.muted),
            )
    };

    let output_section = col()
        .key("bg-output-section")
        .w_full()
        .shrink()
        .min_h(0.0)
        .padding(12.0)
        .gap(6.0)
        .child(text(output_title).font(k.ty.small_medium).color(t.muted))
        .child(output_area);

    col()
        .key("bg-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(toolbar)
        .child(task_scroll)
        .child(output_section)
}

fn render_bg_task_row(
    cid: ConversationId,
    idx: usize,
    task: &BackgroundTaskItem,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let tid = task.task_id;
    let is_running = task.status.eq_ignore_ascii_case("running")
        || task.queued
        || (task.ended_at.is_none() && task.code.is_none());

    let (st_label, st_fg, st_bg) = if task.queued {
        ("queued", t.warn, t.warn_soft)
    } else if task.status.eq_ignore_ascii_case("running") {
        ("running", t.link, t.card_raised)
    } else if task.code == Some(0) || task.outcome.eq_ignore_ascii_case("ok") {
        ("done", t.ok, t.ok_soft)
    } else if task.code.is_some_and(|c| c != 0)
        || task.status.eq_ignore_ascii_case("failed")
        || task.status.eq_ignore_ascii_case("stopped")
    {
        (task.status.as_str(), t.err, t.err_soft)
    } else if !task.status.is_empty() {
        (task.status.as_str(), t.muted, t.card_raised)
    } else {
        ("idle", t.muted, t.card_raised)
    };

    let output_btn = secondary_icon_button(
        &format!("bg-out-{idx}-{tid}"),
        &icons::TERMINAL,
        13.0,
        "Output",
        k,
        t,
        move |st| {
            if let Some(r) = st.app.rooms.get_mut(&cid) {
                r.selected_bg_task = Some(tid);
            }
            st.dispatch(AppAction::LoadBackgroundOutput {
                id: cid,
                task_id: tid,
            });
        },
    );

    let mut actions = row().gap(6.0).items_center();
    if task.source.as_deref() == Some("antigravity") && !task.id.is_empty() {
        let agy_run_id = task.id.clone();
        let agy_btn = primary_icon_button(
            &format!("bg-agy-{idx}-{tid}"),
            &icons::SPARKLE,
            12.5,
            "AGY TUI",
            k,
            t,
            move |st| {
                st.app.active_modal = None;
                st.agy_run_viewer = Some(AgyRunViewerState {
                    conv_id: cid,
                    run_id: agy_run_id.clone(),
                    steps: None,
                    raw_mode: false,
                    raw_output: None,
                    steer_draft: String::new(),
                });
                st.open_overlay(Overlay::AgyRunView);
                st.send_command(BackendCommand::LoadAgySteps {
                    conv_id: cid,
                    run_id: agy_run_id.clone(),
                    since: 0,
                    r#gen: String::new(),
                    tail: 200,
                });
            },
        );
        actions = actions.child(agy_btn);
    }
    actions = actions.child(output_btn);
    if is_running {
        let stop_btn = danger_icon_button(
            &format!("bg-stop-{idx}-{tid}"),
            &icons::STOP,
            12.5,
            "Stop",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::StopBackground {
                    id: cid,
                    task_id: tid,
                });
            },
        );
        actions = actions.child(stop_btn);
    }

    let status_pill = if st_label == "done" {
        badge_pill_icon(&icons::CHECK, 12.0, st_label, st_fg, st_bg, k, t)
    } else {
        badge_pill(st_label, st_fg, st_bg, k, t)
    };

    let mut badges = row()
        .gap(6.0)
        .items_center()
        .child(status_pill);

    if let Some(code) = task.code {
        let (fg, bg) = if code == 0 {
            (t.ok, t.ok_soft)
        } else {
            (t.err, t.err_soft)
        };
        badges = badges.child(badge_pill(&format!("exit {code}"), fg, bg, k, t));
    }

    row()
        .key(format!("bg-row-{idx}-{}", task.id))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected { t.brand_soft } else { t.card })
        .border(
            1.0,
            if selected {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(if task.command.is_empty() {
                        format!("Task #{tid}")
                    } else {
                        task.command.clone()
                    })
                    .font(k.ty.mono)
                    .color(t.text)
                    .truncate(),
                )
                .child(badges),
        )
        .child(actions)
}

