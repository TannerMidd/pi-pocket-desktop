use pp_protocol::types::{
    ConversationId, MemoryLesson,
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

use super::widgets::{modal_header, empty_modal_body, badge_pill, primary_icon_button, secondary_icon_button, danger_icon_button};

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

