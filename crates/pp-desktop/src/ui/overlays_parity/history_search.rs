use rune::{
    Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use crate::ui::overlays::push_modal;

use super::widgets::{overlay_edit_text, truncate_chars, collapse_whitespace, empty_state_box, parity_modal_header};
use super::{KEY_HISTORY_SEARCH, close_parity_overlay};

pub(super) fn push_history_search(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let query = overlay_edit_text(s, KEY_HISTORY_SEARCH, &s.history_search_query);
    let matches = s.search_active_prompt_history(query);

    let prompt_word = if matches.len() == 1 { "prompt" } else { "prompts" };
    let header = parity_modal_header(
        &icons::HISTORY,
        t.brand,
        "Prompt History",
        Some(&format!(
            "{} matching {prompt_word} ({})",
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
                st.reset_history_browsing();
                st.save_current_draft();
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
                        st.reset_history_browsing();
                        st.save_current_draft();
                        close_parity_overlay(st);
                    })
                    .child(icons::svg(&icons::HISTORY, 13.5, t.muted))
                    .child(
                        col()
                            .grow(1.0)
                            .fluid()
                            .child(text(preview).font(k.ty.small).color(t.body).flow()),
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
                .pocket_scroll_bar(k),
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

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientEntry, SessionListItem};
    use pp_state::RoomState;
    use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::ui::render_root;

    fn make_runtime(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, render_root, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.016);
        rt
    }

    fn empty_session_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.user = pp_protocol::types::UserInfo {
            id: "u-alice".into(),
            name: "Alice".into(),
            role: "owner".into(),
            sessions: None,
        };
        st.app.server_url = "http://127.0.0.1:4001".into();
        for (id, title) in [(101u64, "Session A"), (102u64, "Session B")] {
            st.app.sessions.push(SessionListItem {
                id,
                title: Some(title.into()),
                cwd: "/tmp/work".into(),
                updated_at: 1_765_970_000_000,
                ..Default::default()
            });
            let mut room = RoomState::default();
            room.header.id = id;
            room.header.title = title.into();
            room.header.cwd = "/tmp/work".into();
            st.app.rooms.insert(id, room);
        }
        st.select_session(101);
        st
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, t: f64) {
        rt.key(KeyEvent { key, mods });
        rt.frame(t);
    }

    #[test]
    fn b324c_p139_two_sessions_up_recalls_only_own_sends() {
        let mut rt = make_runtime(empty_session_state());

        // Send in session 101.
        rt.update(|s, _| {
            s.composer_edit.replace_text("alpha prompt for A");
            s.submit_composer();
            // Clear demo room echo so recall tests sent history directly.
            if let Some(r) = s.app.rooms.get_mut(&101) {
                r.entries.clear();
                r.order.clear();
            }
        });
        rt.frame(0.032);

        // Switch to session 102: Up must NOT recall session 101's send.
        rt.update(|s, _| {
            s.select_session(102);
            s.composer_edit.focused = true;
        });
        rt.frame(0.048);
        press_key(&mut rt, Key::Up, Mods::NONE, 0.064);
        assert_eq!(
            rt.state.composer_edit.text, "",
            "P-139: Up in session B must not recall session A's sent prompt"
        );

        // Send in session 102, then recall in session 102.
        rt.update(|s, _| {
            s.composer_edit.replace_text("beta prompt for B");
            s.submit_composer();
            if let Some(r) = s.app.rooms.get_mut(&102) {
                r.entries.clear();
                r.order.clear();
            }
            s.composer_edit.focused = true;
        });
        rt.frame(0.080);
        press_key(&mut rt, Key::Up, Mods::NONE, 0.096);
        assert_eq!(rt.state.composer_edit.text, "beta prompt for B");
        // Pressing Up again stays at session 102's oldest send (does not bleed into session 101).
        press_key(&mut rt, Key::Up, Mods::NONE, 0.112);
        assert_eq!(rt.state.composer_edit.text, "beta prompt for B");
        // Down returns to empty draft.
        press_key(&mut rt, Key::Down, Mods::NONE, 0.128);
        assert_eq!(rt.state.composer_edit.text, "");

        // Switch back to session 101: Up recalls only session 101's send.
        rt.update(|s, _| {
            s.select_session(101);
            s.composer_edit.focused = true;
        });
        rt.frame(0.144);
        press_key(&mut rt, Key::Up, Mods::NONE, 0.160);
        assert_eq!(
            rt.state.composer_edit.text, "alpha prompt for A",
            "P-139: Up in session A must recall only session A's prompt"
        );
        press_key(&mut rt, Key::Up, Mods::NONE, 0.176);
        assert_eq!(rt.state.composer_edit.text, "alpha prompt for A");
    }

    #[test]
    fn b324c_p139_l024_ctrl_r_seeds_ten_user_entries_when_history_empty() {
        let mut st = empty_session_state();
        {
            let room = st.app.rooms.get_mut(&101).expect("room 101");
            for i in 1..=10u64 {
                room.entries.insert(
                    i,
                    ClientEntry::User {
                        id: i,
                        text: format!("Seeded user prompt #{i}"),
                        images: 0,
                        from: Some("u-alice".into()),
                        files: None,
                        at: Some(1_765_970_000_000 + i * 1_000),
                        presentation: None,
                    },
                );
                room.order.push(i);
            }
        }
        st.open_overlay(Overlay::HistorySearch);
        let rt = make_runtime(st);

        assert_no_horizontal_overflow(&rt, "history-search", "history search with 10 seeded entries");

        let elements = rt.elements();
        for idx in 0..10 {
            let key = format!("hist-row-{idx}");
            assert!(
                elements.iter().any(|e| e.key.as_deref() == Some(key.as_str())),
                "L-024: expected {key} in Ctrl+R history search for session with 10 user entries"
            );
        }
        assert!(
            !elements
                .iter()
                .any(|e| e.key.as_deref() == Some("hist-row-10")),
            "expected exactly 10 history rows"
        );
        assert!(
            elements.iter().any(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|txt| txt.contains("10 matching prompts"))
            }),
            "expected header to report 10 matching prompts"
        );
        // Newest first: row 0 is #10.
        let row0_idx = elements
            .iter()
            .position(|e| e.key.as_deref() == Some("hist-row-0"))
            .expect("hist-row-0");
        assert!(
            elements.iter().any(|e| {
                e.parent.is_some()
                    && e.text
                        .as_deref()
                        .is_some_and(|txt| txt.contains("Seeded user prompt #10"))
            }),
            "expected newest prompt #10 in list (row0 idx {row0_idx})"
        );
    }

    #[test]
    fn b324c_p139_ctrl_r_search_filters_multi_word_and_inserts() {
        let mut st = empty_session_state();
        {
            let room = st.app.rooms.get_mut(&101).expect("room 101");
            for (i, txt) in [
                (1u64, "refactor database migration runner"),
                (2u64, "fix css layout wrap bug"),
                (3u64, "database index migration check"),
            ] {
                room.entries.insert(
                    i,
                    ClientEntry::User {
                        id: i,
                        text: txt.into(),
                        images: 0,
                        from: Some("u-alice".into()),
                        files: None,
                        at: None,
                        presentation: None,
                    },
                );
                room.order.push(i);
            }
        }
        st.history_search_query = "migration database".into();
        st.surface_text_edits.insert(
            super::KEY_HISTORY_SEARCH.into(),
            TextEdit::new("migration database"),
        );
        st.open_overlay(Overlay::HistorySearch);
        let mut rt = make_runtime(st);

        let elements = rt.elements();
        assert!(elements.iter().any(|e| e.key.as_deref() == Some("hist-row-0")));
        assert!(elements.iter().any(|e| e.key.as_deref() == Some("hist-row-1")));
        assert!(!elements.iter().any(|e| e.key.as_deref() == Some("hist-row-2")));

        // Clicking row 0 inserts the newest match into the composer, updates the scoped draft,
        // and closes the overlay.
        rt.click("hist-row-0");
        rt.frame(0.032);
        assert_eq!(rt.state.overlay, None);
        assert_eq!(
            rt.state.composer_edit.text,
            "database index migration check"
        );
        assert_eq!(
            rt.state.active_draft(),
            "database index migration check"
        );
    }
}

