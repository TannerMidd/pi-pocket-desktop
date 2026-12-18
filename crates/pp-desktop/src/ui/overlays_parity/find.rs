use std::collections::HashSet;

use pp_protocol::types::{
    ClientBlock, ClientEntry,
};
use pp_state::RoomState;
use rune::{
    Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, push_modal,
};

use super::widgets::{overlay_edit_text, truncate_chars, collapse_whitespace, empty_state_box, parity_modal_header_with_actions, icon_secondary_button, kbd_hint};
use super::{KEY_FIND, close_parity_overlay};

// ===========================================================================
// 1. Overlay::Find (Find in Session)
// ===========================================================================

struct FindMatch {
    entry_id: u64,
    role: &'static str,
    snippet: String,
    from_history: bool,
}

pub(super) fn entry_searchable_text(entry: &ClientEntry) -> (&'static str, String) {
    match entry {
        ClientEntry::User { text, .. } => ("User", text.clone()),
        ClientEntry::Assistant { blocks, error, .. } => {
            let mut parts: Vec<String> = Vec::new();
            for blk in blocks {
                match blk {
                    ClientBlock::Text { text } if !text.is_empty() => parts.push(text.clone()),
                    ClientBlock::ToolCall { name, args, .. } => {
                        let mut tool_bits = Vec::new();
                        if !name.is_empty() {
                            tool_bits.push(name.clone());
                        }
                        if let Some(obj) = args.as_object() {
                            for key in ["path", "command", "url", "file", "query", "pattern"] {
                                if let Some(v) = obj.get(key).and_then(Value::as_str)
                                    && !v.is_empty()
                                {
                                    tool_bits.push(format!("{key}={v}"));
                                }
                            }
                        } else if let Some(s) = args.as_str()
                            && !s.is_empty()
                        {
                            tool_bits.push(s.to_string());
                        }
                        if !tool_bits.is_empty() {
                            parts.push(tool_bits.join(" "));
                        }
                    }
                    _ => {}
                }
            }
            if let Some(err) = error
                && !err.is_empty()
            {
                parts.push(err.clone());
            }
            ("Pi", parts.join(" · "))
        }
        ClientEntry::ToolResult { name, text, .. } => {
            if name.is_empty() {
                ("Tool", text.clone())
            } else {
                ("Tool", format!("{name}: {text}"))
            }
        }
        ClientEntry::Shell {
            command, output, ..
        } => {
            if output.is_empty() {
                ("Shell", format!("$ {command}"))
            } else {
                ("Shell", format!("$ {command}\n{output}"))
            }
        }
        ClientEntry::Command {
            command, output, ..
        } => {
            if output.is_empty() {
                ("Cmd", format!("/{command}"))
            } else {
                ("Cmd", format!("/{command}\n{output}"))
            }
        }
        ClientEntry::Note { text, .. } | ClientEntry::TurnNote { text, .. } => {
            ("Note", text.clone())
        }
        ClientEntry::Compaction { summary, .. } => ("Compact", summary.clone()),
        ClientEntry::Reset { text, .. } => ("Reset", text.clone().unwrap_or_default()),
        ClientEntry::FromPi { title, file, .. } => {
            let body = if title.is_empty() {
                file.clone()
            } else if file.is_empty() {
                title.clone()
            } else {
                format!("{title} ({file})")
            };
            ("Pi", body)
        }
        ClientEntry::Other { .. } => ("Entry", String::new()),
    }
}

fn snippet_around(haystack: &str, needle_lower: &str) -> String {
    let flat = collapse_whitespace(haystack);
    if needle_lower.is_empty() {
        return truncate_chars(&flat, 140);
    }
    let lower = flat.to_ascii_lowercase();
    let Some(byte_pos) = lower.find(needle_lower) else {
        return truncate_chars(&flat, 140);
    };
    let char_pos = flat[..byte_pos].chars().count();
    let total_chars = flat.chars().count();
    let start = char_pos.saturating_sub(42);
    let end = (start + 135).min(total_chars);
    let body: String = flat.chars().skip(start).take(end - start).collect();
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if end < total_chars { "…" } else { "" };
    format!("{prefix}{body}{suffix}")
}

