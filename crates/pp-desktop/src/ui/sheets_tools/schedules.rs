use pp_protocol::types::{
    ConversationId, ScheduleItem,
};
use pp_state::AppAction;
use rune::{
    Cursor, El, ScrollSpec, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{modal_header, empty_modal_body, checkbox_box, badge_pill, badge_pill_icon, primary_icon_button, secondary_button, danger_icon_button};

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

