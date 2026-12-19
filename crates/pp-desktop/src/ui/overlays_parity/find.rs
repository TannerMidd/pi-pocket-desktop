use std::collections::HashSet;

use pp_protocol::types::{ClientBlock, ClientEntry, PinItem};
use pp_state::RoomState;
use rune::{
    AutoComplete, Color, Cursor, El, Icon, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row,
    text,
};
use rune_kit::{Kit, TextInput};
use serde_json::Value;

use crate::app_state::{DesktopState, FIND_FULL_READS_LIMIT};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::overlays::{badge_pill, push_modal};

use super::widgets::{
    collapse_whitespace, empty_state_box, kbd_hint, overlay_edit_text,
    parity_modal_header_with_actions, truncate_chars,
};
use super::{KEY_FIND, close_parity_overlay};

// ===========================================================================
// 1. Overlay::Find (Find in Session)
// ===========================================================================

pub(crate) struct FindMatch {
    pub(crate) entry_id: u64,
    pub(crate) role: &'static str,
    pub(crate) snippet: String,
    pub(crate) from_history: bool,
}

fn close_find_overlay(st: &mut DesktopState) {
    st.stop_find_search();
    st.find.pinned_view = false;
    close_parity_overlay(st);
}

fn find_row_key(entry_id: u64) -> String {
    format!("find-row-{entry_id}")
}

/// Scrolls the Find results so the active option shows (AY-15).
fn reveal_find_row(tx: &mut Tx, entry_id: u64) {
    tx.scroll_into_view_in("find-results-scroll", find_row_key(entry_id));
}

fn role_colors(role: &str, t: &PocketTokens) -> (Color, Color) {
    match role {
        "User" => (t.brand, t.brand_soft),
        "Pi" => (t.spark, t.card),
        "Shell" | "Cmd" => (t.ok, t.ok_soft),
        "Compact" => (t.warn, t.warn_soft),
        _ => (t.muted, t.card),
    }
}

#[allow(clippy::too_many_arguments)]
fn find_header_button(
    key: &str,
    icon: &'static Icon,
    label: &str,
    a11y_label: &str,
    danger: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (fg, icon_fg, bg, border, hover) = if danger {
        (t.err, t.err, t.err_soft, t.err.alpha(0.45), t.err.alpha(0.22))
    } else {
        (t.text, t.muted, t.card, t.hair_strong, t.card_raised)
    };
    row()
        .key(key)
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .hit()
        .focusable(true)
        .role("button")
        .label(a11y_label)
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, icon_fg))
        .child(text(label).font(k.ty.small_medium).color(fg))
}

pub(super) fn entry_searchable_text(entry: &ClientEntry) -> (&'static str, String) {
    match entry {
        ClientEntry::User {
            text, presentation, ..
        } => {
            if let Some(pres) = presentation {
                let mut parts: Vec<&str> = Vec::new();
                if !pres.label.is_empty() {
                    parts.push(pres.label.as_str());
                }
                if let Some(summary) = pres.summary.as_deref()
                    && !summary.is_empty()
                {
                    parts.push(summary);
                }
                if !text.is_empty() {
                    parts.push(text.as_str());
                }
                ("User", parts.join("\n"))
            } else {
                ("User", text.clone())
            }
        }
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

pub(crate) fn collect_find_matches(room: &RoomState, query: &str) -> (Vec<FindMatch>, usize) {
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

fn find_note_banner(key: &str, message: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key(key)
        .w_full()
        .px(18.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text(message).font(k.ty.small).color(t.muted).flow())
}

/// Resolves a pin's `by` user ID against the people list, current user, room presence, and
/// session participants, falling back to `"someone"` so a raw user ID is never shown (SG-03).
fn resolve_pin_author<'a>(s: &'a DesktopState, room: &'a RoomState, by: Option<&str>) -> &'a str {
    let Some(id) = by.map(str::trim).filter(|b| !b.is_empty()) else {
        return "someone";
    };
    s.app
        .users
        .iter()
        .find(|u| u.id == id)
        .map(|u| u.name.trim())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            (!s.app.user.id.is_empty() && s.app.user.id == id)
                .then(|| s.app.user.name.trim())
                .filter(|n| !n.is_empty())
        })
        .or_else(|| {
            room.presence
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.trim())
                .filter(|n| !n.is_empty())
        })
        .or_else(|| {
            s.app
                .sessions
                .iter()
                .find(|sess| sess.id == room.header.id)
                .and_then(|sess| sess.people.as_deref())
                .and_then(|people| people.iter().find(|p| p.id == id))
                .map(|p| p.name.trim())
                .filter(|n| !n.is_empty())
        })
        .unwrap_or("someone")
}