fn collect_find_matches(room: &RoomState, query: &str) -> (Vec<FindMatch>, usize) {
    let mut seen: HashSet<u64> = HashSet::new();
    let mut all: Vec<(&ClientEntry, bool)> = Vec::new();

    for &eid in room.order.iter().rev() {
        if seen.insert(eid)
            && let Some(entry) = room.entries.get(&eid)
        {
            all.push((entry, false));
        }
    }
    let mut extra_entries: Vec<&ClientEntry> = room
        .entries
        .values()
        .filter(|e| !seen.contains(&e.id()))
        .collect();
    extra_entries.sort_by_key(|a| std::cmp::Reverse(a.id()));
    for entry in extra_entries {
        if seen.insert(entry.id()) {
            all.push((entry, false));
        }
    }

    let mut hist: Vec<&ClientEntry> = room.history_entries.iter().collect();
    hist.sort_by_key(|a| std::cmp::Reverse(a.id()));
    for entry in hist {
        if seen.insert(entry.id()) {
            all.push((entry, true));
        }
    }

    let searchable_total = all.len();
    let needle = query.trim().to_ascii_lowercase();
    let mut matches = Vec::new();

    for (entry, from_history) in all {
        let (role, body) = entry_searchable_text(entry);
        if body.trim().is_empty() {
            continue;
        }
        if needle.is_empty() || body.to_ascii_lowercase().contains(&needle) {
            matches.push(FindMatch {
                entry_id: entry.id(),
                role,
                snippet: snippet_around(&body, &needle),
                from_history,
            });
            if matches.len() >= 100 {
                break;
            }
        }
    }

    (matches, searchable_total)
}

