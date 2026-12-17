use pp_protocol::types::{
    ArtifactOverviewEntry, BackgroundTaskItem, BrowserConsoleEntry, ClientBlock, ClientEntry,
    ConversationId, HookView, MemoryLesson, PiCliSessionItem, RepoWatchView, ScheduleItem,
};
use pp_state::{ActiveModal, AppAction, RoomState, SendMode, format_bytes};
use rune::{
    Color, Cursor, El, Icon, PointerEvent, ScrollSpec, SurfaceFit, SurfacePlace, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{AnsiLog, AnsiLogView, Kit, Markdown, ScrollBar, TextArea, TextInput};
use serde_json::json;

use crate::app_state::{AgyRunViewerState, ArtifactViewerState, DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

// ---------------------------------------------------------------------------
// 1. Memory & Lessons Modal
// ---------------------------------------------------------------------------

pub fn render_memory_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(room) = s.app.active_room() else {
        return col()
            .key("memory-modal-empty")
            .w_full()
            .child(modal_header(&icons::BOOK, "Memory & Lessons", None, k, &t))
            .child(empty_modal_body(
                "No active session",
                "Open a session to view, add, or approve memory lessons.",
                k,
                &t,
            ));
    };

    let cid = room.header.id;
    let mem = room.memory.as_ref();
    let lessons_count = mem.map_or(0, |m| m.lessons.len());
    let pending_all = mem.and_then(|m| m.pending_all).unwrap_or(false);
    let subtitle = format!("{} · {} lessons", room.display_title(), lessons_count);

    let header = modal_header(&icons::BOOK, "Memory & Lessons", Some(&subtitle), k, &t);

    // Add lesson form
    let scope_pill = |scope: &'static str, label: &'static str| -> El {
        let active = s.memory_scope == scope;
        row()
            .key(format!("mem-scope-{scope}"))
            .px(9.0)
            .py(4.0)
            .radius(t.r_pill)
            .fill(if active { t.brand_soft } else { t.card })
            .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.memory_scope = scope.to_string();
            })
            .child(text(label).font(k.ty.small_medium).color(if active {
                t.brand
            } else {
                t.muted
            }))
    };

    let input = TextInput::new(&s.memory_new_edit)
        .placeholder("Add a lesson or preference for Pi to remember…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.memory_new_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_new_memory(st, cid);
        })
        .build(k);

    let add_btn = primary_icon_button("mem-add-btn", &icons::PLUS, 13.5, "Add", k, &t, move |st| {
        submit_new_memory(st, cid);
    });

    let refresh_btn = secondary_icon_button(
        "mem-refresh-btn",
        &icons::RELOAD,
        13.5,
        "Refresh",
        k,
        &t,
        move |st| {
            st.dispatch(AppAction::LoadMemory {
                id: cid,
                pending_all,
            });
        },
    );

    let form = col()
        .key("mem-add-form")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(el().key("mem-input-slot").grow(1.0).min_w(0.0).child(input))
                .child(add_btn),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(text("Scope").font(k.ty.small).color(t.muted))
                .child(scope_pill("project", "Project"))
                .child(scope_pill("everywhere", "Everywhere"))
                .child(scope_pill("session", "Session"))
                .child(el().grow(1.0))
                .child(refresh_btn),
        );

    // Scrollable list of lessons
    let mut list_inner = col().w_full().padding(14.0).gap(8.0);
    match mem {
        None => {
            list_inner = list_inner.child(
                col().w_full().py(32.0).center().child(
                    text("Loading memory lessons…")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        }
        Some(view) if view.lessons.is_empty() => {
            list_inner = list_inner.child(
                col().w_full().py(32.0).center().child(
                    text("No saved lessons yet. Add one above to guide Pi across turns.")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        }
        Some(view) => {
            for (idx, lesson) in view.lessons.iter().enumerate() {
                list_inner = list_inner.child(render_memory_lesson_card(
                    cid,
                    idx,
                    lesson,
                    pending_all,
                    k,
                    &t,
                ));
            }
        }
    }

    let scroll_list = col()
        .key("mem-lessons-scroll")
        .w_full()
        .h(420.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    col()
        .key("memory-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(form)
        .child(scroll_list)
}

fn submit_new_memory(st: &mut DesktopState, cid: ConversationId) {
    let text = st.memory_new_edit.text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let scope = st.memory_scope.clone();
    st.memory_new_edit.clear();
    st.dispatch(AppAction::AddMemory {
        id: cid,
        text,
        scope,
    });
}

fn render_memory_lesson_card(
    cid: ConversationId,
    idx: usize,
    lesson: &MemoryLesson,
    pending_all: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let scope_label = match (lesson.scope.as_str(), lesson.project_name.as_deref()) {
        ("project", Some(proj)) if !proj.is_empty() => format!("project · {proj}"),
        (other, _) if !other.is_empty() => other.to_string(),
        _ => "project".to_string(),
    };
    let (scope_fg, scope_bg) = match lesson.scope.as_str() {
        "everywhere" => (t.spark, t.card_raised),
        "session" => (t.link, t.card_raised),
        _ => (t.brand, t.brand_soft),
    };

    let author_label = if lesson.by_pi {
        Some(("by Pi".to_string(), t.spark))
    } else {
        lesson
            .by_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(|n| (format!("by {}", n.trim()), t.muted))
    };

    let lesson_id_rm = lesson.id.clone();
    let remove_btn = danger_icon_button(
        &format!("mem-rm-{idx}-{}", lesson.id),
        &icons::TRASH,
        13.0,
        "Remove",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::RemoveMemory {
                id: cid,
                lesson_id: lesson_id_rm.clone(),
            });
        },
    );

    let mut top = row().w_full().gap(6.0).items_center().child(badge_pill(
        &scope_label,
        scope_fg,
        scope_bg,
        k,
        t,
    ));

    if let Some((auth_txt, auth_col)) = author_label {
        top = top.child(text(auth_txt).font(k.ty.small).color(auth_col).truncate());
    }

    if lesson.pending {
        top = top.child(badge_pill("Pending", t.warn, t.warn_soft, k, t));
    }

    top = top.child(el().grow(1.0)).child(remove_btn);

    let mut card = col()
        .key(format!("mem-card-{idx}-{}", lesson.id))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(t.card)
        .border(
            1.0,
            if lesson.pending || lesson.proposal.is_some() {
                t.warn.alpha(0.5)
            } else {
                t.hair_strong
            },
        )
        .child(top)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(&lesson.text).font(k.ty.ui).color(t.body).wrap()),
        );

    if lesson.pending || lesson.proposal.is_some() {
        let proposal = lesson.proposal.as_ref();
        let prop_text = proposal.and_then(|p| p.text.clone());
        let prop_forget = proposal.and_then(|p| p.forget);
        let banner_msg = if prop_forget == Some(true) {
            "Proposed removal of this lesson".to_string()
        } else if let Some(ref updated) = prop_text {
            format!("Proposed update: {updated}")
        } else {
            "Pending approval before Pi applies this lesson".to_string()
        };

        let lid_approve = lesson.id.clone();
        let lid_discard = lesson.id.clone();
        let approve_btn = primary_icon_button(
            &format!("mem-approve-{idx}-{}", lesson.id),
            &icons::CHECK,
            12.5,
            "Approve",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::ApproveMemory {
                    id: cid,
                    lesson_id: lid_approve.clone(),
                    text: prop_text.clone(),
                    forget: prop_forget,
                    pending_all,
                });
            },
        );
        let discard_btn = secondary_icon_button(
            &format!("mem-discard-{idx}-{}", lesson.id),
            &icons::CLOSE,
            12.5,
            "Discard",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::DiscardMemory {
                    id: cid,
                    lesson_id: lid_discard.clone(),
                    pending_all,
                });
            },
        );

        let proposal_banner = col()
            .key(format!("mem-prop-{idx}-{}", lesson.id))
            .w_full()
            .min_w(0.0)
            .padding(9.0)
            .gap(8.0)
            .radius(t.r_row)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.4))
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(text(banner_msg).font(k.ty.small).color(t.text).wrap()),
            )
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(approve_btn)
                    .child(discard_btn),
            );
        card = card.child(proposal_banner);
    }

    card
}