fn render_pin_row(
    s: &DesktopState,
    pin: &PinItem,
    idx: usize,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let by_text = Some(format!(
        "Pinned by {}",
        resolve_pin_author(s, room, pin.by.as_deref())
    ));

    if let Some(eid) = pin.entry_id {
        let entry = room
            .entries
            .get(&eid)
            .or_else(|| room.history_entries.iter().find(|e| e.id() == eid));
        let (role, snippet) = entry
            .map(|e| {
                let (role, body) = entry_searchable_text(e);
                let clean = truncate_chars(&collapse_whitespace(&body), 160);
                let excerpt = if clean.is_empty() {
                    format!("Entry #{eid}")
                } else {
                    clean
                };
                (role, excerpt)
            })
            .unwrap_or_else(|| ("Entry", format!("Entry #{eid}")));
        let (role_fg, role_bg) = role_colors(role, t);

        let mut meta = row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(
                text(format!("#{eid}"))
                    .key(format!("find-pin-id-{eid}"))
                    .font(k.ty.mono)
                    .color(t.faint),
            );
        if let Some(by) = by_text {
            meta = meta.child(
                text(by)
                    .key(format!("find-pin-by-{eid}"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate()
                    .fluid(),
            );
        }

        return row()
            .key(format!("find-pin-entry-{eid}"))
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(10.0)
            .items_start()
            .radius(t.r_row)
            .fill(t.card)
            .border(1.0, t.hair)
            .hover_fill(k.c.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .focusable(true)
            .role("button")
            .label(format!("Jump to pinned entry #{eid}"))
            .on_press(move |st: &mut DesktopState| {
                st.highlighted_entry_id = Some(eid);
                st.scroll_to_entry_id = Some(eid);
                close_find_overlay(st);
            })
            .child(badge_pill(role, role_fg, role_bg, k, t))
            .child(
                col()
                    .grow(1.0)
                    .fluid()
                    .gap(2.0)
                    .child(meta)
                    .child(text(snippet).font(k.ty.small).color(t.body).flow()),
            );
    }

    let chat_id = pin.chat_id.as_deref().unwrap_or("");
    let excerpt = room
        .chat
        .iter()
        .find(|m| m.id == chat_id)
        .map(|m| truncate_chars(&collapse_whitespace(&m.text), 160))
        .unwrap_or_else(|| {
            if chat_id.is_empty() {
                "Pinned item".to_string()
            } else {
                format!("Chat {chat_id}")
            }
        });
    let row_key = if chat_id.is_empty() {
        format!("find-pin-item-{idx}")
    } else {
        format!("find-pin-chat-{chat_id}")
    };

    let mut meta = row().w_full().gap(6.0).items_center();
    if let Some(by) = by_text {
        meta = meta.child(
            text(by)
                .key(format!("{row_key}-by"))
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
                .fluid(),
        );
    }

    row()
        .key(row_key)
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_start()
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(badge_pill("Chat", t.muted, t.well, k, t))
        .child(
            col()
                .grow(1.0)
                .fluid()
                .gap(2.0)
                .child(meta)
                .child(text(excerpt).font(k.ty.small).color(t.body).flow()),
        )
}

fn push_find_pinned(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) {
    let pins = room.map(|r| r.pins.as_slice()).unwrap_or(&[]);
    let pin_count = pins.len();
    let subtitle = if pin_count == 0 {
        "No pinned messages in this session".to_string()
    } else if pin_count == 1 {
        "1 pinned message in this session".to_string()
    } else {
        format!("{pin_count} pinned messages in this session")
    };

    let back_btn = find_header_button(
        "find-back-btn",
        &icons::BACK,
        "Back",
        "Back to Find",
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.find.pinned_view = false;
        },
    );

    let header = parity_modal_header_with_actions(
        &icons::PIN,
        t.brand,
        "Pinned messages",
        Some(&subtitle),
        vec![back_btn],
        t,
    );

    let mut list_inner = col()
        .key("find-pinned-list")
        .w_full()
        .padding(10.0)
        .gap(6.0);
    if let Some(r) = room
        && !pins.is_empty()
    {
        for (idx, pin) in pins.iter().enumerate() {
            list_inner = list_inner.child(render_pin_row(s, pin, idx, r, k, t));
        }
    } else {
        list_inner = list_inner.child(
            el().key("find-pinned-empty").w_full().child(empty_state_box(
                "No pinned messages",
                "Pin a message in this session to jump back to it from Find.",
                k,
                t,
            )),
        );
    }

    let results = col()
        .key("find-pinned-scroll")
        .w_full()
        .h(430.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    let footer = row()
        .key("find-footer")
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
                .child(kbd_hint("Esc", "close", k, t)),
        )
        .child(
            text(format!("{pin_count} pinned"))
                .font(k.ty.small)
                .color(t.faint),
        );

    let card = col()
        .key("find-card-pinned")
        .w_full()
        .child(el().key("find-header").w_full().child(header))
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
        close_find_overlay,
    );
}

pub(super) fn push_find(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    if s.find.pinned_view {
        push_find_pinned(overlays, s, room, k, t);
        return;
    }

    let active_id = s.app.active_session;
    let query = overlay_edit_text(s, KEY_FIND, &s.find_query).to_string();
    let searching = s.find_is_searching();
    let has_unloaded = active_id.is_some_and(|cid| s.find_has_unloaded_pages(cid));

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
    } else if searching {
        if query.trim().is_empty() {
            format!("Searching… · {searchable_total} entries loaded")
        } else {
            format!(
                "Searching… · {match_count}{} matches across {searchable_total} entries",
                if match_count >= 100 { "+" } else { "" }
            )
        }
    } else if query.trim().is_empty() {
        format!("{searchable_total} entries searchable · newest first")
    } else {
        format!(
            "{match_count}{} matches across {searchable_total} entries",
            if match_count >= 100 { "+" } else { "" }
        )
    };

    let mut header_actions: Vec<El> = Vec::new();
    if room.is_some_and(|r| !r.pins.is_empty()) {
        header_actions.push(find_header_button(
            "find-pinned-btn",
            &icons::PIN,
            "Pinned",
            "Pinned messages",
            false,
            k,
            t,
            |st: &mut DesktopState| {
                if let Some(ed) = st.surface_text_edits.get(KEY_FIND) {
                    st.find_query = ed.text.clone();
                }
                st.find.pinned_view = true;
            },
        ));
    }
    if searching {
        header_actions.push(find_header_button(
            "find-stop-btn",
            &icons::STOP,
            "Stop",
            "Stop searching",
            true,
            k,
            t,
            |st: &mut DesktopState| {
                st.stop_find_search();
            },
        ));
    } else if active_id.is_some() && has_unloaded {
        header_actions.push(find_header_button(
            "find-resume-btn",
            &icons::HISTORY,
            "Load earlier",
            "Load earlier",
            false,
            k,
            t,
            |st: &mut DesktopState| {
                st.resume_find_search();
            },
        ));
    }

    let header = parity_modal_header_with_actions(
        &icons::SEARCH,
        t.brand,
        "Find in Session",
        Some(&subtitle),
        header_actions,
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
    // AY-15: the field keeps the focus and names the active option (web `aria-activedescendant`).
    let active_option = match_ids.get(selected_idx).map(|eid| find_row_key(*eid));

    let search_input = TextInput::new(edit_ref)
        .placeholder("Search user messages, assistant text, tool paths/commands, shell, notes…")
        .width(None)
        .autofocus()
        .auto_complete(AutoComplete::List)
        .active_descendant(active_option)
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_FIND.to_string())
                .or_insert_with(|| TextEdit::new(&init_query))
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            let next = st
                .surface_text_edits
                .get(KEY_FIND)
                .map(|ed| ed.text.clone())
                .unwrap_or_default();
            st.set_find_query(next);
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(&eid) = match_ids_submit
                .get(st.find_selected_idx)
                .or_else(|| match_ids_submit.first())
            {
                st.highlighted_entry_id = Some(eid);
                st.scroll_to_entry_id = Some(eid);
                close_find_overlay(st);
            }
        })
        .on_key_preview(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            let len = match_ids.len();
            match ev.key {
                Key::Down => {
                    if len > 0 {
                        st.find_selected_idx = (st.find_selected_idx.min(len - 1) + 1) % len;
                        reveal_find_row(tx, match_ids[st.find_selected_idx]);
                    }
                    true
                }
                Key::Up => {
                    if len > 0 {
                        st.find_selected_idx = match st.find_selected_idx.min(len - 1) {
                            0 => len - 1,
                            i => i - 1,
                        };
                        reveal_find_row(tx, match_ids[st.find_selected_idx]);
                    }
                    true
                }
                Key::Escape => {
                    close_find_overlay(st);
                    true
                }
                _ => false,
            }
        })
        .build(k);

    let search_bar = row()
        .key("find-search-bar")
        .w_full()
        .px(18.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::SEARCH, 14.5, t.muted))
        .child(el().grow(1.0).min_w(0.0).child(search_input));

    let mut list_inner = col()
        .key("find-results-list")
        .role("listbox")
        .label("Matches in this session")
        .w_full()
        .padding(10.0)
        .gap(4.0);
    if room.is_none() {
        list_inner = list_inner.child(
            el().key("find-empty-no-room").w_full().child(empty_state_box(
                "No active session",
                "Open a session first to search its transcript.",
                k,
                t,
            )),
        );
    } else if matches.is_empty() && searching {
        list_inner = list_inner.child(
            el().key("find-empty-searching").w_full().child(empty_state_box(
                "Searching…",
                "Loading earlier pages of this session.",
                k,
                t,
            )),
        );
    } else if matches.is_empty() {
        list_inner = list_inner.child(
            el().key("find-empty-none").w_full().child(empty_state_box(
                "No matching entries",
                "Try part of a word, a file path, or a command.",
                k,
                t,
            )),
        );
    } else {
        for (idx, m) in matches.iter().enumerate() {
            let is_sel = idx == selected_idx;
            let eid = m.entry_id;
            let (role_fg, role_bg) = role_colors(m.role, t);
            let mut meta_row = row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(
                    text(format!("#{eid}"))
                        .key(format!("find-id-{eid}"))
                        .font(k.ty.mono)
                        .color(if is_sel { t.brand } else { t.faint }),
                );
            if m.from_history {
                meta_row = meta_row.child(
                    el().key(format!("find-hist-{eid}"))
                        .child(badge_pill("History", t.link, t.card, k, t)),
                );
            }
            list_inner = list_inner.child(
                row()
                    .key(find_row_key(eid))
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
                    .role("option")
                    .a11y_selected(is_sel)
                    .on_press(move |st: &mut DesktopState| {
                        st.highlighted_entry_id = Some(eid);
                        st.scroll_to_entry_id = Some(eid);
                        close_find_overlay(st);
                    })
                    .child(badge_pill(m.role, role_fg, role_bg, k, t))
                    .child(
                        col()
                            .grow(1.0)
                            .fluid()
                            .gap(2.0)
                            .child(meta_row)
                            .child(
                                text(&m.snippet)
                                    .font(k.ty.small)
                                    .color(if is_sel { t.text } else { t.body })
                                    .flow(),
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
        .pocket_scroll_bar(k);

    let footer = row()
        .key("find-footer")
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

    let mut card = col()
        .key("find-card-search")
        .w_full()
        .child(el().key("find-header").w_full().child(header))
        .child(search_bar);

    if searching {
        card = card.child(find_note_banner(
            "find-note-searching",
            "Searching earlier history too…",
            k,
            t,
        ));
    } else if s.find.stopped && has_unloaded {
        card = card.child(find_note_banner(
            "find-note-stopped",
            "Search stopped early. Click Load earlier to search older entries.",
            k,
            t,
        ));
    } else if s.find.history_capped {
        let count = room.map(|r| r.history_entries.len()).unwrap_or(0);
        card = card.child(find_note_banner(
            "find-note-capped",
            &format!("Searched only the latest {count} earlier entries."),
            k,
            t,
        ));
    }

    if s.find.cut_entries_total > FIND_FULL_READS_LIMIT {
        card = card.child(find_note_banner(
            "find-note-clipped",
            &format!("Only the latest {FIND_FULL_READS_LIMIT} long inputs were searched in full."),
            k,
            t,
        ));
    }

    if match_count >= 100 {
        card = card.child(find_note_banner(
            "find-note-limit",
            "The newest 100 matches are listed.",
            k,
            t,
        ));
    }

    card = card.child(results).child(footer);

    push_modal(
        overlays,
        "find-in-session",
        640.0,
        590.0,
        true,
        t,
        card,
        close_find_overlay,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClientEntry, EntryPresentation, HistoryPageResponse, PinItem, ServerEvent,
    };
    use pp_state::RoomState;
    use rune::{Env, Runtime};
    use serde_json::Value;
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    use super::collect_find_matches;

    fn user_entry(id: u64, text: &str) -> ClientEntry {
        ClientEntry::User {
            id,
            text: text.to_string(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: None,
        }
    }

    fn cut_user_entry(id: u64, text: &str, clipped: u64) -> ClientEntry {
        ClientEntry::User {
            id,
            text: text.to_string(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: Some(EntryPresentation {
                entry_kind: "x.test.brief".into(),
                label: "Brief".into(),
                summary: Some("Clipped brief".into()),
                clipped: Some(clipped),
                prefixed: false,
            }),
        }
    }

    fn history_page(
        entries: Vec<ClientEntry>,
        before: Option<u64>,
        has_more: bool,
    ) -> HistoryPageResponse {
        let next_before = entries.first().map(ClientEntry::id);
        let mut page = HistoryPageResponse {
            entries,
            has_more,
            next_before,
            extra: Default::default(),
        };
        pp_state::tag_history_page(&mut page, before, None);
        page
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn a11y_has_button(node: &Value, key_suffix: &str, name_contains: &str) -> bool {
        if let Some(arr) = node.as_array() {
            return arr
                .iter()
                .any(|item| a11y_has_button(item, key_suffix, name_contains));
        }
        let role_is_button = ["k", "o", "role"]
            .iter()
            .filter_map(|k| node.get(*k).and_then(Value::as_str))
            .any(|r| r.eq_ignore_ascii_case("button"));
        let path_matches = node
            .get("p")
            .and_then(Value::as_str)
            .is_some_and(|p| p.ends_with(key_suffix));
        let name_matches = ["t", "name", "label", "title", "text"]
            .iter()
            .filter_map(|k| node.get(*k).and_then(Value::as_str))
            .any(|v| v.contains(name_contains));
        if role_is_button && path_matches && name_matches {
            return true;
        }
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            return children
                .iter()
                .any(|child| a11y_has_button(child, key_suffix, name_contains));
        }
        false
    }

    #[test]
    fn b220d_p029_query_loads_earlier_history_until_done() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        let mut room = RoomState::default();
        room.header.id = 42;
        room.order = vec![10, 11];
        room.entries.insert(
            10,
            ClientEntry::Compaction {
                id: 10,
                summary: "Compacted earlier turns".into(),
            },
        );
        room.entries.insert(11, user_entry(11, "latest message"));
        room.history_has_more = true;
        room.history_next_before = Some(10);
        st.app.rooms.insert(42, room);
        st.app.active_session = Some(42);

        st.set_find_query("ancient-secret");

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadEarlierHistory {
                    id: 42,
                    before: Some(10),
                    ..
                }
            )),
            "expected first LoadEarlierHistory before 10, got {cmds:?}"
        );
        assert!(st.find_is_searching());

        st.apply_backend_event(BackendEvent::Server(ServerEvent::HistoryLoaded {
            conversation_id: 42,
            page: history_page(
                (5..=9).map(|id| user_entry(id, &format!("mid {id}"))).collect(),
                Some(10),
                true,
            ),
        }));

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadEarlierHistory {
                    id: 42,
                    before: Some(5),
                    ..
                }
            )),
            "expected second LoadEarlierHistory before 5 while has_more=true, got {cmds:?}"
        );
        assert!(st.find_is_searching());

        st.apply_backend_event(BackendEvent::Server(ServerEvent::HistoryLoaded {
            conversation_id: 42,
            page: history_page(
                vec![
                    user_entry(1, "earliest"),
                    user_entry(2, "found the ancient-secret here"),
                    user_entry(3, "turn 3"),
                    user_entry(4, "turn 4"),
                ],
                Some(5),
                false,
            ),
        }));

        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadEarlierHistory { .. })),
            "must stop sending LoadEarlierHistory once has_more=false, got {cmds:?}"
        );
        assert!(!st.find_is_searching());

        let room = st.app.rooms.get(&42).expect("room 42");
        let (matches, _) = collect_find_matches(room, "ancient-secret");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].entry_id, 2);
        assert!(matches[0].from_history);
    }

    #[test]
    fn b220d_p029_context_then_precompaction_history_pages() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        let mut room = RoomState::default();
        room.header.id = 42;
        room.order = (10..=15).collect();
        for id in 13..=15 {
            room.entries.insert(id, user_entry(id, &format!("tail {id}")));
        }
        st.app.rooms.insert(42, room);
        st.app.active_session = Some(42);

        st.open_find("precompact");

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadEarlierContext {
                    id: 42,
                    before: 13,
                    ..
                }
            )),
            "expected LoadEarlierContext before 13, got {cmds:?}"
        );

        st.apply_backend_event(BackendEvent::ContextPageLoaded {
            conv_id: 42,
            before: 13,
            entries: vec![
                ClientEntry::Compaction {
                    id: 10,
                    summary: "Summary".into(),
                },
                user_entry(11, "ctx 11"),
                user_entry(12, "ctx 12"),
            ],
        });

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadEarlierHistory {
                    id: 42,
                    before: Some(10),
                    ..
                }
            )),
            "after reaching Compaction at order[0], must send LoadEarlierHistory before 10, got {cmds:?}"
        );

        st.apply_backend_event(BackendEvent::Server(ServerEvent::HistoryLoaded {
            conversation_id: 42,
            page: history_page(vec![user_entry(5, "precompact hit")], Some(10), false),
        }));

        assert!(!st.find_is_searching());
        let room = st.app.rooms.get(&42).expect("room 42");
        let (matches, _) = collect_find_matches(room, "precompact");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].entry_id, 5);
    }

    #[test]
    fn b220d_p029_stop_halts_further_paging() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        let mut room = RoomState::default();
        room.header.id = 42;
        room.order = vec![10, 11];
        room.entries.insert(10, user_entry(10, "turn 10"));
        room.entries.insert(11, user_entry(11, "turn 11"));
        room.history_has_more = true;
        room.history_next_before = Some(10);
        st.app.rooms.insert(42, room);
        st.app.active_session = Some(42);

        st.open_find("needle");
        assert!(!drain_cmds(&mut rx).is_empty());
        assert!(st.find_is_searching());

        st.stop_find_search();
        assert!(!st.find_is_searching());

        st.apply_backend_event(BackendEvent::Server(ServerEvent::HistoryLoaded {
            conversation_id: 42,
            page: history_page(vec![user_entry(5, "turn 5")], Some(10), true),
        }));

        assert!(
            drain_cmds(&mut rx).is_empty(),
            "after Stop, arriving pages must not queue further loads"
        );
        assert!(!st.find_is_searching());
    }

    #[test]
    fn b220d_p029_cut_entry_matches_after_full_text_arrives() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        let mut room = RoomState::default();
        room.header.id = 42;
        room.order = vec![20, 21];
        room.entries
            .insert(20, cut_user_entry(20, "Short start…", 5000));
        room.entries.insert(
            21,
            ClientEntry::Shell {
                id: 21,
                command: "cargo test".into(),
                output: "start of log…".into(),
                status: "done".into(),
                code: Some(0),
                by: None,
                name: None,
                context: Some(true),
                task_id: None,
                truncated: Some(true),
            },
        );
        st.app.rooms.insert(42, room);
        st.app.active_session = Some(42);

        st.open_find("hidden-token");

        let cmds = drain_cmds(&mut rx);
        let full_ids: Vec<u64> = cmds
            .iter()
            .filter_map(|c| match c {
                BackendCommand::LoadFullEntry { id: 42, entry_id } => Some(*entry_id),
                _ => None,
            })
            .collect();
        assert!(
            full_ids.contains(&20) && full_ids.contains(&21),
            "expected LoadFullEntry for cut entries 20 and 21, got {full_ids:?}"
        );

        // Typing again must not re-fetch cut entries already requested.
        st.set_find_query("hidden-token-2");
        let again = drain_cmds(&mut rx);
        assert!(
            !again
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadFullEntry { .. })),
            "cut entries must only be fetched once, got {again:?}"
        );

        let room = st.app.rooms.get(&42).expect("room 42");
        let (before_matches, _) = collect_find_matches(room, "hidden-token");
        assert!(before_matches.is_empty());

        st.apply_backend_event(BackendEvent::FullEntryLoaded {
            conv_id: 42,
            entry: ClientEntry::User {
                id: 20,
                text: "Short start... hidden-token in middle ...end".into(),
                images: 0,
                from: None,
                files: None,
                at: None,
                presentation: Some(EntryPresentation {
                    entry_kind: "x.test.brief".into(),
                    label: "Brief".into(),
                    summary: Some("Clipped brief".into()),
                    clipped: None,
                    prefixed: false,
                }),
            },
        });

        let room = st.app.rooms.get(&42).expect("room 42");
        let (after_matches, _) = collect_find_matches(room, "hidden-token");
        assert_eq!(after_matches.len(), 1);
        assert_eq!(after_matches[0].entry_id, 20);
    }

    #[test]
    fn b220d_p030_pinned_button_has_button_role_and_opens_pinned_list() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries
            .insert(901, user_entry(901, "Pinned architecture decision"));
        room.entries
            .insert(902, user_entry(902, "migration guide details"));
        room.order.push(901);
        room.order.push(902);
        room.pins = vec![PinItem {
            entry_id: Some(901),
            chat_id: None,
            by: Some("Ada-with-a-very-long-name-that-must-truncate-cleanly-without-overflow".into()),
            at: None,
        }];
        st.open_find("migration");

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        let a11y: Value = serde_json::from_str(&rt.a11y_json()).expect("valid a11y json");
        assert!(
            a11y_has_button(&a11y, "/find-pinned-btn", "Pinned"),
            "Pinned button must expose button role in a11y tree: {a11y}"
        );
        assert_no_horizontal_overflow(&rt, "find-in-session", "Find search modal");

        rt.click("find-pinned-btn");
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("find-pin-entry-901")),
            "pressing Pinned must show the pinned entry list"
        );
        assert!(
            rt.elements().iter().any(|e| {
                !e.exiting
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("Pinned architecture decision"))
            }),
            "pinned entry text must be rendered"
        );
        assert_no_horizontal_overflow(&rt, "find-in-session", "Find pinned modal");

        rt.click("find-back-btn");
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }

        assert_eq!(
            rt.state.find_query, "migration",
            "Back must keep the Find query"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("find-row-902")),
            "Back must return to the Find match list for the saved query"
        );
    }

    #[test]
    fn b220d_p029_result_rows_keyed_by_entry_id() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries
            .insert(801, user_entry(801, "unique-key-check alpha"));
        room.entries
            .insert(802, user_entry(802, "unique-key-check beta"));
        room.order.push(801);
        room.order.push(802);
        st.open_find("unique-key-check");

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("find-row-801")),
            "match row must be keyed by entry id (find-row-801)"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("find-row-802")),
            "match row must be keyed by entry id (find-row-802)"
        );
    }

    #[test]
    fn b220d_p029_searching_state_and_stop_button_in_ui() {
        let (tx, _rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.history_has_more = true;
        room.history_next_before = room.order.first().copied();
        st.open_find("nonexistent-word");

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains("Searching…"))),
            "Searching… state must render while loading earlier history"
        );
        let a11y: Value = serde_json::from_str(&rt.a11y_json()).expect("valid a11y json");
        assert!(
            a11y_has_button(&a11y, "/find-stop-btn", "Stop"),
            "Stop button must expose button role in a11y tree: {a11y}"
        );
        assert_no_horizontal_overflow(&rt, "find-in-session", "Find searching modal");

        rt.click("find-stop-btn");
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(!rt.state.find_is_searching());
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("find-resume-btn")),
            "after Stop with unloaded history, Load earlier resume button must render"
        );
        assert_no_horizontal_overflow(&rt, "find-in-session", "Find stopped modal");
    }

    #[test]
    fn t61_sg03_find_pinned_resolves_known_person_and_falls_back_to_someone() {
        use pp_protocol::types::{ChatMessage, PersonSummary, PresencePerson};

        let make_state = || {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.user.id = "self-owner-uuid".into();
            st.app.user.name = "SelfOwner".into();
            st.app.users = vec![
                PersonSummary {
                    id: "59375fba-5492-427a-ae05-74485a1c4b86".into(),
                    name: "Owner".into(),
                    role: "owner".into(),
                    avatar: None,
                    online: true,
                    last_seen: None,
                    sessions: None,
                },
                PersonSummary {
                    id: "u-long-name".into(),
                    name: "Alexandria-Very-Long-Collaborator-Name-For-Truncation-Check".into(),
                    role: "guest".into(),
                    avatar: None,
                    online: true,
                    last_seen: None,
                    sessions: None,
                },
            ];
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.presence.push(PresencePerson {
                id: "presence-only-uuid".into(),
                name: "Maya".into(),
                role: "guest".into(),
                tabs: 1,
                typing: None,
                away: None,
            });
            room.entries
                .insert(910, user_entry(910, "Known user pin entry"));
            room.entries
                .insert(911, user_entry(911, "Unknown id pin entry"));
            room.entries
                .insert(912, user_entry(912, "Long name user pin entry"));
            room.entries
                .insert(913, user_entry(913, "Self user fallback pin entry"));
            room.entries
                .insert(914, user_entry(914, "Presence user fallback pin entry"));
            room.order.extend([910, 911, 912, 913, 914]);
            room.chat.push(ChatMessage {
                id: "chat-known".into(),
                user_id: "59375fba-5492-427a-ae05-74485a1c4b86".into(),
                name: "Owner".into(),
                text: "Pinned chat from owner".into(),
                at: 1_760_000_000_000,
                kind: None,
                mentions: None,
                quote: None,
            });
            room.chat.push(ChatMessage {
                id: "chat-unknown".into(),
                user_id: "99999999-unknown".into(),
                name: "Ghost".into(),
                text: "Pinned chat from unknown id".into(),
                at: 1_760_000_000_001,
                kind: None,
                mentions: None,
                quote: None,
            });
            room.pins = vec![
                PinItem {
                    entry_id: Some(910),
                    chat_id: None,
                    by: Some("59375fba-5492-427a-ae05-74485a1c4b86".into()),
                    at: None,
                },
                PinItem {
                    entry_id: Some(911),
                    chat_id: None,
                    by: Some("deadbeef-0000-4000-8000-unknownperson".into()),
                    at: None,
                },
                PinItem {
                    entry_id: Some(912),
                    chat_id: None,
                    by: Some("u-long-name".into()),
                    at: None,
                },
                PinItem {
                    entry_id: Some(913),
                    chat_id: None,
                    by: Some("self-owner-uuid".into()),
                    at: None,
                },
                PinItem {
                    entry_id: Some(914),
                    chat_id: None,
                    by: Some("presence-only-uuid".into()),
                    at: None,
                },
                PinItem {
                    entry_id: None,
                    chat_id: Some("chat-known".into()),
                    by: Some("59375fba-5492-427a-ae05-74485a1c4b86".into()),
                    at: None,
                },
                PinItem {
                    entry_id: None,
                    chat_id: Some("chat-unknown".into()),
                    by: Some("99999999-unknown-chat-pinner".into()),
                    at: None,
                },
            ];
            st.open_find("");
            st.find.pinned_view = true;
            st
        };

        for viewport in [(1280.0, 800.0), (800.0, 600.0)] {
            let mut rt = Runtime::new(
                make_state(),
                crate::ui::render_root,
                viewport,
                Env::new(true, 1.0),
            );
            for step in 0..4 {
                rt.frame(step as f64 * 0.5);
            }

            let text_of_key = |key: &str| -> String {
                rt.elements()
                    .iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .and_then(|e| e.text.clone())
                    .unwrap_or_default()
            };

            assert_eq!(
                text_of_key("find-pin-by-910"),
                "Pinned by Owner",
                "known user id must resolve to display name"
            );
            assert_eq!(
                text_of_key("find-pin-by-911"),
                "Pinned by someone",
                "unknown user id must fall back to 'someone', never raw id"
            );
            assert_eq!(
                text_of_key("find-pin-by-912"),
                "Pinned by Alexandria-Very-Long-Collaborator-Name-For-Truncation-Check",
                "long known user name must resolve cleanly"
            );
            assert_eq!(
                text_of_key("find-pin-by-913"),
                "Pinned by SelfOwner",
                "self user id must resolve via app.user"
            );
            assert_eq!(
                text_of_key("find-pin-by-914"),
                "Pinned by Maya",
                "presence user id must resolve via room.presence"
            );
            assert_eq!(
                text_of_key("find-pin-chat-chat-known-by"),
                "Pinned by Owner",
                "chat pin by known user must resolve to display name"
            );
            assert_eq!(
                text_of_key("find-pin-chat-chat-unknown-by"),
                "Pinned by someone",
                "chat pin by unknown id must fall back to 'someone'"
            );

            // Raw UUIDs must never appear anywhere in the Find Pinned modal.
            let any_raw_uuid = rt.elements().iter().any(|e| {
                !e.exiting
                    && e.text.as_deref().is_some_and(|t| {
                        t.contains("59375fba")
                            || t.contains("deadbeef-0000")
                            || t.contains("99999999-unknown")
                    })
            });
            assert!(!any_raw_uuid, "raw user ids must never render in Find Pinned");

            assert_no_horizontal_overflow(
                &rt,
                "find-in-session",
                &format!("Find pinned resolved names at {}x{}", viewport.0, viewport.1),
            );
        }
    }
}

