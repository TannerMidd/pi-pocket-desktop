use std::collections::BTreeMap;

use pp_protocol::types::ConversationId;
use rune::{
    Cursor, El, ScrollSpec, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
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
        k,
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
        .build(k)
        .key("edit-tags-input");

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
        for (idx, tag) in current_tags.iter().enumerate() {
            let tag_rm = tag.clone();
            let ids_rm = target_ids.clone();
            let next_focus = current_tags
                .get(idx + 1)
                .or_else(|| idx.checked_sub(1).and_then(|prev| current_tags.get(prev)))
                .map(|t_next| format!("rm-tag-{t_next}"));
            let rm_label = format!("Take off {tag}");
            let rm_visual = el()
                .key(format!("rm-tag-{tag}"))
                .size(24.0, 24.0)
                .center()
                .radius(t.r_pill)
                .hover_group()
                .help(rm_label.clone())
                .child(
                    el().size(16.0, 16.0)
                        .center()
                        .radius(t.r_pill)
                        .group_fill(t.brand.alpha(0.18))
                        .child(icons::svg(&icons::CLOSE, 10.5, t.brand).a11y_hidden()),
                );
            let rm_btn = headless::Button::new(kit_focus_ring(
                rm_visual.cursor(Cursor::Pointer).hit(),
                k,
            ))
            .label(rm_label)
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                st.send_command(BackendCommand::UpdateSessionTags {
                    ids: ids_rm.clone(),
                    add: Vec::new(),
                    remove: vec![tag_rm.clone()],
                });
                if let Some(ref next_key) = next_focus {
                    tx.focus(next_key.clone(), true);
                } else {
                    tx.focus_in("edit-tags-input", "input", true);
                }
            })
            .build();
            cur_row = cur_row.child(
                row()
                    .key(format!("cur-tag-{tag}"))
                    .fluid()
                    .pl(9.0)
                    .pr(2.0)
                    .py(1.0)
                    .gap(3.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .child(icons::svg(&icons::TAG, 11.0, t.brand).a11y_hidden())
                    .child(text(tag).font(k.ty.small_medium).color(t.brand).truncate())
                    .child(rm_btn),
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
        for (idx, tag) in vocab.iter().enumerate() {
            let tag_add = tag.clone();
            let ids_add = target_ids.clone();
            let next_vocab_focus = vocab
                .get(idx + 1)
                .or_else(|| idx.checked_sub(1).and_then(|prev| vocab.get(prev)))
                .map(|t_next| format!("vocab-tag-{t_next}"));
            let vocab_visual = row()
                .key(format!("vocab-tag-{tag}"))
                .fluid()
                .min_w(24.0)
                .min_h(24.0)
                .px(9.0)
                .py(4.0)
                .gap(4.5)
                .items_center()
                .radius(t.r_pill)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(k.c.hover)
                .child(icons::svg(&icons::PLUS, 11.0, t.muted).a11y_hidden())
                .child(text(tag).font(k.ty.small_medium).color(t.text).truncate());
            let vocab_btn = headless::Button::new(kit_focus_ring(
                vocab_visual.cursor(Cursor::Pointer).hit(),
                k,
            ))
            .label(format!("{tag}, add tag"))
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                st.send_command(BackendCommand::UpdateSessionTags {
                    ids: ids_add.clone(),
                    add: vec![tag_add.clone()],
                    remove: Vec::new(),
                });
                if let Some(ref next_key) = next_vocab_focus {
                    tx.focus(next_key.clone(), true);
                } else {
                    tx.focus_in("edit-tags-input", "input", true);
                }
            })
            .build();
            vocab_row = vocab_row.child(vocab_btn);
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
        k,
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

#[cfg(test)]
mod tests {
    use pp_protocol::types::SessionListItem;
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const TAB_BOUND: usize = 400;

    fn close_color(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline { width, color, .. }
                    if *width > 0.0 && close_color(*color, ring_color)
            )
        })
    }

    fn step(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.05;
            rt.frame(*clock);
        }
    }

    fn send_key(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        rt.key(KeyEvent { key, mods });
        step(rt, clock);
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> Option<usize> {
        for count in 1..=TAB_BOUND {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target) {
                eprintln!("swfix1 sm04 tab_to({target:?}): {count} tabs");
                return Some(count);
            }
        }
        eprintln!(
            "swfix1 sm04 tab_to({target:?}): NOT reached within {TAB_BOUND} tabs (last={:?})",
            rt.presented_focus_key()
        );
        None
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[inline(never)]
    fn build_tags_runtime() -> (
        Runtime<DesktopState>,
        tokio_mpsc::UnboundedReceiver<BackendCommand>,
        Color,
    ) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sessions = vec![
            SessionListItem {
                id: 3,
                title: Some("Pi Pocket Polish Audit & Layout Stress".into()),
                cwd: "/work/shop-web".into(),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 4,
                title: Some("Rune Text Wrapping Investigation".into()),
                cwd: "/work/rune-canvas".into(),
                ..SessionListItem::default()
            },
        ];
        st.app.session_tags.clear();
        st.app.session_tags.insert(
            3,
            vec!["high-priority".into(), "polish".into(), "ui-bug".into()],
        );
        st.app.session_tags.insert(
            4,
            vec!["backend".into(), "layout".into(), "rust".into()],
        );
        st.tag_edit_ids = vec![3];
        st.open_overlay(Overlay::EditTags);
        let ring = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for i in 0..4 {
            rt.frame(i as f64 * 0.1);
        }
        (rt, rx, ring)
    }

    #[inline(never)]
    fn check_sm04_tags_sheet() {
        let (mut rt, mut rx, ring) = build_tags_runtime();
        let mut clock = 1.0;

        assert_no_horizontal_overflow(&rt, "edit-tags-panel", "swfix1 sm04 edit tags");

        let els = rt.elements();
        for tag in ["high-priority", "polish", "ui-bug"] {
            let key = format!("rm-tag-{tag}");
            let btn = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("SM-04: missing `{key}`"));
            assert_eq!(btn.role, "button", "SM-04: `{key}` must have button role");
            assert!(btn.focusable, "SM-04: `{key}` must be a Tab stop");
            let name = btn
                .accessible_name
                .clone()
                .or_else(|| btn.label.clone())
                .unwrap_or_default();
            assert_eq!(
                name,
                format!("Take off {tag}"),
                "SM-04: `{key}` must carry web remove label"
            );
            assert!(
                btn.rect[2] >= 23.9 && btn.rect[3] >= 23.9,
                "SM-04: `{key}` hit area {:?} must be at least 24x24 pt",
                btn.rect
            );
        }

        for tag in ["backend", "layout", "rust"] {
            let key = format!("vocab-tag-{tag}");
            let btn = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("SM-04: missing `{key}`"));
            assert_eq!(btn.role, "button", "SM-04: `{key}` must have button role");
            assert!(btn.focusable, "SM-04: `{key}` must be a Tab stop");
            let name = btn
                .accessible_name
                .clone()
                .or_else(|| btn.label.clone())
                .unwrap_or_default();
            assert_eq!(
                name,
                format!("{tag}, add tag"),
                "SM-04: `{key}` accessible name must start with visible tag text"
            );
            assert!(
                btn.rect[2] >= 23.9 && btn.rect[3] >= 23.9,
                "SM-04: `{key}` hit area {:?} must be at least 24x24 pt",
                btn.rect
            );
        }

        let tag_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref().is_some_and(|k| {
                    k.starts_with("rm-tag-")
                        || k.starts_with("cur-tag-")
                        || k.starts_with("vocab-tag-")
                })
            })
            .collect();
        assert!(
            tag_issues.is_empty(),
            "SM-04: tag remove/vocab controls must have 0 a11y audit issues: {tag_issues:?}"
        );

        // Tab to first remove button, verify focus ring, press Return to remove, verify focus
        // advances to next remove button (and to the tag field once none remain).
        assert!(
            tab_to(&mut rt, "rm-tag-high-priority", &mut clock).is_some(),
            "SM-04: Tab must reach rm-tag-high-priority"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring),
            "SM-04: focused rm-tag-high-priority must paint kit focus ring"
        );

        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::UpdateSessionTags { ids, add, remove }
                    if ids == &[3] && add.is_empty() && remove == &["high-priority".to_string()]
            )),
            "SM-04: Return on rm-tag-high-priority must send UpdateSessionTags remove, got {cmds:?}"
        );
        rt.update(|st, _| {
            if let Some(tags) = st.app.session_tags.get_mut(&3) {
                tags.retain(|t| t != "high-priority");
            }
        });
        step(&mut rt, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("rm-tag-polish"),
            "SM-04: after removing first tag, focus must move to next remove button"
        );

        // Remove second tag -> focus moves to third remove button.
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let _ = drain_cmds(&mut rx);
        rt.update(|st, _| {
            if let Some(tags) = st.app.session_tags.get_mut(&3) {
                tags.retain(|t| t != "polish");
            }
        });
        step(&mut rt, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("rm-tag-ui-bug"),
            "SM-04: after removing second tag, focus must move to remaining remove button"
        );

        // Remove last tag -> focus moves to the tag input field (not top of sheet).
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let _ = drain_cmds(&mut rx);
        rt.update(|st, _| {
            st.app.session_tags.remove(&3);
        });
        step(&mut rt, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("input"),
            "SM-04: after removing last tag, focus must move to the tag field"
        );

        // Tab to a vocabulary tag pill and press Return to add it.
        assert!(
            tab_to(&mut rt, "vocab-tag-backend", &mut clock).is_some(),
            "SM-04: Tab must reach vocab-tag-backend"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring),
            "SM-04: focused vocab-tag-backend must paint kit focus ring"
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let add_cmds = drain_cmds(&mut rx);
        assert!(
            add_cmds.iter().any(|c| matches!(
                c,
                BackendCommand::UpdateSessionTags { ids, add, remove }
                    if ids == &[3] && add == &["backend".to_string()] && remove.is_empty()
            )),
            "SM-04: Return on vocab-tag-backend must send UpdateSessionTags add, got {add_cmds:?}"
        );
    }

    #[test]
    fn swfix1_sm04_tag_remove_and_vocab_are_named_tab_stops() {
        check_sm04_tags_sheet();
    }
}