// ---------------------------------------------------------------------------
// 2. Schedules Modal
// ---------------------------------------------------------------------------

pub fn render_schedules_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(room) = s.app.active_room() else {
        return col()
            .key("schedules-modal-empty")
            .w_full()
            .child(modal_header(&icons::CLOCK, "Schedules", None, k, &t))
            .child(empty_modal_body(
                "No active session",
                "Open a session to schedule recurring or delayed prompts.",
                k,
                &t,
            ));
    };

    let cid = room.header.id;
    let subtitle = format!("{} · {} active", room.display_title(), room.schedules.len());
    let header = modal_header(&icons::CLOCK, "Schedules", Some(&subtitle), k, &t);

    let when_input = TextInput::new(&s.schedule_when_edit)
        .placeholder("e.g. every weekday at 9am check CI")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.schedule_when_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_new_schedule(st, cid);
        })
        .build(k);

    let compact_toggle = row()
        .key("sched-compact-toggle")
        .px(6.0)
        .py(4.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            st.schedule_compact_before = !st.schedule_compact_before;
        })
        .child(checkbox_box(s.schedule_compact_before, &t))
        .child(
            text("Compact before each run")
                .font(k.ty.small)
                .color(t.body),
        );

    let create_btn = primary_icon_button(
        "sched-create-btn",
        &icons::PLUS,
        13.5,
        "Schedule",
        k,
        &t,
        move |st| {
            submit_new_schedule(st, cid);
        },
    );

    let form = col()
        .key("sched-form")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    el().key("sched-input-slot")
                        .grow(1.0)
                        .min_w(0.0)
                        .child(when_input),
                )
                .child(create_btn),
        )
        .child(row().w_full().items_center().child(compact_toggle));

    let mut list_inner = col().w_full().padding(14.0).gap(8.0);
    if room.schedules.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(32.0).center().child(
                text("No schedules for this session yet.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, sched) in room.schedules.iter().enumerate() {
            list_inner = list_inner.child(render_schedule_row(cid, idx, sched, k, &t));
        }
    }

    let scroll_list = col()
        .key("sched-list-scroll")
        .w_full()
        .h(380.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    col()
        .key("schedules-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(form)
        .child(scroll_list)
}

fn submit_new_schedule(st: &mut DesktopState, cid: ConversationId) {
    let when = st.schedule_when_edit.text.trim().to_string();
    if when.is_empty() {
        return;
    }
    let compact_before = st.schedule_compact_before;
    st.schedule_when_edit.clear();
    st.dispatch(AppAction::CreateSchedule {
        id: cid,
        when,
        compact_before,
    });
}

fn render_schedule_row(
    cid: ConversationId,
    idx: usize,
    item: &ScheduleItem,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_paused = item
        .paused
        .as_ref()
        .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false));

    let sid_pause = item.id.clone();
    let sid_cancel = item.id.clone();

    let pause_btn = secondary_button(
        &format!("sched-pause-{idx}-{}", item.id),
        if is_paused { "Resume" } else { "Pause" },
        k,
        t,
        move |st| {
            st.dispatch(AppAction::PauseSchedule {
                id: cid,
                schedule_id: sid_pause.clone(),
                paused: !is_paused,
            });
        },
    );

    let cancel_btn = danger_icon_button(
        &format!("sched-cancel-{idx}-{}", item.id),
        &icons::TRASH,
        13.0,
        "Cancel",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::CancelSchedule {
                id: cid,
                schedule_id: sid_cancel.clone(),
            });
        },
    );

    let mut badges = row().w_full().gap(6.0).flex_wrap().items_center();
    if is_paused {
        badges = badges.child(badge_pill("Paused", t.warn, t.warn_soft, k, t));
    } else {
        badges = badges.child(badge_pill_icon(
            &icons::CHECK,
            12.0,
            "Active",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    }
    if let Some(ref rep) = item.repeat
        && !rep.is_empty()
    {
        badges = badges.child(badge_pill(rep, t.link, t.card_raised, k, t));
    }
    if !item.zone.is_empty() {
        badges = badges.child(badge_pill(&item.zone, t.muted, t.card_raised, k, t));
    }
    badges = badges.child(badge_pill(
        &format!("{} runs", item.runs),
        t.muted,
        t.card_raised,
        k,
        t,
    ));
    if item.compact_before == Some(true) {
        badges = badges.child(badge_pill("compact", t.brand, t.brand_soft, k, t));
    }

    col()
        .key(format!("sched-card-{idx}-{}", item.id))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_start()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(&item.text).font(k.ty.ui_medium).color(t.text).wrap()),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(pause_btn)
                        .child(cancel_btn),
                ),
        )
        .child(badges)
}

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

// ---------------------------------------------------------------------------
// 4. All Artifacts Modal
// ---------------------------------------------------------------------------