#[cfg(test)]
mod a11y15_tests {
    use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::Value;

    use crate::app_state::DesktopState;
    use crate::ui::a11y_budget_tests::{View, measure_prefixes};

    fn user_entry(id: u64, text: &str) -> pp_protocol::types::ClientEntry {
        pp_protocol::types::ClientEntry::User {
            id,
            text: text.to_string(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: None,
        }
    }

    struct Rig {
        rt: Runtime<DesktopState>,
        clock: f64,
    }

    impl Rig {
        fn new(st: DesktopState) -> Self {
            let rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
            let mut rig = Rig { rt, clock: 0.0 };
            rig.frames(4);
            rig
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                self.clock += 0.25;
                self.rt.frame(self.clock);
            }
        }

        fn key(&mut self, key: Key) {
            self.rt.key(KeyEvent {
                key,
                mods: Mods::NONE,
            });
            self.frames(3);
        }

        fn focus(&self) -> Option<String> {
            self.rt.presented_focus_key().map(str::to_owned)
        }

        fn live(&self, key: &str) -> ElementInfo {
            self.rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("no live element `{key}`"))
        }

        fn tree(&self) -> Value {
            serde_json::from_str(&self.rt.accessibility_json().to_string())
                .expect("valid accessibility json")
        }

        /// The `activeDescendant` of the focused node of the accessibility tree.
        fn active_descendant(&self) -> Option<String> {
            fn find(node: &Value) -> Option<String> {
                let focused = node
                    .get("states")
                    .and_then(Value::as_array)
                    .is_some_and(|s| s.iter().any(|v| v.as_str() == Some("focused")));
                if focused {
                    return node
                        .get("activeDescendant")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
                node.get("children")
                    .and_then(Value::as_array)
                    .and_then(|kids| kids.iter().find_map(find))
            }
            find(&self.tree())
        }

        fn has_state(&self, key: &str, state: &str) -> bool {
            fn find(node: &Value, key: &str) -> Option<Value> {
                if node.get("key").and_then(Value::as_str) == Some(key) {
                    return Some(node.clone());
                }
                node.get("children")
                    .and_then(Value::as_array)
                    .and_then(|kids| kids.iter().find_map(|c| find(c, key)))
            }
            find(&self.tree(), key)
                .unwrap_or_else(|| panic!("`{key}` is not in the a11y tree"))
                .get("states")
                .and_then(Value::as_array)
                .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
        }
    }

