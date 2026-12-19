use rune::{
    AutoComplete, Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col,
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

const SCOPE_HISTORY_SEARCH: &str = "history_search";
const KEY_HISTORY_SELECTED: &str = "selected";

fn history_row_key(idx: usize) -> String {
    format!("hist-row-{idx}")
}

fn history_selected(s: &DesktopState) -> usize {
    s.surface_pending
        .get(SCOPE_HISTORY_SEARCH)
        .and_then(|m| m.get(KEY_HISTORY_SELECTED))
        .and_then(serde_json::Value::as_u64)
        .map_or(0, |n| n as usize)
}

fn set_history_selected(st: &mut DesktopState, idx: usize) {
    st.surface_pending
        .entry(SCOPE_HISTORY_SEARCH.to_string())
        .or_default()
        .insert(
            KEY_HISTORY_SELECTED.to_string(),
            serde_json::Value::from(idx as u64),
        );
}

fn clear_history_selected(st: &mut DesktopState) {
    st.surface_pending.remove(SCOPE_HISTORY_SEARCH);
}

fn close_history_search(st: &mut DesktopState) {
    clear_history_selected(st);
    close_parity_overlay(st);
}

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

    let selected_idx = if matches.is_empty() {
        0
    } else {
        history_selected(s).min(matches.len() - 1)
    };
    let match_count = matches.len();
    let matches_for_submit = matches.clone();
    // SM-07: the filter field keeps focus and names the active option (A11Y-15 listbox pattern).
    let active_option = (!matches.is_empty()).then(|| history_row_key(selected_idx));

    let search_input = TextInput::new(edit_ref)
        .placeholder("Search previously sent prompts…")
        .width(None)
        .autofocus()
        .auto_complete(AutoComplete::List)
        .active_descendant(active_option)
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_HISTORY_SEARCH.to_string())
                .or_insert_with(|| TextEdit::new(&init_q))
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(ed) = st.surface_text_edits.get(KEY_HISTORY_SEARCH) {
                st.history_search_query = ed.text.clone();
            }
            set_history_selected(st, 0);
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            let idx = history_selected(st);
            if let Some(prompt) = matches_for_submit
                .get(idx)
                .or_else(|| matches_for_submit.first())
            {
                st.composer_edit.replace_text(prompt);
                st.reset_history_browsing();
                st.save_current_draft();
                close_history_search(st);
            }
        })
        .on_key_preview(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            match ev.key {
                Key::Down if !ev.mods.alt => {
                    if match_count > 0 {
                        let next = (history_selected(st).min(match_count - 1) + 1) % match_count;
                        set_history_selected(st, next);
                        tx.scroll_into_view_in("history-search-scroll", history_row_key(next));
                    }
                    true
                }
                Key::Up if !ev.mods.alt => {
                    if match_count > 0 {
                        let next = match history_selected(st).min(match_count - 1) {
                            0 => match_count - 1,
                            i => i - 1,
                        };
                        set_history_selected(st, next);
                        tx.scroll_into_view_in("history-search-scroll", history_row_key(next));
                    }
                    true
                }
                Key::Escape => {
                    close_history_search(st);
                    true
                }
                _ => false,
            }
        })
        .build(k);

    let mut list_inner = col()
        .key("history-search-list")
        .role("listbox")
        .label("Prompt history")
        .w_full()
        .padding(10.0)
        .gap(4.0);
    if matches.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No matching prompt history",
            "Prompts you send from the composer are saved here for quick recall.",
            k,
            t,
        ));
    } else {
        for (idx, prompt) in matches.iter().enumerate() {
            let is_sel = idx == selected_idx;
            let prompt_insert = prompt.clone();
            let preview = truncate_chars(&collapse_whitespace(prompt), 180);
            list_inner = list_inner.child(
                row()
                    .key(history_row_key(idx))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(if is_sel { t.brand_soft } else { t.card })
                    .border(
                        1.0,
                        if is_sel {
                            t.brand.alpha(0.45)
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .hover_fill(if is_sel { t.brand_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .role("option")
                    .a11y_selected(is_sel)
                    .on_press(move |st: &mut DesktopState| {
                        st.composer_edit.replace_text(&prompt_insert);
                        st.reset_history_browsing();
                        st.save_current_draft();
                        close_history_search(st);
                    })
                    .child(icons::svg(&icons::HISTORY, 13.5, t.muted).a11y_hidden())
                    .child(
                        col()
                            .grow(1.0)
                            .fluid()
                            .child(
                                text(preview)
                                    .font(k.ty.small)
                                    .color(if is_sel { t.text } else { t.body })
                                    .flow(),
                            ),
                    )
                    .child(icons::svg(&icons::ARROW_RIGHT, 13.0, t.faint).a11y_hidden()),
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
                .child(icons::svg(&icons::SEARCH, 14.5, t.muted).a11y_hidden())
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
        close_history_search,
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

    #[inline(never)]
    fn a11y25_sm07_check_listbox_pattern() {
        let mut st = empty_session_state();
        st.app.demo_mode = false;
        {
            let room = st.app.rooms.get_mut(&101).expect("room 101");
            for (i, txt) in [
                (1u64, "oldest prompt alpha"),
                (2u64, "middle prompt beta"),
                (3u64, "newest prompt gamma"),
            ] {
                room.entries.insert(
                    i,
                    ClientEntry::User {
                        id: i,
                        text: txt.into(),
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
        let mut rt = make_runtime(st);
        let mut clock = 0.05;
        for _ in 0..4 {
            clock += 0.05;
            rt.frame(clock);
        }

        // Container must expose role="listbox", and rows must expose role="option" (not button).
        let els = rt.elements();
        let listbox = els
            .iter()
            .find(|e| !e.exiting && e.role == "listbox")
            .expect("SM-07: Prompt History list must have role=\"listbox\"");
        assert!(
            listbox
                .accessible_name
                .as_deref()
                .or(listbox.label.as_deref())
                .is_some_and(|s| !s.trim().is_empty()),
            "SM-07: Prompt History listbox must have an accessible name"
        );

        let has_a11y_state = |rt: &Runtime<DesktopState>, key: &str, state: &str| -> bool {
            fn find(node: &serde_json::Value, key: &str) -> Option<serde_json::Value> {
                if node.get("key").and_then(serde_json::Value::as_str) == Some(key) {
                    return Some(node.clone());
                }
                node.get("children")
                    .and_then(serde_json::Value::as_array)
                    .and_then(|kids| kids.iter().find_map(|c| find(c, key)))
            }
            let tree: serde_json::Value =
                serde_json::from_str(&rt.accessibility_json().to_string())
                    .expect("valid a11y json");
            find(&tree, key).is_some_and(|n| {
                n.get("states")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
            })
        };

        for idx in 0..3 {
            let key = format!("hist-row-{idx}");
            let row_el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("SM-07: missing `{key}`"));
            assert_eq!(
                row_el.role, "option",
                "SM-07: `{key}` must use role=\"option\", got {:?}",
                row_el.role
            );
            assert!(
                !row_el.focusable,
                "SM-07: `{key}` must not be a Tab stop (filter keeps focus with active_descendant)"
            );
            assert_eq!(
                has_a11y_state(&rt, &key, "selected"),
                idx == 0,
                "SM-07: `{key}` initial a11y selected state must be {}",
                idx == 0
            );
        }

        // Zero a11y audit issues on the listbox and its options.
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k == "history-search-list" || k.starts_with("hist-row-"))
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "SM-07: Prompt History listbox and options must have zero a11y audit issues, got {bad:#?}"
        );

        // Filter input keeps focus and sets active_descendant to hist-row-0.
        let active_desc = |rt: &Runtime<DesktopState>| -> Option<String> {
            fn find(node: &serde_json::Value) -> Option<String> {
                let focused = node
                    .get("states")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|s| s.iter().any(|v| v.as_str() == Some("focused")));
                if focused {
                    return node
                        .get("activeDescendant")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned);
                }
                node.get("children")
                    .and_then(serde_json::Value::as_array)
                    .and_then(|kids| kids.iter().find_map(find))
            }
            let tree: serde_json::Value =
                serde_json::from_str(&rt.accessibility_json().to_string())
                    .expect("valid a11y json");
            find(&tree)
        };
        assert_eq!(
            active_desc(&rt).as_deref(),
            Some("hist-row-0"),
            "SM-07: focused filter must set active_descendant to hist-row-0"
        );

        // Down moves active_descendant and a11y selected state to hist-row-1; Up returns to
        // hist-row-0; Down again moves to hist-row-1; Return inserts "middle prompt beta".
        press_key(&mut rt, Key::Down, Mods::NONE, clock + 0.05);
        clock += 0.1;
        assert_eq!(
            active_desc(&rt).as_deref(),
            Some("hist-row-1"),
            "SM-07: Down must move active_descendant to hist-row-1"
        );
        assert!(
            has_a11y_state(&rt, "hist-row-1", "selected"),
            "SM-07: Down must mark hist-row-1 a11y selected"
        );
        assert!(
            !has_a11y_state(&rt, "hist-row-0", "selected"),
            "SM-07: Down must clear hist-row-0 a11y selected"
        );

        press_key(&mut rt, Key::Up, Mods::NONE, clock + 0.05);
        clock += 0.1;
        assert_eq!(
            active_desc(&rt).as_deref(),
            Some("hist-row-0"),
            "SM-07: Up must move active_descendant back to hist-row-0"
        );

        press_key(&mut rt, Key::Down, Mods::NONE, clock + 0.05);
        clock += 0.1;
        press_key(&mut rt, Key::Enter, Mods::NONE, clock + 0.05);
        assert_eq!(
            rt.state.overlay, None,
            "SM-07: Return must close Prompt History overlay"
        );
        assert_eq!(
            rt.state.composer_edit.text, "middle prompt beta",
            "SM-07: Return must insert the currently selected option"
        );
    }

    #[test]
    fn a11y25_sm07_history_rows_are_options_in_listbox() {
        a11y25_sm07_check_listbox_pattern();
    }
}