pub fn render_artifacts_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let subtitle = format!("{} artifacts across sessions", s.app.artifacts.len());
    let header = modal_header(&icons::ARTIFACT, "All Artifacts", Some(&subtitle), k, &t);

    let toolbar = row()
        .key("art-toolbar")
        .w_full()
        .px(16.0)
        .py(9.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text("Generated HTML, Markdown, and SVG artifacts")
                .font(k.ty.small)
                .color(t.muted),
        )
        .child(secondary_icon_button(
            "art-refresh-btn",
            &icons::RELOAD,
            13.5,
            "Refresh",
            k,
            &t,
            |st| {
                st.dispatch(AppAction::LoadArtifacts);
            },
        ));

    let mut list_inner = col().w_full().padding(14.0).gap(8.0);
    if s.app.artifacts.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(40.0).center().child(
                text("No artifacts found across sessions yet.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, art) in s.app.artifacts.iter().enumerate() {
            list_inner = list_inner.child(render_artifact_row(idx, art, k, &t));
        }
    }

    let scroll_list = col()
        .key("art-list-scroll")
        .w_full()
        .h(480.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    col()
        .key("artifacts-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(toolbar)
        .child(scroll_list)
}

fn open_artifact_overview_in_viewer(st: &mut DesktopState, art: &ArtifactOverviewEntry) {
    let cid = art.session;
    let ver = art.current.max(1);
    let ver_str = ver.to_string();
    let cache_key = format!("{cid}:{}:{ver_str}", art.id);
    let cached = st.artifact_contents.get(&cache_key).cloned();
    st.artifact_viewer = Some(ArtifactViewerState {
        conv_id: cid,
        artifact_id: art.id.clone(),
        title: if art.title.trim().is_empty() {
            art.id.clone()
        } else {
            art.title.clone()
        },
        artifact_type: art.kind_type.clone(),
        version: ver,
        versions: art.versions.max(ver),
        content: cached.clone(),
        loading: cached.is_none(),
        share_open: false,
        share_hours: Some(24),
        share_follow_newest: true,
    });
    st.send_command(BackendCommand::LoadArtifactContent {
        conv_id: cid,
        artifact_id: art.id.clone(),
        version: ver_str,
    });
    st.send_command(BackendCommand::LoadShares { conv_id: cid });
    st.app.active_modal = None;
    st.open_overlay(Overlay::ArtifactViewer);
}

fn render_artifact_row(idx: usize, art: &ArtifactOverviewEntry, k: &Kit, t: &PocketTokens) -> El {
    let title = if art.title.trim().is_empty() {
        art.id.as_str()
    } else {
        art.title.as_str()
    };
    let kind_label = if art.kind_type.is_empty() {
        "file"
    } else {
        art.kind_type.as_str()
    };
    let (kind_fg, kind_bg) = match kind_label {
        "html" => (t.brand, t.brand_soft),
        "markdown" | "md" => (t.link, t.card_raised),
        "svg" => (t.spark, t.card_raised),
        _ => (t.muted, t.card_raised),
    };

    let sess_id = art.session;
    let sess_label = if art.session_title.trim().is_empty() {
        format!("Session #{sess_id}")
    } else {
        art.session_title.clone()
    };
    let version_size = format!(
        "v{}/{} · {}",
        art.current.max(1),
        art.versions.max(1),
        format_bytes(art.size as f64)
    );

    let art_for_row = art.clone();
    let art_for_view = art.clone();
    let view_btn = row()
        .key(format!("art-view-{idx}-{}", art.id))
        .px(11.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            open_artifact_overview_in_viewer(st, &art_for_view);
        })
        .child(text("View").font(k.ty.small_medium).color(t.brand_ink))
        .child(icons::svg(&icons::ARROW_UP_RIGHT, 13.0, t.brand_ink));

    let open_btn = secondary_icon_button(
        &format!("art-open-{idx}-{}", art.id),
        &icons::CHAT,
        13.0,
        "Session",
        k,
        t,
        move |st| {
            st.app.active_modal = None;
            st.select_session(sess_id);
        },
    );

    let art_id_del = art.id.clone();
    let del_btn = danger_icon_button(
        &format!("art-del-{idx}-{}", art.id),
        &icons::TRASH,
        13.0,
        "Delete",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::DeleteArtifact {
                id: sess_id,
                artifact_id: art_id_del.clone(),
            });
        },
    );

    row()
        .key(format!("art-row-{idx}-{}-{}", art.session, art.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    open_artifact_overview_in_viewer(st, &art_for_row);
                })
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .child(badge_pill(kind_label, kind_fg, kind_bg, k, t))
                        .child(
                            text(title)
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(text(sess_label).font(k.ty.small).color(t.muted).truncate())
                        .child(text("·").font(k.ty.small).color(t.faint))
                        .child(text(version_size).font(k.ty.mono).color(t.faint)),
                ),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(view_btn)
                .child(open_btn)
                .child(del_btn),
        )
}

// ---------------------------------------------------------------------------
// 5. Hooks & Repo Watches Modal
// ---------------------------------------------------------------------------

pub fn render_hooks_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let hooks_resp = s.app.hooks.as_ref();
    let base_url = hooks_resp
        .and_then(|h| h.base.as_deref())
        .filter(|b| !b.is_empty());
    let header = modal_header(
        &icons::WEBHOOK,
        "Hooks & Repo Watches",
        base_url.or(Some("Webhooks and repository triggers")),
        k,
        &t,
    );

    let active_target = s.app.active_session;
    let target_desc = s
        .app
        .active_room()
        .map(|r| format!("Target session: {}", r.display_title()))
        .unwrap_or_else(|| "Open a session to create a new webhook".to_string());

    let name_input = TextInput::new(&s.hook_name_edit)
        .placeholder("Webhook name (e.g. CI failures)")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.hook_name_edit)
        .build(k);

    let instr_input = TextInput::new(&s.hook_instructions_edit)
        .placeholder("Instructions for Pi when triggered…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.hook_instructions_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_new_hook(st);
        })
        .build(k);

    let create_btn = if active_target.is_some() {
        primary_icon_button(
            "hook-create-btn",
            &icons::PLUS,
            13.5,
            "Create Hook",
            k,
            &t,
            |st| {
                submit_new_hook(st);
            },
        )
    } else {
        disabled_button("hook-create-disabled", "Create Hook", k, &t)
    };

    let refresh_btn = secondary_icon_button(
        "hook-refresh-btn",
        &icons::RELOAD,
        13.5,
        "Refresh",
        k,
        &t,
        |st| {
            st.dispatch(AppAction::LoadHooks);
        },
    );

    let form = col()
        .key("hook-create-form")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text(target_desc).font(k.ty.small).color(t.muted).truncate())
                .child(refresh_btn),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(el().key("hook-name-slot").w(180.0).child(name_input))
                .child(
                    el().key("hook-instr-slot")
                        .grow(1.0)
                        .min_w(0.0)
                        .child(instr_input),
                )
                .child(create_btn),
        );

    let mut list_inner = col().w_full().padding(14.0).gap(12.0);
    let hooks_list: &[HookView] = hooks_resp.map_or(&[], |h| h.hooks.as_slice());
    let watches_list: &[RepoWatchView] = hooks_resp.map_or(&[], |h| h.repo_watches.as_slice());

    // Section 1: Webhooks
    let mut hooks_sec = col().w_full().gap(6.0).child(
        text(format!("Webhooks ({})", hooks_list.len()))
            .font(k.ty.small_medium)
            .color(t.muted),
    );
    if hooks_list.is_empty() {
        hooks_sec = hooks_sec.child(
            el().w_full()
                .padding(12.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No webhooks configured yet.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for (idx, hook) in hooks_list.iter().enumerate() {
            hooks_sec = hooks_sec.child(render_hook_row(idx, hook, base_url, k, &t));
        }
    }

    // Section 2: Repo watches
    let mut watches_sec = col().w_full().gap(6.0).child(
        text(format!("Repository Watches ({})", watches_list.len()))
            .font(k.ty.small_medium)
            .color(t.muted),
    );
    if watches_list.is_empty() {
        watches_sec = watches_sec.child(
            el().w_full()
                .padding(12.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No repository watches active.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for (idx, watch) in watches_list.iter().enumerate() {
            watches_sec = watches_sec.child(render_repo_watch_row(idx, watch, k, &t));
        }
    }

    list_inner = list_inner.child(hooks_sec).child(watches_sec);

    let scroll_list = col()
        .key("hooks-list-scroll")
        .w_full()
        .h(420.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    col()
        .key("hooks-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(form)
        .child(scroll_list)
}

fn submit_new_hook(st: &mut DesktopState) {
    let Some(target) = st.app.active_session else {
        return;
    };
    let name = st.hook_name_edit.text.trim().to_string();
    if name.is_empty() {
        return;
    }
    let instructions = st.hook_instructions_edit.text.trim().to_string();
    st.hook_name_edit.clear();
    st.hook_instructions_edit.clear();
    st.dispatch(AppAction::CreateHook {
        target,
        name,
        instructions,
    });
}

fn render_hook_row(
    idx: usize,
    hook: &HookView,
    base_url: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let endpoint = match base_url {
        Some(base) => format!("{}{}", base.trim_end_matches('/'), hook.path),
        None => hook.path.clone(),
    };
    let hid = hook.id.clone();
    let rm_btn = danger_icon_button(
        &format!("hook-rm-{idx}-{}", hook.id),
        &icons::TRASH,
        13.0,
        "Remove",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::RemoveHook(hid.clone()));
        },
    );

    let mut meta = row()
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(badge_pill(
            &format!("{} calls", hook.count),
            t.muted,
            t.card_raised,
            k,
            t,
        ));
    if hook.pip {
        meta = meta.child(badge_pill("PiP", t.spark, t.card_raised, k, t));
    } else if !hook.target_title.is_empty() {
        meta = meta.child(
            row()
                .gap(4.0)
                .items_center()
                .fluid()
                .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.muted))
                .child(
                    text(&hook.target_title)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        );
    }

    row()
        .key(format!("hook-row-{idx}-{}", hook.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(&hook.name)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(text(endpoint).font(k.ty.mono).color(t.link).truncate())
                .child(meta),
        )
        .child(rm_btn)
}

fn render_repo_watch_row(idx: usize, watch: &RepoWatchView, k: &Kit, t: &PocketTokens) -> El {
    let wid = watch.id.clone();
    let rm_btn = danger_icon_button(
        &format!("watch-rm-{idx}-{}", watch.id),
        &icons::TRASH,
        13.0,
        "Remove",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::RemoveRepoWatch(wid.clone()));
        },
    );

    let mut chips = row().w_full().gap(5.0).flex_wrap().items_center();
    if !watch.branch.is_empty() {
        chips = chips.child(badge_pill_icon(
            &icons::BRANCH,
            11.5,
            &watch.branch,
            t.link,
            t.card_raised,
            k,
            t,
        ));
    }
    for ev in &watch.events {
        chips = chips.child(badge_pill(ev, t.brand, t.brand_soft, k, t));
    }
    chips = chips.child(badge_pill(
        &format!("{} runs", watch.count),
        t.muted,
        t.card_raised,
        k,
        t,
    ));
    if watch.errors > 0 {
        chips = chips.child(badge_pill(
            &format!("{} err", watch.errors),
            t.err,
            t.err_soft,
            k,
            t,
        ));
    }

    row()
        .key(format!("watch-row-{idx}-{}", watch.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(&watch.repo)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(chips),
        )
        .child(rm_btn)
}

// ---------------------------------------------------------------------------
// 6. Import Pi CLI Sessions Modal
// ---------------------------------------------------------------------------

pub fn render_pi_sessions_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let subtitle = format!("{} sessions found on disk", s.app.pi_sessions.len());
    let header = modal_header(
        &icons::TERMINAL,
        "Import Pi CLI Session",
        Some(&subtitle),
        k,
        &t,
    );

    let search_input = TextInput::new(&s.pi_sessions_search_edit)
        .placeholder("Search terminal sessions by title or folder…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.pi_sessions_search_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            run_pi_sessions_search(st);
        })
        .build(k);

    let search_btn = primary_icon_button(
        "pi-sess-search-btn",
        &icons::SEARCH,
        13.0,
        "Search",
        k,
        &t,
        |st| {
            run_pi_sessions_search(st);
        },
    );

    let toolbar = row()
        .key("pi-sess-toolbar")
        .w_full()
        .px(16.0)
        .py(11.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().key("pi-sess-search-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(search_input),
        )
        .child(search_btn);

    let mut list_inner = col().w_full().padding(14.0).gap(8.0);
    if s.app.pi_sessions.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(38.0).center().child(
                text("No matching Pi CLI sessions found.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, item) in s.app.pi_sessions.iter().enumerate() {
            list_inner = list_inner.child(render_pi_session_row(idx, item, k, &t));
        }
    }

    let scroll_list = col()
        .key("pi-sess-scroll")
        .w_full()
        .h(440.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    col()
        .key("pi-sessions-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(toolbar)
        .child(scroll_list)
}

fn run_pi_sessions_search(st: &mut DesktopState) {
    let q = st.pi_sessions_search_edit.text.trim().to_string();
    st.dispatch(AppAction::LoadPiSessions((!q.is_empty()).then_some(q)));
}

fn render_pi_session_row(idx: usize, item: &PiCliSessionItem, k: &Kit, t: &PocketTokens) -> El {
    let title = if item.title.trim().is_empty() {
        item.path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&item.path)
    } else {
        item.title.as_str()
    };

    let path_import = item.path.clone();
    let import_btn = primary_icon_button(
        &format!("pi-sess-import-{idx}"),
        &icons::ARROW_UP_RIGHT,
        13.0,
        "Import & Continue",
        k,
        t,
        move |st| {
            st.app.active_modal = None;
            st.dispatch(AppAction::ContinuePiSession(path_import.clone()));
        },
    );

    row()
        .key(format!("pi-sess-row-{idx}"))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            text(&item.cwd)
                                .font(k.ty.mono)
                                .color(t.muted)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(badge_pill(
                            &format!("{} msgs", item.messages),
                            t.link,
                            t.card_raised,
                            k,
                            t,
                        )),
                ),
        )
        .child(import_btn)
}