pub(super) fn push_find(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let active_id = s.app.active_session;
    let query = overlay_edit_text(s, KEY_FIND, &s.find_query).to_string();

    let (matches, searchable_total) = room
        .map(|r| collect_find_matches(r, &query))
        .unwrap_or_else(|| (Vec::new(), 0));
    let match_count = matches.len();
    let selected_idx = if match_count == 0 {
        0
    } else {
        s.find_selected_idx.min(match_count - 1)
    };

    let subtitle = if room.is_none() {
        "Open a session to search messages".to_string()
    } else if query.trim().is_empty() {
        format!("{searchable_total} entries searchable · newest first")
    } else {
        format!(
            "{match_count}{} matches across {searchable_total} entries",
            if match_count >= 100 { "+" } else { "" }
        )
    };

    let load_earlier_btn = if let Some(cid) = active_id {
        let label = if s.find_loading_history {
            "Loading earlier…"
        } else {
            "Load earlier"
        };
        Some(icon_secondary_button(
            &icons::HISTORY,
            label,
            k,
            t,
            move |st: &mut DesktopState| {
                let (anchor, first_id, hist_before) = st
                    .app
                    .rooms
                    .get(&cid)
                    .map(|r| {
                        let first = r.order.first().copied().unwrap_or(0);
                        let hb = r.history_next_before.or_else(|| {
                            r.history_entries.iter().map(ClientEntry::id).min()
                        });
                        (pp_state::earlier_anchor(r), first, hb)
                    })
                    .unwrap_or((None, 0, None));
                if let Some(before) = anchor {
                    st.find_loading_history = true;
                    st.send_command(BackendCommand::LoadEarlierContext {
                        id: cid,
                        before,
                        rows: Some(200),
                    });
                }
                st.send_command(BackendCommand::LoadEarlierHistory {
                    id: cid,
                    before: hist_before.or((first_id > 1).then_some(first_id)),
                    around: None,
                    until: None,
                });
            },
        ))
    } else {
        None
    };

    let header = parity_modal_header_with_actions(
        &icons::SEARCH,
        t.brand,
        "Find in Session",
        Some(&subtitle),
        load_earlier_btn.into_iter().collect(),
        t,
    );

    let fallback_edit = TextEdit::new(&s.find_query);
    let edit_ref = s
        .surface_text_edits
        .get(KEY_FIND)
        .unwrap_or(&fallback_edit);
    let init_query = s.find_query.clone();

    let match_ids: Vec<u64> = matches.iter().map(|m| m.entry_id).collect();
    let match_ids_submit = match_ids.clone();

    let search_input = TextInput::new(edit_ref)
        .placeholder("Search user messages, assistant text, tool paths/commands, shell, notes…")
        .width(None)
        .autofocus()
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_FIND.to_string())
                .or_insert_with(|| TextEdit::new(&init_query))
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(ed) = st.surface_text_edits.get(KEY_FIND) {
                st.find_query = ed.text.clone();
            }
            st.find_selected_idx = 0;
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(&eid) = match_ids_submit.get(st.find_selected_idx)
                .or_else(|| match_ids_submit.first())
            {
                st.highlighted_entry_id = Some(eid);
                st.scroll_to_entry_id = Some(eid);
                close_parity_overlay(st);
            }
        })
        .on_key_preview(move |st: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
            let len = match_ids.len();
            match ev.key {
                Key::Down => {
                    if len > 0 {
                        st.find_selected_idx = (st.find_selected_idx + 1) % len;
                    }
                    true
                }
                Key::Up => {
                    if len > 0 {
                        st.find_selected_idx = if st.find_selected_idx == 0 {
                            len - 1
                        } else {
                            st.find_selected_idx - 1
                        };
                    }
                    true
                }
                Key::Escape => {
                    close_parity_overlay(st);
                    true
                }
                _ => false,
            }
        })
        .build(k);

    let search_bar = row()
        .w_full()
        .px(18.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::SEARCH, 14.5, t.muted))
        .child(el().grow(1.0).min_w(0.0).child(search_input));

    let mut list_inner = col().w_full().padding(10.0).gap(4.0);
    if room.is_none() {
        list_inner = list_inner.child(empty_state_box(
            "No active session",
            "Open a session first to search its transcript.",
            k,
            t,
        ));
    } else if matches.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No matching entries",
            "Try another keyword or click \"Load earlier history\" above.",
            k,
            t,
        ));
    } else {
        for (idx, m) in matches.iter().enumerate() {
            let is_sel = idx == selected_idx;
            let eid = m.entry_id;
            let (role_fg, role_bg) = match m.role {
                "User" => (t.brand, t.brand_soft),
                "Pi" => (t.spark, t.card),
                "Shell" | "Cmd" => (t.ok, t.ok_soft),
                "Compact" => (t.warn, t.warn_soft),
                _ => (t.muted, t.card),
            };
            list_inner = list_inner.child(
                row()
                    .key(format!("find-row-{idx}-{eid}"))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(10.0)
                    .items_start()
                    .radius(t.r_row)
                    .fill(if is_sel { t.brand_soft } else { Color::TRANSPARENT })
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
                    .on_press(move |st: &mut DesktopState| {
                        st.highlighted_entry_id = Some(eid);
                        st.scroll_to_entry_id = Some(eid);
                        close_parity_overlay(st);
                    })
                    .child(badge_pill(m.role, role_fg, role_bg, k, t))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                row()
                                    .w_full()
                                    .gap(6.0)
                                    .items_center()
                                    .child(
                                        text(format!("#{eid}"))
                                            .font(k.ty.mono)
                                            .color(if is_sel { t.brand } else { t.faint }),
                                    )
                                    .child(if m.from_history {
                                        badge_pill("History", t.link, t.card, k, t)
                                    } else {
                                        el()
                                    }),
                            )
                            .child(
                                text(&m.snippet)
                                    .font(k.ty.small)
                                    .color(if is_sel { t.text } else { t.body })
                                    .wrap(),
                            ),
                    ),
            );
        }
    }

    let results = col()
        .key("find-results-scroll")
        .w_full()
        .h(380.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    let footer = row()
        .w_full()
        .px(18.0)
        .py(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(kbd_hint("Up / Down", "navigate", k, t))
                .child(kbd_hint("Enter", "jump", k, t))
                .child(kbd_hint("Esc", "close", k, t)),
        )
        .child(
            text(format!("{match_count} shown"))
                .font(k.ty.small)
                .color(t.faint),
        );

    let card = col()
        .w_full()
        .child(header)
        .child(search_bar)
        .child(results)
        .child(footer);

    push_modal(
        overlays,
        "find-in-session",
        640.0,
        590.0,
        true,
        t,
        card,
        close_parity_overlay,
    );
}

