use std::collections::BTreeMap;

use pp_protocol::types::ConversationId;
use rune::{
    Cursor, El, ScrollSpec, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, checkbox_box, push_modal,
};

use super::widgets::{empty_state_box, parity_modal_header, icon_primary_button, icon_secondary_button};
use super::{KEY_EDIT_TAGS, close_parity_overlay};

// ===========================================================================
// 7. Overlay::EditTags & Overlay::FilterTags (session-tags)
// ===========================================================================

pub(super) fn push_edit_tags(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let target_ids: Vec<ConversationId> = if !s.tag_edit_ids.is_empty() {
        s.tag_edit_ids.clone()
    } else if let Some(cid) = s.app.active_session {
        vec![cid]
    } else {
        Vec::new()
    };

    let subtitle = match target_ids.len() {
        0 => "No session selected".to_string(),
        1 => {
            let id = target_ids[0];
            s.app
                .session_by_id(id)
                .map(|it| it.display_title().to_string())
                .unwrap_or_else(|| format!("Session #{id}"))
        }
        n => format!("{n} sessions selected"),
    };

    let header = parity_modal_header(
        &icons::TAG,
        t.brand,
        "Edit Session Tags",
        Some(&subtitle),
        t,
    );

    let mut current_tags: Vec<String> = Vec::new();
    for id in &target_ids {
        if let Some(tags) = s.app.session_tags.get(id) {
            for tag in tags {
                if !current_tags.contains(tag) {
                    current_tags.push(tag.clone());
                }
            }
        }
    }
    current_tags.sort();

    let mut vocab: Vec<String> = Vec::new();
    for tags in s.app.session_tags.values() {
        for tag in tags {
            if !current_tags.contains(tag) && !vocab.contains(tag) {
                vocab.push(tag.clone());
            }
        }
    }
    vocab.sort();

    let fallback_edit = TextEdit::new(&s.tag_edit_input);
    let edit_ref = s
        .surface_text_edits
        .get(KEY_EDIT_TAGS)
        .unwrap_or(&fallback_edit);
    let init_tag = s.tag_edit_input.clone();
    let ids_submit = target_ids.clone();
    let ids_add_btn = target_ids.clone();

    let input = TextInput::new(edit_ref)
        .placeholder("Type a new tag name…")
        .width(None)
        .autofocus()
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_EDIT_TAGS.to_string())
                .or_insert_with(|| TextEdit::new(&init_tag))
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(ed) = st.surface_text_edits.get(KEY_EDIT_TAGS) {
                st.tag_edit_input = ed.text.clone();
            }
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_add_tag(st, &ids_submit);
        })
        .build(k);

    let mut body = col().w_full().padding(16.0).gap(14.0).child(
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(el().grow(1.0).min_w(0.0).child(input))
            .child(icon_primary_button(&icons::PLUS, "Add", k, t, move |st| {
                submit_add_tag(st, &ids_add_btn);
            })),
    );

    // Current tags with remove icon
    let mut cur_row = row().w_full().gap(6.0).flex_wrap().items_center();
    if current_tags.is_empty() {
        cur_row = cur_row.child(
            text("No tags assigned yet.")
                .font(k.ty.small)
                .color(t.muted),
        );
    } else {
        for tag in &current_tags {
            let tag_rm = tag.clone();
            let ids_rm = target_ids.clone();
            cur_row = cur_row.child(
                row()
                    .key(format!("cur-tag-{tag}"))
                    .fluid()
                    .px(9.0)
                    .py(4.0)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .child(icons::svg(&icons::TAG, 11.0, t.brand))
                    .child(text(tag).font(k.ty.small_medium).color(t.brand).truncate())
                    .child(
                        row()
                            .key(format!("rm-tag-{tag}"))
                            .size(16.0, 16.0)
                            .center()
                            .radius(t.r_pill)
                            .hover_fill(t.brand.alpha(0.18))
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState| {
                                st.send_command(BackendCommand::UpdateSessionTags {
                                    ids: ids_rm.clone(),
                                    add: Vec::new(),
                                    remove: vec![tag_rm.clone()],
                                });
                            })
                            .child(icons::svg(&icons::CLOSE, 10.5, t.brand)),
                    ),
            );
        }
    }
    body = body.child(
        col()
            .w_full()
            .gap(6.0)
            .child(text("CURRENT TAGS").font(k.ty.small_medium).color(t.faint))
            .child(cur_row),
    );

    // Existing vocabulary chips
    if !vocab.is_empty() {
        let mut vocab_row = row().w_full().gap(6.0).flex_wrap().items_center();
        for tag in &vocab {
            let tag_add = tag.clone();
            let ids_add = target_ids.clone();
            vocab_row = vocab_row.child(
                row()
                    .key(format!("vocab-tag-{tag}"))
                    .fluid()
                    .px(9.0)
                    .py(4.0)
                    .gap(4.5)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::UpdateSessionTags {
                            ids: ids_add.clone(),
                            add: vec![tag_add.clone()],
                            remove: Vec::new(),
                        });
                    })
                    .child(icons::svg(&icons::PLUS, 11.0, t.muted))
                    .child(text(tag).font(k.ty.small_medium).color(t.text).truncate()),
            );
        }
        body = body.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text("EXISTING TAGS (CLICK TO ADD)")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
                .child(vocab_row),
        );
    }

    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(icon_primary_button(&icons::CHECK, "Done", k, t, close_parity_overlay));

    let card = col()
        .w_full()
        .child(header)
        .child(
            col()
                .key("edit-tags-scroll")
                .w_full()
                .h(340.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "edit-tags",
        520.0,
        520.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn submit_add_tag(st: &mut DesktopState, ids: &[ConversationId]) {
    if ids.is_empty() {
        return;
    }
    let raw = st
        .surface_text_edits
        .get(KEY_EDIT_TAGS)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_else(|| st.tag_edit_input.trim().to_string());
    if raw.is_empty() {
        return;
    }
    st.tag_edit_input.clear();
    if let Some(ed) = st.surface_text_edits.get_mut(KEY_EDIT_TAGS) {
        ed.clear();
    }
    st.send_command(BackendCommand::UpdateSessionTags {
        ids: ids.to_vec(),
        add: vec![raw],
        remove: Vec::new(),
    });
}

pub(super) fn push_filter_tags(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for tags in s.app.session_tags.values() {
        for tag in tags {
            *counts.entry(tag.clone()).or_insert(0) += 1;
        }
    }
    for active in &s.app.tag_filter {
        counts.entry(active.clone()).or_insert(0);
    }

    let header = parity_modal_header(
        &icons::TAG,
        t.brand,
        "Filter Sessions by Tags",
        Some(&format!("{} active filter(s)", s.app.tag_filter.len())),
        t,
    );

    let mut list_inner = col().w_full().padding(14.0).gap(6.0);
    if counts.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No session tags yet",
            "Use \"Edit Session Tags\" on any session to create shared tags.",
            k,
            t,
        ));
    } else {
        for (tag, count) in counts {
            let active = s.app.tag_filter.contains(&tag);
            let tag_toggle = tag.clone();
            list_inner = list_inner.child(
                row()
                    .key(format!("filter-tag-{tag}"))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(10.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(if active { t.brand_soft } else { t.card })
                    .border(1.0, if active { t.brand.alpha(0.45) } else { t.hair })
                    .hover_fill(if active { t.brand_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        if let Some(pos) = st.app.tag_filter.iter().position(|x| x == &tag_toggle) {
                            st.app.tag_filter.remove(pos);
                        } else {
                            st.app.tag_filter.push(tag_toggle.clone());
                        }
                        st.save_prefs();
                    })
                    .child(checkbox_box(active, k, t))
                    .child(
                        text(&tag)
                            .font(k.ty.ui_medium)
                            .color(if active { t.brand } else { t.text })
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(badge_pill(&count.to_string(), t.muted, t.well, k, t)),
            );
        }
    }

    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_between()
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(icon_secondary_button(&icons::CLOSE, "Clear all", k, t, |st| {
            st.app.tag_filter.clear();
            st.save_prefs();
        }))
        .child(icon_primary_button(&icons::CHECK, "Done", k, t, close_parity_overlay));

    let card = col()
        .w_full()
        .child(header)
        .child(
            col()
                .key("filter-tags-scroll")
                .w_full()
                .h(340.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .pocket_scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "filter-tags",
        480.0,
        520.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