// ---------------------------------------------------------------------------
// 7. Multiline Session Text Modal (Instructions / CompactCustom / ResetHandoff)
// ---------------------------------------------------------------------------

pub fn render_session_text_modal(s: &DesktopState, kind: ActiveModal, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(cid) = s.app.active_session else {
        return col()
            .key("session-text-modal-empty")
            .w_full()
            .child(modal_header(&icons::SLIDERS, "Session Action", None, k, &t))
            .child(empty_modal_body(
                "No active session",
                "Open a session first to run this action.",
                k,
                &t,
            ));
    };

    let room_title = s
        .app
        .active_room()
        .map(|r| r.display_title().to_string())
        .unwrap_or_else(|| format!("Session #{cid}"));

    let (header_icon, title, subtitle, placeholder, cta_label, area) = match kind {
        ActiveModal::SessionInstructions => {
            let area = TextArea::new(&s.instructions_edit)
                .placeholder(
                    "Persistent instructions appended to Pi's system prompt for this session…",
                )
                .width(None)
                .rows(10)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.instructions_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let text = st.instructions_edit.text.clone();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::SetInstructions { id: cid, text });
                })
                .build(k);
            (
                &icons::EDIT,
                "Session Instructions",
                format!("{room_title} · Saved to session config"),
                "Instructions",
                "Save Instructions",
                area,
            )
        }
        ActiveModal::CompactCustom => {
            let area = TextArea::new(&s.compact_instructions_edit)
                .placeholder("Optional focus instructions (e.g. preserve API contracts, error traces, and TODOs)…")
                .width(None)
                .rows(8)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.compact_instructions_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st.compact_instructions_edit.text.trim().to_string();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::CompactWithInstructions {
                        id: cid,
                        instructions: (!raw.is_empty()).then_some(raw),
                    });
                })
                .build(k);
            (
                &icons::COMPACT,
                "Compact with Instructions",
                format!("{room_title} · Guide what stays in context"),
                "Compaction focus",
                "Compact Context",
                area,
            )
        }
        ActiveModal::ResetHandoff => {
            let area = TextArea::new(&s.reset_handoff_edit)
                .placeholder("Optional handoff note carried into the fresh context window…")
                .width(None)
                .rows(8)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.reset_handoff_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st.reset_handoff_edit.text.trim().to_string();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::ResetWithNote {
                        id: cid,
                        note: (!raw.is_empty()).then_some(raw),
                    });
                })
                .build(k);
            (
                &icons::FORK,
                "New Context with Handoff",
                format!("{room_title} · Start a fresh context window"),
                "Handoff note",
                "Start Fresh Context",
                area,
            )
        }
        _ => {
            return col()
                .key("session-text-modal-fallback")
                .w_full()
                .child(modal_header(&icons::SLIDERS, "Session", None, k, &t));
        }
    };

    let cancel_btn = secondary_button("sess-txt-cancel", "Cancel", k, &t, |st| {
        st.app.active_modal = None;
    });

    let submit_btn = primary_icon_button(
        "sess-txt-submit",
        &icons::CHECK,
        13.0,
        cta_label,
        k,
        &t,
        move |st| match kind {
            ActiveModal::SessionInstructions => {
                let text = st.instructions_edit.text.clone();
                st.app.active_modal = None;
                st.dispatch(AppAction::SetInstructions { id: cid, text });
            }
            ActiveModal::CompactCustom => {
                let raw = st.compact_instructions_edit.text.trim().to_string();
                st.app.active_modal = None;
                st.dispatch(AppAction::CompactWithInstructions {
                    id: cid,
                    instructions: (!raw.is_empty()).then_some(raw),
                });
            }
            ActiveModal::ResetHandoff => {
                let raw = st.reset_handoff_edit.text.trim().to_string();
                st.app.active_modal = None;
                st.dispatch(AppAction::ResetWithNote {
                    id: cid,
                    note: (!raw.is_empty()).then_some(raw),
                });
            }
            _ => {
                st.app.active_modal = None;
            }
        },
    );

    col()
        .key("session-text-modal-card")
        .w_full()
        .min_h(0.0)
        .child(modal_header(header_icon, title, Some(&subtitle), k, &t))
        .child(
            col()
                .w_full()
                .shrink()
                .min_h(0.0)
                .padding(16.0)
                .gap(8.0)
                .child(text(placeholder).font(k.ty.small_medium).color(t.muted))
                .child(area),
        )
        .child(
            row()
                .w_full()
                .px(16.0)
                .py(11.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .fill(t.card)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!(
                        "{} to submit · Esc to cancel",
                        icons::mod_chord("Enter")
                    ))
                    .font(k.ty.small)
                    .color(t.faint),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(cancel_btn)
                        .child(submit_btn),
                ),
        )
}