    /// The demo session with 3 matches for one word: newest first, `find-row-803`, `-802`, `-801`.
    fn find_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        for id in [801, 802, 803] {
            room.entries
                .insert(id, user_entry(id, &format!("ay15word entry {id}")));
            room.order.push(id);
        }
        st.open_find("ay15word");
        st
    }

    const ROWS: [&str; 3] = ["find-row-803", "find-row-802", "find-row-801"];

    /// AY-15: the Find results are a listbox of options. The search field keeps the focus and
    /// names the active option (`aria-activedescendant`); Up and Down move it, and Return opens it.
    #[test]
    fn a11y15_find_results_listbox_keys() {
        let mut rig = Rig::new(find_state());
        let list = rig.live("find-results-list");
        assert_eq!(list.role, "listbox", "AY-15: `find-results-list` must be a listbox");
        assert!(
            list.accessible_name.as_deref().is_some_and(|n| !n.trim().is_empty()),
            "AY-15: the Find listbox must have a name"
        );
        for key in ROWS {
            let row = rig.live(key);
            assert_eq!(row.role, "option", "AY-15: `{key}` must be an option");
            assert!(
                row.accessible_name.as_deref().is_some_and(|n| n.starts_with("User")),
                "AY-15: `{key}` name {:?} must start with its visible text",
                row.accessible_name
            );
        }
        let field = rig.focus();
        assert!(field.is_some(), "AY-15: the Find search field must have the focus");
        assert_eq!(
            rig.active_descendant().as_deref(),
            Some(ROWS[0]),
            "AY-15: the focused search field must name the first match as its active option"
        );
        assert!(rig.has_state(ROWS[0], "selected"), "AY-15: the active option must be selected");
        assert!(rig.has_state(ROWS[1], "unselected"), "AY-15: the other options must be unselected");

        // Down, Down, Up, Up, Up: 802, 801, 802, 803, then Up wraps to 801.
        for (key, want) in [
            (Key::Down, 1),
            (Key::Down, 2),
            (Key::Up, 1),
            (Key::Up, 0),
            (Key::Up, 2),
        ] {
            rig.key(key.clone());
            assert_eq!(rig.focus(), field, "AY-15: {key:?} must keep the focus in the search field");
            assert_eq!(
                rig.active_descendant().as_deref(),
                Some(ROWS[want]),
                "AY-15: {key:?} must make `{}` the active option",
                ROWS[want]
            );
            assert!(
                rig.has_state(ROWS[want], "selected"),
                "AY-15: `{}` must be selected after {key:?}",
                ROWS[want]
            );
        }

        rig.key(Key::Enter);
        assert_eq!(
            rig.rt.state.highlighted_entry_id,
            Some(801),
            "AY-15: Return must open the active option"
        );
        assert!(rig.rt.state.overlay.is_none(), "AY-15: Return must close Find");

        let got = measure_prefixes(View::Find, (1280.0, 800.0), &["find-row-"]);
        assert_eq!(got, Default::default(), "AY-15: the Find rows must have no a11y issue");
    }
}
