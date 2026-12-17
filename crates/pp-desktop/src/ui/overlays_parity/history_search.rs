use std::collections::HashSet;

use rune::{
    Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use crate::ui::overlays::push_modal;

use super::widgets::{overlay_edit_text, truncate_chars, collapse_whitespace, empty_state_box, parity_modal_header};
use super::{KEY_HISTORY_SEARCH, close_parity_overlay};

pub(super) fn push_history_search(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let query = overlay_edit_text(s, KEY_HISTORY_SEARCH, &s.history_search_query);
    let needle = query.trim().to_ascii_lowercase();

    let mut seen: HashSet<&str> = HashSet::new();
    let mut matches: Vec<String> = Vec::new();
    for item in s.app.sent_history.iter().rev() {
        let trimmed = item.trim();
        if trimmed.is_empty() || !seen.insert(trimmed) {
            continue;
        }
        if needle.is_empty() || trimmed.to_ascii_lowercase().contains(&needle) {
            matches.push(item.clone());
            if matches.len() >= 100 {
                break;
            }
        }
    }

    let header = parity_modal_header(
        &icons::HISTORY,
        t.brand,
        "Prompt History",
        Some(&format!(
            "{} matching prompts ({})",
            matches.len(),
            icons::mod_chord("R")
        )),
        t,
    );

    let fallback_edit = TextEdit::new(&s.history_search_query);
    let edit_ref = s
        .surface_text_edits
        .get(KEY_HISTORY_SEARCH)
        .unwrap_or(&fallback_edit);
    let init_q = s.history_search_query.clone();
    let first_match = matches.first().cloned();

    let search_input = TextInput::new(edit_ref)
        .placeholder("Search previously sent prompts…")
        .width(None)
        .autofocus()
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_HISTORY_SEARCH.to_string())
                .or_insert_with(|| TextEdit::new(&init_q))
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(ed) = st.surface_text_edits.get(KEY_HISTORY_SEARCH) {
                st.history_search_query = ed.text.clone();
            }
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(prompt) = first_match.as_ref() {
                st.composer_edit.replace_text(prompt);
                st.app.set_active_draft(prompt.clone());
                close_parity_overlay(st);
            }
        })
        .on_key_preview(|st: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
            if ev.key == Key::Escape {
                close_parity_overlay(st);
                true
            } else {
                false
            }
        })
        .build(k);

    let mut list_inner = col().w_full().padding(10.0).gap(4.0);
    if matches.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No matching prompt history",
            "Prompts you send from the composer are saved here for quick recall.",
            k,
            t,
        ));
    } else {
        for (idx, prompt) in matches.iter().enumerate() {
            let prompt_insert = prompt.clone();
            let preview = truncate_chars(&collapse_whitespace(prompt), 180);
            list_inner = list_inner.child(
                row()
                    .key(format!("hist-row-{idx}"))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.composer_edit.replace_text(&prompt_insert);
                        st.app.set_active_draft(prompt_insert.clone());
                        close_parity_overlay(st);
                    })
                    .child(icons::svg(&icons::HISTORY, 13.5, t.muted))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(text(preview).font(k.ty.small).color(t.body).wrap()),
                    )
                    .child(icons::svg(&icons::ARROW_RIGHT, 13.0, t.faint)),
            );
        }
    }

    let card = col()
        .w_full()
        .child(header)
        .child(
            row()
                .w_full()
                .px(18.0)
                .py(10.0)
                .gap(8.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(icons::svg(&icons::SEARCH, 14.5, t.muted))
                .child(el().grow(1.0).min_w(0.0).child(search_input)),
        )
        .child(
            col()
                .key("history-search-scroll")
                .w_full()
                .h(380.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .scroll_bar(k),
        );

    push_modal(
        overlays,
        "history-search",
        600.0,
        560.0,
        true,
        t,
        card,
        close_parity_overlay,
    );
}