// ---------------------------------------------------------------------------
// 9. Docked Browser Inspector Panel
// ---------------------------------------------------------------------------

pub fn render_browser_inspector(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let cid = room.header.id;
    let bstate = room.browser.as_ref();

    let can_back = bstate.is_some_and(|b| b.can_go_back);
    let can_fwd = bstate.is_some_and(|b| b.can_go_forward);
    let is_loading = bstate.is_some_and(|b| b.loading);
    let current_preset = bstate.and_then(|b| b.preset.as_deref()).unwrap_or("");

    let nav_btn =
        |key: &str, icon: &'static Icon, icon_size: f32, tooltip: &'static str, enabled: bool, action: &'static str| -> El {
            let mut btn = row()
                .key(key)
                .size(28.0, 28.0)
                .center()
                .radius(7.0)
                .fill(t.card)
                .border(1.0, if enabled { t.hair_strong } else { t.hair })
                .help(tooltip)
                .child(icons::svg(
                    icon,
                    icon_size,
                    if enabled { t.text } else { t.faint },
                ));
            if enabled {
                btn = btn
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.dispatch(AppAction::BrowserAction {
                            id: cid,
                            action: action.to_string(),
                            body: json!({}),
                        });
                    });
            }
            btn
        };

    let nav_row = row()
        .key("browser-nav-row")
        .w_full()
        .gap(5.0)
        .items_center()
        .child(nav_btn(
            "browser-back",
            &icons::ARROW_LEFT,
            14.0,
            "Back",
            can_back,
            "back",
        ))
        .child(nav_btn(
            "browser-fwd",
            &icons::ARROW_RIGHT,
            14.0,
            "Forward",
            can_fwd,
            "forward",
        ))
        .child(nav_btn(
            "browser-reload",
            &icons::RELOAD,
            13.5,
            "Reload",
            true,
            "reload",
        ))
        .child(nav_btn(
            "browser-stop",
            &icons::STOP,
            13.0,
            "Stop",
            is_loading || bstate.is_some_and(|b| b.open),
            "stop",
        ))
        .child(el().grow(1.0))
        .child(secondary_icon_button(
            "browser-sync",
            &icons::RELOAD,
            13.0,
            "Sync",
            k,
            &t,
            move |st| {
                st.dispatch(AppAction::LoadBrowser(cid));
            },
        ));

    let url_input = TextInput::new(&s.browser_url_edit)
        .placeholder(
            bstate
                .map(|b| b.url.as_str())
                .filter(|u| !u.is_empty() && *u != "about:blank")
                .unwrap_or("https://… or localhost:5173"),
        )
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.browser_url_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_browser_url(st, cid);
        })
        .build(k);

    let go_btn = primary_icon_button(
        "browser-go-btn",
        &icons::ARROW_RIGHT,
        13.0,
        "Go",
        k,
        &t,
        move |st| {
            submit_browser_url(st, cid);
        },
    );

    let url_row = row()
        .key("browser-url-row")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(icons::svg(&icons::GLOBE, 14.0, t.muted))
        .child(
            el().key("browser-url-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(url_input),
        )
        .child(go_btn);

    let preset_pill = |id: &'static str, label: &'static str| -> El {
        let active = current_preset.eq_ignore_ascii_case(id);
        row()
            .key(format!("browser-preset-{id}"))
            .px(9.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(if active {
                t.brand_soft
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.5)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.dispatch(AppAction::BrowserAction {
                    id: cid,
                    action: "viewport".to_string(),
                    body: json!({ "viewport": id }),
                });
            })
            .child(text(label).font(k.ty.small_medium).color(if active {
                t.brand
            } else {
                t.muted
            }))
    };

    let presets_row = row()
        .key("browser-presets-row")
        .w_full()
        .gap(8.0)
        .items_center()
        .child(text("Viewport").font(k.ty.small).color(t.muted))
        .child(
            row()
                .padding(2.0)
                .gap(2.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(preset_pill("desktop", "Desktop"))
                .child(preset_pill("tablet", "Tablet"))
                .child(preset_pill("mobile", "Mobile")),
        );

    let mut controls = col()
        .key("browser-controls")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(nav_row)
        .child(url_row)
        .child(presets_row);

    // Detected local dev servers quick-open chips
    if !room.browser_servers.is_empty() {
        let mut srv_chips = row()
            .key("browser-servers-row")
            .w_full()
            .gap(6.0)
            .flex_wrap()
            .items_center()
            .child(text("Local").font(k.ty.small).color(t.muted));

        for (idx, srv) in room.browser_servers.iter().enumerate() {
            let chip_label = if srv.title.trim().is_empty() {
                format!(":{}", srv.port)
            } else {
                format!(":{} · {}", srv.port, srv.title.trim())
            };
            let url_go = srv.url.clone();
            srv_chips = srv_chips.child(
                row()
                    .key(format!("browser-srv-{idx}-{}", srv.port))
                    .fluid()
                    .px(8.0)
                    .py(3.0)
                    .radius(t.r_pill)
                    .fill(t.ok_soft)
                    .border(1.0, t.ok.alpha(0.4))
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.browser_url_edit.replace_text(&url_go);
                        st.dispatch(AppAction::BrowserAction {
                            id: cid,
                            action: "navigate".to_string(),
                            body: json!({ "url": url_go.clone() }),
                        });
                    })
                    .child(text(chip_label).font(k.ty.small_medium).color(t.ok).truncate()),
            );
        }
        controls = controls.child(srv_chips);
    }

    // Status banner
    let browser_error = room.browser_error.as_deref();
    let status_banner = render_browser_status_banner(cid, bstate, browser_error, k, &t);

    // Live interactive JPEG Frame Viewport Stage
    let live_stage = render_browser_live_stage(s, cid, bstate, browser_error, k, &t);

    // Console log entries (bounded scroll)
    let console_header = row()
        .key("browser-console-header")
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .justify_between()
        .border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
        .fill(t.card)
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::TERMINAL, 13.5, t.muted))
                .child(
                    text(format!("Console ({})", room.browser_console.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                ),
        )
        .child(secondary_icon_button(
            "browser-console-clear",
            &icons::TRASH,
            13.0,
            "Clear",
            k,
            &t,
            move |st| {
                st.dispatch(AppAction::BrowserAction {
                    id: cid,
                    action: "clear".to_string(),
                    body: json!({}),
                });
            },
        ));

    let mut console_inner = col().w_full().padding(8.0).gap(5.0);
    if room.browser_console.is_empty() {
        console_inner = console_inner.child(
            col().w_full().py(20.0).center().child(
                text("No console output captured yet.")
                    .font(k.ty.small)
                    .color(t.faint),
            ),
        );
    } else {
        for (idx, entry) in room.browser_console.iter().enumerate() {
            console_inner = console_inner.child(render_console_entry(idx, entry, k, &t));
        }
    }

    let console_scroll = col()
        .key("browser-console-scroll")
        .w_full()
        .grow(1.0)
        .min_h(120.0)
        .scroll(ScrollSpec::default())
        .child(console_inner)
        .scroll_bar(k);

    col()
        .key("browser-inspector")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(controls)
        .child(status_banner)
        .child(live_stage)
        .child(console_header)
        .child(console_scroll)
}

fn map_browser_pointer_to_frame(
    ev: PointerEvent,
    frame_w: u32,
    frame_h: u32,
) -> Option<(i32, i32)> {
    let fw = frame_w.max(1);
    let fh = frame_h.max(1);
    if let Some([sx, sy]) = SurfaceFit::Fit.source_point(
        SurfacePlace::CENTRED,
        [ev.w, ev.h],
        (fw, fh),
        [ev.x, ev.y],
    ) {
        Some((sx.round() as i32, sy.round() as i32))
    } else if ev.w > 0.0 && ev.h > 0.0 {
        let nx = (ev.x / ev.w).clamp(0.0, 1.0);
        let ny = (ev.y / ev.h).clamp(0.0, 1.0);
        Some(((nx * fw as f32).round() as i32, (ny * fh as f32).round() as i32))
    } else {
        None
    }
}

fn render_browser_live_stage(
    s: &DesktopState,
    cid: ConversationId,
    bstate: Option<&pp_protocol::types::BrowserState>,
    browser_error: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let frame_key = format!("browser:{cid}");
    let frame_meta = s.browser_frame_meta.get(&cid).copied();
    let (frame_seq, frame_w, frame_h) = frame_meta.unwrap_or((0, 1280, 800));
    let is_open = bstate.is_some_and(|b| b.open);

    let meta_badge = if let Some((_seq, w, h)) = frame_meta {
        row()
            .px(8.0)
            .py(2.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.ok_soft)
            .border(1.0, t.ok.alpha(0.32))
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.ok))
            .child(text(format!("{w}×{h}")).font(k.ty.mono).color(t.ok))
    } else if is_open {
        badge_pill("Waiting…", t.warn, t.warn_soft, k, t)
    } else {
        badge_pill("1280×800 · Offline", t.muted, t.card_raised, k, t)
    };

    let cx = (frame_w / 2) as i32;
    let cy = (frame_h / 2) as i32;

    let scroll_icon_btn =
        |key: &'static str, icon: &'static Icon, icon_size: f32, help_txt: &'static str, dy: i32| -> El {
            row()
                .key(key)
                .size(28.0, 28.0)
                .center()
                .radius(7.0)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .help(help_txt)
                .on_press(move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::SendBrowserInput {
                        conv_id: cid,
                        events: vec![json!({
                            "type": "wheel",
                            "x": cx,
                            "y": cy,
                            "deltaX": 0,
                            "deltaY": dy
                        })],
                    });
                })
                .child(icons::svg(icon, icon_size, t.text))
        };

    let stage_header = row()
        .key("browser-stage-header")
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
        .fill(t.card)
        .child(icons::svg(&icons::GLOBE, 13.5, t.brand))
        .child(text("Live Viewport").font(k.ty.small_medium).color(t.text))
        .child(meta_badge)
        .child(el().grow(1.0))
        .child(scroll_icon_btn(
            "browser-scroll-up",
            &icons::SEND,
            13.0,
            "Scroll up",
            -360,
        ))
        .child(scroll_icon_btn(
            "browser-scroll-down",
            &icons::CHEVRON_DOWN,
            14.0,
            "Scroll down",
            360,
        ))
        .child(secondary_icon_button(
            "browser-reconnect-stream",
            &icons::RELOAD,
            13.0,
            "Reconnect",
            k,
            t,
            move |st| {
                st.send_command(BackendCommand::StartBrowserFrames { conv_id: cid });
            },
        ));

    let viewport_box = if let Some(img) = s.decoded_images.get(&frame_key) {
        let _ = frame_seq;
        el().key("browser-live-frame")
            .w_full()
            .h(300.0)
            .radius(10.0)
            .fill(t.desk)
            .border(1.0, t.hair_strong)
            .clip_rounded(10.0)
            .pixels_fit(img.pixels(), SurfaceFit::Fit)
            .cursor(Cursor::Pointer)
            .hit()
            .help("Click to interact with live browser page (right-click for context click)")
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                if let Some(ev) = tx.press_point() {
                    let (_, fw, fh) = st
                        .browser_frame_meta
                        .get(&cid)
                        .copied()
                        .unwrap_or((0, 1280, 800));
                    if let Some((x, y)) = map_browser_pointer_to_frame(ev, fw, fh) {
                        st.send_command(BackendCommand::SendBrowserInput {
                            conv_id: cid,
                            events: vec![json!({ "type": "click", "x": x, "y": y })],
                        });
                    }
                }
            })
            .on_secondary_press_local(move |st: &mut DesktopState, ev: PointerEvent, _tx: &mut Tx| {
                let (_, fw, fh) = st
                    .browser_frame_meta
                    .get(&cid)
                    .copied()
                    .unwrap_or((0, 1280, 800));
                if let Some((x, y)) = map_browser_pointer_to_frame(ev, fw, fh) {
                    st.send_command(BackendCommand::SendBrowserInput {
                        conv_id: cid,
                        events: vec![json!({
                            "type": "click",
                            "x": x,
                            "y": y,
                            "button": "right"
                        })],
                    });
                }
            })
    } else {
        col()
            .key("browser-live-placeholder")
            .w_full()
            .h(220.0)
            .padding(16.0)
            .gap(10.0)
            .center()
            .radius(10.0)
            .fill(t.desk)
            .border(1.0, t.hair_strong)
            .child(icons::svg(&icons::GLOBE, 22.0, t.faint))
            .child(
                text(if let Some(err) = browser_error {
                    err
                } else if is_open {
                    "Waiting for live JPEG frame…"
                } else {
                    "Start the server browser to view and click live frames"
                })
                .font(k.ty.small)
                .color(t.muted)
                .wrap()
                .wrap_anywhere(),
            )
            .child(if is_open {
                secondary_icon_button(
                    "browser-retry-stream",
                    &icons::RELOAD,
                    13.0,
                    "Reconnect stream",
                    k,
                    t,
                    move |st| {
                        st.send_command(BackendCommand::StartBrowserFrames { conv_id: cid });
                    },
                )
            } else {
                primary_icon_button(
                    "browser-open-and-stream",
                    &icons::GLOBE,
                    13.5,
                    "Open browser & stream",
                    k,
                    t,
                    move |st| {
                        st.dispatch(AppAction::BrowserAction {
                            id: cid,
                            action: "open".to_string(),
                            body: json!({}),
                        });
                        st.send_command(BackendCommand::StartBrowserFrames { conv_id: cid });
                    },
                )
            })
    };

    // Quick text-type & key forwarding bar
    let type_key = format!("__browser_type:{cid}");
    let fallback_edit = TextEdit::default();
    let edit_ref = s.surface_text_edits.get(&type_key).unwrap_or(&fallback_edit);
    let tk_edit = type_key.clone();
    let tk_sub = type_key.clone();
    let tk_send = type_key;

    let type_input = TextInput::new(edit_ref)
        .placeholder("Type text into focused page element…")
        .width(None)
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits.entry(tk_edit.clone()).or_default()
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            send_browser_text_input(st, cid, &tk_sub);
        })
        .build(k);

    let key_btn = |id: &'static str, label: &'static str, key_name: &'static str| -> El {
        secondary_button(id, label, k, t, move |st| {
            st.send_command(BackendCommand::SendBrowserInput {
                conv_id: cid,
                events: vec![json!({ "type": "key", "key": key_name })],
            });
        })
    };

    let input_bar = row()
        .key("browser-input-bar")
        .w_full()
        .px(10.0)
        .pb(8.0)
        .gap(5.0)
        .items_center()
        .child(
            el().key("browser-type-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(type_input),
        )
        .child(primary_icon_button(
            "browser-type-send",
            &icons::SEND,
            13.0,
            "Type",
            k,
            t,
            move |st| {
                send_browser_text_input(st, cid, &tk_send);
            },
        ))
        .child(key_btn("browser-key-enter", "Enter", "Enter"))
        .child(key_btn("browser-key-tab", "Tab", "Tab"))
        .child(secondary_icon_button(
            "browser-key-bs",
            &icons::ARROW_LEFT,
            12.5,
            "Bksp",
            k,
            t,
            move |st| {
                st.send_command(BackendCommand::SendBrowserInput {
                    conv_id: cid,
                    events: vec![json!({ "type": "key", "key": "Backspace" })],
                });
            },
        ));

    col()
        .key("browser-live-stage")
        .w_full()
        .gap(6.0)
        .child(stage_header)
        .child(col().w_full().px(10.0).child(viewport_box))
        .child(input_bar)
}

fn send_browser_text_input(st: &mut DesktopState, cid: ConversationId, edit_key: &str) {
    let text_val = st
        .surface_text_edits
        .get_mut(edit_key)
        .map(|ed| {
            let v = ed.text.clone();
            ed.clear();
            v
        })
        .unwrap_or_default();
    if text_val.is_empty() {
        return;
    }
    st.send_command(BackendCommand::SendBrowserInput {
        conv_id: cid,
        events: vec![json!({ "type": "text", "text": text_val })],
    });
}

fn submit_browser_url(st: &mut DesktopState, cid: ConversationId) {
    let url = st.browser_url_edit.text.trim().to_string();
    if url.is_empty() {
        return;
    }
    st.dispatch(AppAction::BrowserAction {
        id: cid,
        action: "navigate".to_string(),
        body: json!({ "url": url }),
    });
}

fn render_browser_status_banner(
    cid: ConversationId,
    bstate: Option<&pp_protocol::types::BrowserState>,
    browser_error: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(b) = bstate else {
        if let Some(err) = browser_error {
            return col()
                .key("browser-status-error")
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(
                    text(err)
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere(),
                );
        }
        return row()
            .key("browser-status-unloaded")
            .w_full()
            .padding(10.0)
            .gap(8.0)
            .items_center()
            .justify_between()
            .child(
                text("Browser session not loaded")
                    .font(k.ty.small)
                    .color(t.muted),
            )
            .child(primary_icon_button(
                "browser-open-btn",
                &icons::GLOBE,
                13.5,
                "Open Browser",
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::BrowserAction {
                        id: cid,
                        action: "open".to_string(),
                        body: json!({}),
                    });
                },
            ));
    };

    if !b.available {
        return col()
            .key("browser-status-unavail")
            .w_full()
            .padding(10.0)
            .fill(t.warn_soft)
            .child(
                col().w_full().min_w(0.0).child(
                    text("No server browser available. Install Chromium/Chrome or enable pocket-browser.")
                        .font(k.ty.small)
                        .color(t.warn)
                        .wrap(),
                ),
            );
    }

    let mut banner = col()
        .key("browser-status-banner")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(5.0)
        .fill(t.well);

    let title_str = if b.title.trim().is_empty() {
        if b.open {
            "Untitled page"
        } else {
            "Browser closed"
        }
    } else {
        b.title.as_str()
    };

    let mut head = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            el().size(7.0, 7.0)
                .radius(t.r_pill)
                .fill(if b.open { t.ok } else { t.faint }),
        )
        .child(
            text(title_str)
                .font(k.ty.ui_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if b.loading {
        head = head.child(badge_pill("Loading", t.link, t.card_raised, k, t));
    }
    if b.errors > 0 {
        head = head.child(badge_pill(
            &format!("{} errors", b.errors),
            t.err,
            t.err_soft,
            k,
            t,
        ));
    }

    banner = banner.child(head);

    if !b.url.is_empty() {
        banner = banner.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(&b.url).font(k.ty.mono).color(t.muted).truncate()),
        );
    }

    if let Some(ref prob) = b.problem
        && !prob.trim().is_empty()
    {
        banner = banner.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(prob).font(k.ty.small).color(t.err).wrap()),
        );
    }

    banner
}

fn render_console_entry(idx: usize, entry: &BrowserConsoleEntry, k: &Kit, t: &PocketTokens) -> El {
    let lvl = entry.level.to_ascii_lowercase();
    let (fg, bg) = match lvl.as_str() {
        "error" => (t.err, t.err_soft),
        "warn" | "warning" => (t.warn, t.warn_soft),
        "info" => (t.link, t.card_raised),
        _ => (t.muted, t.card_raised),
    };

    let mut box_el = col()
        .key(format!("browser-con-{idx}-{}", entry.seq))
        .w_full()
        .min_w(0.0)
        .px(8.0)
        .py(6.0)
        .gap(4.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(badge_pill(
                    if entry.level.is_empty() {
                        "log"
                    } else {
                        entry.level.as_str()
                    },
                    fg,
                    bg,
                    k,
                    t,
                ))
                .child(
                    text(entry.source.as_deref().unwrap_or(""))
                        .font(k.ty.small)
                        .color(t.faint)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                ),
        )
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(&entry.text).font(k.ty.mono).color(t.body).wrap()),
        );

    if lvl == "error" {
        box_el = box_el.border(1.0, t.err.alpha(0.35));
    }

    box_el
}

// ---------------------------------------------------------------------------
// 10. Docked PiP Meta-Assistant Inspector Panel
// ---------------------------------------------------------------------------

pub fn render_pip_inspector(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let status = s.app.pip_status.as_ref();
    let pip_id = status.map(|p| p.id);
    let pip_busy =
        status.is_some_and(|p| p.busy) || s.app.pip_room.as_ref().is_some_and(RoomState::is_busy);

    let (dot_color, state_label, state_fg, state_bg) = if pip_busy {
        (t.brand, "Working", t.brand, t.brand_soft)
    } else if pip_id.is_some() {
        (t.ok, "Ready", t.ok, t.ok_soft)
    } else {
        (t.faint, "Offline", t.muted, t.card_raised)
    };

    let mut status_bar = row()
        .key("pip-status-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::PIP, 14.5, dot_color))
        .child(
            text("PiP Meta-Assistant")
                .font(k.ty.ui_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(badge_pill(state_label, state_fg, state_bg, k, &t));

    if let Some(id) = pip_id {
        if pip_busy {
            status_bar = status_bar.child(danger_icon_button(
                "pip-stop-btn",
                &icons::STOP,
                12.5,
                "Stop",
                k,
                &t,
                move |st| {
                    st.dispatch(AppAction::Abort(id));
                },
            ));
        }
    } else {
        status_bar = status_bar.child(secondary_icon_button(
            "pip-start-btn",
            &icons::SPARKLE,
            13.0,
            "Start",
            k,
            &t,
            |st| {
                st.dispatch(AppAction::TogglePip(true));
            },
        ));
    }

    // Conversation feed from `s.app.pip_room` (bounded scroll)
    let mut feed_inner = col().w_full().padding(10.0).gap(10.0);
    if let Some(pip_room) = s.app.pip_room.as_ref() {
        let entries = pip_room.ordered_entries();
        if entries.is_empty() && pip_room.live_blocks.is_empty() {
            feed_inner = feed_inner.child(
                col().w_full().min_w(0.0).py(32.0).center().child(
                    col().w_full().min_w(0.0).child(
                        text("Ask PiP to coordinate sessions, inspect extensions, or answer meta-questions.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .wrap(),
                    ),
                ),
            );
        } else {
            for entry in entries {
                if let Some(item_el) = render_pip_entry(entry, k, &t) {
                    feed_inner = feed_inner.child(item_el);
                }
            }
            for (b_idx, blk) in pip_room.live_blocks.iter().enumerate() {
                if let ClientBlock::Text { text: txt } = blk
                    && !txt.trim().is_empty()
                {
                    let md = Markdown::new(txt)
                        .streaming(true)
                        .key(format!("pip-live-{b_idx}"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    feed_inner = feed_inner.child(
                        col()
                            .key(format!("pip-live-box-{b_idx}"))
                            .w_full()
                            .min_w(0.0)
                            .padding(8.0)
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.brand.alpha(0.35))
                            .child(md),
                    );
                }
            }
        }
    } else {
        feed_inner = feed_inner.child(
            col().w_full().py(36.0).center().gap(8.0).child(
                col().w_full().min_w(0.0).child(
                    text(
                        "PiP is your cross-session meta-assistant. Send a question below to begin.",
                    )
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
                ),
            ),
        );
    }

    let feed_scroll = col()
        .key("pip-feed-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(feed_inner)
        .scroll_bar(k);

    // Bottom composer
    let pip_input = TextInput::new(&s.pip_edit)
        .placeholder("Ask PiP anything…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.pip_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_pip_prompt(st);
        })
        .build(k);

    let ask_btn = primary_icon_button("pip-ask-btn", &icons::SEND, 13.0, "Ask PiP", k, &t, |st| {
        submit_pip_prompt(st);
    });

    let composer = row()
        .key("pip-composer")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            el().key("pip-input-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(pip_input),
        )
        .child(ask_btn);

    col()
        .key("pip-inspector")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(status_bar)
        .child(feed_scroll)
        .child(composer)
}

fn submit_pip_prompt(st: &mut DesktopState) {
    let prompt = st.pip_edit.text.trim().to_string();
    if prompt.is_empty() {
        return;
    }
    if let Some(pip_id) = st.app.pip_status.as_ref().map(|p| p.id) {
        st.pip_edit.clear();
        st.dispatch(AppAction::Submit {
            id: pip_id,
            text: prompt,
            mode: SendMode::Steer,
        });
    } else {
        st.dispatch(AppAction::TogglePip(true));
        st.app.push_notice(
            "info",
            "Starting PiP assistant… try sending again in a moment.",
        );
    }
}

fn render_pip_entry(entry: &ClientEntry, k: &Kit, t: &PocketTokens) -> Option<El> {
    match entry {
        ClientEntry::User { id, text: msg, .. } => Some(
            col()
                .key(format!("pip-u-{id}"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(3.0)
                .radius(t.r_row)
                .fill(t.card_raised)
                .border(1.0, t.hair)
                .child(text("You").font(k.ty.small_medium).color(t.brand))
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(msg).font(k.ty.ui).color(t.text).wrap()),
                ),
        ),
        ClientEntry::Assistant {
            id, blocks, error, ..
        } => {
            let mut card = col()
                .key(format!("pip-a-{id}"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(text("PiP").font(k.ty.small_medium).color(t.spark));

            let mut had_content = false;
            for (idx, blk) in blocks.iter().enumerate() {
                match blk {
                    ClientBlock::Text { text: txt } if !txt.trim().is_empty() => {
                        had_content = true;
                        let md = Markdown::new(txt.trim())
                            .key(format!("pip-md-{id}-{idx}"))
                            .selectable(true)
                            .wrap_anywhere(true)
                            .build(k);
                        card = card.child(md);
                    }
                    ClientBlock::ToolCall { name, .. } => {
                        had_content = true;
                        card = card.child(badge_pill(
                            &format!("tool: {name}"),
                            t.muted,
                            t.card_raised,
                            k,
                            t,
                        ));
                    }
                    _ => {}
                }
            }

            if let Some(err_txt) = error
                && !err_txt.trim().is_empty()
            {
                had_content = true;
                card = card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(err_txt).font(k.ty.small).color(t.err).wrap()),
                );
            }

            had_content.then_some(card)
        }
        ClientEntry::Note { id, text: msg, .. } | ClientEntry::TurnNote { id, text: msg, .. }
            if !msg.trim().is_empty() =>
        {
            Some(
                col()
                    .key(format!("pip-note-{id}"))
                    .w_full()
                    .min_w(0.0)
                    .px(8.0)
                    .py(4.0)
                    .child(text(msg).font(k.ty.small).color(t.muted).wrap()),
            )
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Shared Primitives
// ---------------------------------------------------------------------------

fn modal_header(
    icon: &'static Icon,
    title: &str,
    subtitle: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let icon_badge = el()
        .size(28.0, 28.0)
        .center()
        .radius(8.0)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.28))
        .child(icons::svg(icon, 14.0, t.brand));

    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(k.ty.body_medium).color(t.text));
    if let Some(sub) = subtitle {
        title_col = title_col.child(text(sub).font(k.ty.small).color(t.muted).truncate());
    }

    let close_btn = row()
        .key(format!("modal-close-{title}"))
        .size(28.0, 28.0)
        .center()
        .radius(7.0)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            st.app.active_modal = None;
            st.app.preview_palette_index = None;
        })
        .child(icons::svg(&icons::CLOSE, 14.5, t.muted));

    row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icon_badge)
        .child(title_col)
        .child(close_btn)
}

fn empty_modal_body(title: &str, body: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .padding(28.0)
        .gap(6.0)
        .center()
        .child(text(title).font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(body).font(k.ty.small).color(t.muted).wrap()),
        )
}

fn checkbox_box(checked: bool, t: &PocketTokens) -> El {
    el().size(16.0, 16.0)
        .center()
        .radius(4.0)
        .fill(if checked { t.brand } else { t.well })
        .border(1.0, if checked { t.brand } else { t.hair_strong })
        .child(if checked {
            icons::svg(&icons::CHECK, 12.0, t.brand_ink)
        } else {
            el()
        })
}

fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn badge_pill_icon(
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(icons::svg(icon, icon_size, fg))
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn primary_icon_button(
    key: &str,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .px(11.0)
        .py(6.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.brand_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn secondary_button(
    key: &str,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .px(10.0)
        .py(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn secondary_icon_button(
    key: &str,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .px(10.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn danger_icon_button(
    key: &str,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .px(10.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}

fn disabled_button(key: &str, label: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key(key)
        .px(12.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised.alpha(0.5))
        .border(1.0, t.hair)
        .child(text(label).font(k.ty.small_medium).color(t.faint))
}
