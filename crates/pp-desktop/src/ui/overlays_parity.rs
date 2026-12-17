use std::collections::{BTreeMap, HashSet};

use pp_protocol::types::{
    ACCESS_MODES, AgyRunSummary, AskSomeoneQuestion, ClientBlock, ClientEntry, ConversationId,
    ModelSummary, PersonSummary, ShareView, WorktreePreview, access_mode_description,
    access_mode_label,
};
use pp_state::{ActiveModal, AppAction, RoomState, format_bytes};
use rune::{
    Color, Cursor, El, Icon, Key, KeyEvent, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col,
    el, row, text,
};
use rune_kit::{AnsiLog, AnsiLogView, Kit, Markdown, ScrollBar, TextArea, TextInput};
use serde_json::{Value, json};

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay, full_entry_markdown};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, checkbox_box, path_basename, push_modal, push_model_picker, push_shortcuts,
    secondary_button,
};

const EDIT_PREFIX: &str = "__overlay__:";
const KEY_FIND: &str = "__overlay__:find";
const KEY_MSG_MODEL: &str = "__overlay__:msg_model";
const KEY_EDIT_TAGS: &str = "__overlay__:edit_tags";
const KEY_HISTORY_SEARCH: &str = "__overlay__:history_search";

/// Renders the currently active rich desktop [`Overlay`] variant, if any.
pub fn render_parity_overlay(s: &DesktopState, k: &Kit) -> Vec<El> {
    let Some(ov) = s.overlay.as_ref() else {
        return Vec::new();
    };
    let t = k.ext::<PocketTokens>();
    let mut overlays = Vec::new();

    match ov {
        Overlay::ModelPicker => push_model_picker(&mut overlays, s, k, &t),
        Overlay::Shortcuts => push_shortcuts(&mut overlays, k, &t),
        Overlay::Find => push_find(&mut overlays, s, k, &t),
        Overlay::MessageActions { entry_id } => {
            push_message_actions(&mut overlays, s, *entry_id, k, &t);
        }
        Overlay::SessionActions { session_id } => {
            push_session_actions(&mut overlays, s, *session_id, k, &t);
        }
        Overlay::ImageLightbox => push_image_lightbox(&mut overlays, s, k, &t),
        Overlay::ArtifactViewer => push_artifact_viewer(&mut overlays, s, k, &t),
        Overlay::Invite => push_invite(&mut overlays, s, k, &t),
        Overlay::People => push_people(&mut overlays, s, k, &t),
        Overlay::EditTags => push_edit_tags(&mut overlays, s, k, &t),
        Overlay::FilterTags => push_filter_tags(&mut overlays, s, k, &t),
        Overlay::AgyRuns => push_agy_runs(&mut overlays, s, k, &t),
        Overlay::AgyRunView => push_agy_run_view(&mut overlays, s, k, &t),
        Overlay::AskSomeone => push_ask_someone(&mut overlays, s, k, &t),
        Overlay::Updates => push_updates(&mut overlays, s, k, &t),
        Overlay::SessionCleanup => push_session_cleanup(&mut overlays, s, k, &t),
        Overlay::Worktree => push_worktree(&mut overlays, s, k, &t),
        Overlay::HistorySearch => push_history_search(&mut overlays, s, k, &t),
        Overlay::Trust => push_trust(&mut overlays, s, k, &t),
    }

    overlays
}

pub(crate) fn close_parity_overlay(st: &mut DesktopState) {
    if matches!(st.overlay, Some(Overlay::AgyRunView)) {
        st.send_command(BackendCommand::StopAgyPolling);
    }
    st.overlay = None;
    st.agy_stop_armed = false;
    st.message_sheet_edit_mode = false;
    st.message_sheet_model_picker = false;
    st.surface_text_edits
        .retain(|k, _| !k.starts_with(EDIT_PREFIX));
}

fn overlay_edit_text<'a>(s: &'a DesktopState, key: &str, fallback: &'a str) -> &'a str {
    s.surface_text_edits
        .get(key)
        .map(|e| e.text.as_str())
        .unwrap_or(fallback)
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    let mut chars = trimmed.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len().min(256));
    let mut prev_space = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

fn worktree_preview_banner(preview: &WorktreePreview, k: &Kit, t: &PocketTokens) -> El {
    let (accent, bg, label) = if preview.ok {
        (t.ok, t.ok_soft, "Worktree ready")
    } else {
        (t.warn, t.warn_soft, "Worktree unavailable")
    };
    let mut detail_parts: Vec<String> = Vec::new();
    if !preview.status.trim().is_empty() {
        detail_parts.push(preview.status.clone());
    }
    if let Some(branch) = preview.branch.as_deref().filter(|b| !b.is_empty()) {
        detail_parts.push(format!("branch: {branch}"));
    }
    if let Some(path) = preview.path.as_deref().filter(|p| !p.is_empty()) {
        detail_parts.push(path.to_string());
    }
    if let Some(reason) = preview.reason.as_deref().filter(|r| !r.is_empty()) {
        detail_parts.push(reason.to_string());
    }
    let detail = if detail_parts.is_empty() {
        label.to_string()
    } else {
        detail_parts.join(" · ")
    };

    row()
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, accent.alpha(0.38))
        .child(el().size(7.0, 7.0).radius(t.r_pill).fill(accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(detail).font(k.ty.small).color(t.text).wrap()),
        )
}

fn empty_state_box(title: &str, subtitle: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .py(34.0)
        .px(20.0)
        .gap(6.0)
        .center()
        .child(text(title).font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .items_center()
                .child(text(subtitle).font(k.ty.small).color(t.muted).wrap()),
        )
}

// ===========================================================================
// 1. Overlay::Find (Find in Session)
// ===========================================================================

struct FindMatch {
    entry_id: u64,
    role: &'static str,
    snippet: String,
    from_history: bool,
}

fn entry_searchable_text(entry: &ClientEntry) -> (&'static str, String) {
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

fn push_find(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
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
                let (first_id, hist_before) = st
                    .app
                    .rooms
                    .get(&cid)
                    .map(|r| {
                        let first = r.order.first().copied().unwrap_or(0);
                        let hb = r.history_next_before.or_else(|| {
                            r.history_entries.iter().map(ClientEntry::id).min()
                        });
                        (first, hb)
                    })
                    .unwrap_or((0, None));
                st.find_loading_history = true;
                if first_id > 1 {
                    st.send_command(BackendCommand::LoadEarlierContext {
                        id: cid,
                        before: first_id,
                        from: Some(200),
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

// ===========================================================================
// 2. Overlay::MessageActions { entry_id } (MessageSheet)
// ===========================================================================

fn is_entry_clipped(entry: &ClientEntry) -> bool {
    match entry {
        ClientEntry::ToolResult {
            clipped, partial, ..
        } => clipped.is_some() || partial == &Some(true),
        ClientEntry::Assistant {
            blocks, partial, ..
        } => {
            partial == &Some(true)
                || blocks.iter().any(|b| {
                    matches!(
                        b,
                        ClientBlock::ToolCall {
                            clipped: Some(_),
                            ..
                        }
                    )
                })
        }
        ClientEntry::Shell { truncated, .. } | ClientEntry::Command { truncated, .. } => {
            truncated == &Some(true)
        }
        _ => false,
    }
}

fn push_message_actions(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    entry_id: u64,
    k: &Kit,
    t: &PocketTokens,
) {
    let Some(room) = s.app.active_room() else {
        let card = col()
            .w_full()
            .child(parity_modal_header(
                &icons::CHAT,
                t.brand,
                "Message Actions",
                None,
                t,
            ))
            .child(empty_state_box(
                "No active session",
                "Open a session to inspect message actions.",
                k,
                t,
            ));
        push_modal(
            overlays,
            "message-actions",
            560.0,
            420.0,
            false,
            t,
            card,
            close_parity_overlay,
        );
        return;
    };

    let cid = room.header.id;
    let entry = room
        .entries
        .get(&entry_id)
        .or_else(|| room.history_entries.iter().find(|e| e.id() == entry_id));

    let Some(entry) = entry else {
        let card = col()
            .w_full()
            .child(parity_modal_header(
                &icons::CHAT,
                t.brand,
                "Message Actions",
                Some(&format!("Entry #{entry_id}")),
                t,
            ))
            .child(empty_state_box(
                "Entry not loaded",
                "Load the full entry from the server or close this sheet.",
                k,
                t,
            ))
            .child(
                row()
                    .w_full()
                    .px(18.0)
                    .py(12.0)
                    .justify_end()
                    .gap(8.0)
                    .child(icon_primary_button(
                        &icons::RELOAD,
                        "Load full entry",
                        k,
                        t,
                        move |st| {
                            st.send_command(BackendCommand::LoadFullEntry { id: cid, entry_id });
                        },
                    )),
            );
        push_modal(
            overlays,
            "message-actions",
            560.0,
            420.0,
            false,
            t,
            card,
            close_parity_overlay,
        );
        return;
    };

    let (role_label, _) = entry_searchable_text(entry);
    let full_md = full_entry_markdown(entry);
    let clipped = is_entry_clipped(entry);
    let presentation = s
        .presentation_mode
        .get(&format!("{cid}:{entry_id}"))
        .cloned()
        .unwrap_or_else(|| match entry {
            ClientEntry::Assistant {
                model: Some(m), ..
            } => format!("Assistant · {m}"),
            ClientEntry::User { from: Some(u), .. } => format!("User · {u}"),
            _ => role_label.to_string(),
        });

    let header = parity_modal_header(
        &icons::CHAT,
        t.brand,
        "Message Actions",
        Some(&format!("#{entry_id} · {presentation}")),
        t,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);

    // Preview box
    let preview_text = if full_md.trim().is_empty() {
        "(No text body)".to_string()
    } else {
        truncate_chars(&full_md, 420)
    };
    body = body.child(
        col()
            .key("msg-sheet-preview")
            .w_full()
            .min_w(0.0)
            .padding(10.0)
            .gap(6.0)
            .radius(t.r_card)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .justify_between()
                    .child(badge_pill(role_label, t.brand, t.brand_soft, k, t))
                    .child(
                        text(format!("{} chars", full_md.chars().count()))
                            .font(k.ty.mono)
                            .color(t.faint),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(text(preview_text).font(k.ty.small).color(t.body).wrap()),
            ),
    );

    // Worktree toggle + live worktree preview status
    let wt_on = s.message_sheet_worktree;
    let wt_row = row()
        .key("msg-sheet-wt-toggle")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, if wt_on { t.brand.alpha(0.45) } else { t.hair })
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.message_sheet_worktree = !st.message_sheet_worktree;
                    if st.message_sheet_worktree {
                        st.send_command(BackendCommand::LoadWorktreePreview {
                            conv_id: Some(cid),
                            cwd: None,
                        });
                    }
                })
                .child(checkbox_box(wt_on, k, t))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("Fork / resend into a new git worktree")
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        )
                        .child(
                            text("Isolate the branched session on its own worktree checkout.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .wrap(),
                        ),
                ),
        )
        .child(icon_secondary_button(&icons::BRANCH, "Check", k, t, move |st| {
            st.send_command(BackendCommand::LoadWorktreePreview {
                conv_id: Some(cid),
                cwd: None,
            });
        }));
    body = body.child(wt_row);

    if let Some(preview) = room.worktree_preview.as_ref() {
        body = body.child(worktree_preview_banner(preview, k, t));
    }

    // Mode 1: Inline Edit & Send Again
    if s.message_sheet_edit_mode {
        let edit_key = format!("{EDIT_PREFIX}msg_edit:{entry_id}");
        let fallback_edit = TextEdit::new(&s.message_sheet_edit_text);
        let edit_ref = s
            .surface_text_edits
            .get(&edit_key)
            .unwrap_or(&fallback_edit);
        let init_txt = s.message_sheet_edit_text.clone();
        let edit_key_for_edit = edit_key.clone();
        let edit_key_for_change = edit_key.clone();
        let edit_key_for_send = edit_key.clone();

        let area = TextArea::new(edit_ref)
            .placeholder("Edit message text before resending…")
            .max_height(140.0)
            .autofocus()
            .on_edit(move |st: &mut DesktopState| {
                st.surface_text_edits
                    .entry(edit_key_for_edit.clone())
                    .or_insert_with(|| TextEdit::new(&init_txt))
            })
            .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                if let Some(ed) = st.surface_text_edits.get(&edit_key_for_change) {
                    st.message_sheet_edit_text = ed.text.clone();
                }
            })
            .build(k);

        body = body
            .child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        text("EDIT & SEND IN NEW SESSION")
                            .font(k.ty.small_medium)
                            .color(t.faint),
                    )
                    .child(area),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(icon_secondary_button(&icons::ARROW_LEFT, "Back", k, t, |st| {
                        st.message_sheet_edit_mode = false;
                    }))
                    .child(icon_primary_button(
                        &icons::SEND,
                        "Send in new session",
                        k,
                        t,
                        move |st| {
                            let edited = st
                                .surface_text_edits
                                .get(&edit_key_for_send)
                                .map(|e| e.text.clone())
                                .unwrap_or_else(|| st.message_sheet_edit_text.clone());
                            let wt = st.message_sheet_worktree;
                            st.send_command(BackendCommand::ResendEntry {
                                id: cid,
                                entry_id,
                                text: Some(edited),
                                model: None,
                                worktree: wt,
                            });
                            close_parity_overlay(st);
                        },
                    )),
            );
    } else if s.message_sheet_model_picker {
        // Mode 2: Resend with Another Model picker
        let q = overlay_edit_text(s, KEY_MSG_MODEL, &s.message_sheet_model_query)
            .trim()
            .to_ascii_lowercase();
        let fallback_edit = TextEdit::new(&s.message_sheet_model_query);
        let edit_ref = s
            .surface_text_edits
            .get(KEY_MSG_MODEL)
            .unwrap_or(&fallback_edit);
        let init_q = s.message_sheet_model_query.clone();

        let search = TextInput::new(edit_ref)
            .placeholder("Filter models to resend with…")
            .width(None)
            .autofocus()
            .on_edit(move |st: &mut DesktopState| {
                st.surface_text_edits
                    .entry(KEY_MSG_MODEL.to_string())
                    .or_insert_with(|| TextEdit::new(&init_q))
            })
            .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                if let Some(ed) = st.surface_text_edits.get(KEY_MSG_MODEL) {
                    st.message_sheet_model_query = ed.text.clone();
                }
            })
            .build(k);

        let mut matching: Vec<&ModelSummary> = s
            .app
            .models
            .iter()
            .filter(|m| {
                q.is_empty()
                    || m.name.to_ascii_lowercase().contains(&q)
                    || m.id.to_ascii_lowercase().contains(&q)
                    || m.provider.to_ascii_lowercase().contains(&q)
            })
            .collect();
        matching.sort_by_key(|m| {
            let fav_key = format!("{}/{}", m.provider, m.id);
            !s.app.favorite_models.contains(&fav_key)
        });

        let mut model_rows = col().w_full().padding(6.0).gap(3.0);
        if matching.is_empty() {
            model_rows = model_rows.child(empty_state_box(
                "No matching models",
                "Try another filter or refresh models from the model picker.",
                k,
                t,
            ));
        } else {
            for m in matching.into_iter().take(60) {
                let prov = m.provider.clone();
                let mid = m.id.clone();
                let is_fav = s
                    .app
                    .favorite_models
                    .contains(&format!("{}/{}", m.provider, m.id));
                model_rows = model_rows.child(
                    row()
                        .key(format!("resend-model-{}-{}", m.provider, m.id))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(8.0)
                        .items_center()
                        .radius(t.r_row)
                        .hover_fill(k.c.hover)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            let wt = st.message_sheet_worktree;
                            st.send_command(BackendCommand::ResendEntry {
                                id: cid,
                                entry_id,
                                text: None,
                                model: Some((prov.clone(), mid.clone())),
                                worktree: wt,
                            });
                            close_parity_overlay(st);
                        })
                        .child(if is_fav {
                            icons::svg(&icons::STAR, 13.5, t.warn)
                        } else {
                            icons::svg(&icons::SPARKLE, 13.0, t.faint)
                        })
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(&m.name).font(k.ty.ui_medium).color(t.text).truncate())
                                .child(
                                    text(format!("{}/{}", m.provider, m.id))
                                        .font(k.ty.mono)
                                        .color(t.faint)
                                        .truncate(),
                                ),
                        ),
                );
            }
        }

        body = body
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        text("SEND AGAIN WITH ANOTHER MODEL")
                            .font(k.ty.small_medium)
                            .color(t.faint),
                    )
                    .child(icon_secondary_button(&icons::ARROW_LEFT, "Back", k, t, |st| {
                        st.message_sheet_model_picker = false;
                    })),
            )
            .child(search)
            .child(
                col()
                    .key("msg-sheet-models-scroll")
                    .w_full()
                    .h(220.0)
                    .min_h(0.0)
                    .radius(t.r_card)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .scroll(ScrollSpec::default())
                    .child(model_rows)
                    .scroll_bar(k),
            );
    } else {
        // Mode 0: Primary Action Menu
        let full_md_edit = full_md.clone();
        let full_md_lesson = full_md.clone();
        let full_md_copy = full_md.clone();

        let mut actions = col().w_full().gap(2.0);

        actions = actions
            .child(sheet_action_row(
                "msg-act-fork",
                &icons::FORK,
                "Fork from here",
                "Branch at this entry",
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    let wt = st.message_sheet_worktree;
                    st.send_command(BackendCommand::ForkSession {
                        id: cid,
                        entry_id: Some(entry_id),
                        worktree: wt,
                    });
                    close_parity_overlay(st);
                },
            ))
            .child(sheet_action_row(
                "msg-act-edit",
                &icons::EDIT,
                "Edit & send again",
                "Modify and branch",
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.message_sheet_edit_text = full_md_edit.clone();
                    st.surface_text_edits.insert(
                        format!("{EDIT_PREFIX}msg_edit:{entry_id}"),
                        TextEdit::new(&full_md_edit),
                    );
                    st.message_sheet_edit_mode = true;
                },
            ))
            .child(sheet_action_row(
                "msg-act-resend-same",
                &icons::RELOAD,
                "Send again with same model",
                "Re-run current model",
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    let wt = st.message_sheet_worktree;
                    st.send_command(BackendCommand::ResendEntry {
                        id: cid,
                        entry_id,
                        text: None,
                        model: None,
                        worktree: wt,
                    });
                    close_parity_overlay(st);
                },
            ))
            .child(sheet_action_row(
                "msg-act-resend-model",
                &icons::SPARKLE,
                "Send again with another model",
                "Compare another model",
                false,
                k,
                t,
                |st: &mut DesktopState| {
                    st.message_sheet_model_query.clear();
                    st.surface_text_edits.remove(KEY_MSG_MODEL);
                    st.message_sheet_model_picker = true;
                },
            ))
            .child(sheet_action_row(
                "msg-act-memory",
                &icons::BOOK,
                "Remember as lesson",
                "Save to Pi Memory",
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    let condensed = truncate_chars(&collapse_whitespace(&full_md_lesson), 296);
                    st.memory_new_edit.replace_text(&condensed);
                    close_parity_overlay(st);
                    st.app.active_modal = Some(ActiveModal::Memory);
                    st.dispatch(AppAction::LoadMemory {
                        id: cid,
                        pending_all: false,
                    });
                },
            ))
            .child(
                row()
                    .key("msg-act-copy")
                    .w_full()
                    .px(12.0)
                    .py(8.0)
                    .gap(10.0)
                    .items_center()
                    .radius(8.0)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                        tx.copy(full_md_copy.clone());
                        st.app.push_notice("info", "Copied full entry text");
                        close_parity_overlay(st);
                    })
                    .child(icons::svg(&icons::COPY, 15.0, t.muted))
                    .child(
                        text("Copy full text")
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        text("Copy raw Markdown")
                            .font(k.ty.small)
                            .color(t.muted),
                    )
                    .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint)),
            );

        if clipped {
            actions = actions.child(sheet_action_row(
                "msg-act-load-full",
                &icons::EXTERNAL,
                "Load full entry",
                "Fetch unclipped",
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::LoadFullEntry { id: cid, entry_id });
                    st.app.push_notice("info", "Fetching full entry…");
                },
            ));
        }

        body = body.child(actions);
    }

    let card = col().w_full().child(header).child(
        col()
            .key("msg-sheet-scroll")
            .w_full()
            .h(480.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "message-actions",
        580.0,
        620.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

// ===========================================================================
// 3. Overlay::SessionActions { session_id } (SessionSheet)
// ===========================================================================

fn push_session_actions(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    session_id: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) {
    let item = s.app.session_by_id(session_id);
    let title = item
        .map(|it| it.display_title().to_string())
        .unwrap_or_else(|| format!("Session #{session_id}"));
    let cwd = item.map(|it| it.cwd.clone()).unwrap_or_default();
    let is_archived = item.is_some_and(|it| it.is_archived());
    let is_pinned = s.app.pinned_sessions.contains(&session_id);
    let is_split = s.app.split_session == Some(session_id);

    let is_unread = item.is_some_and(|it| {
        let seen = s.app.seen_at.get(&session_id).copied().unwrap_or(0);
        let activity = it.ended_at.unwrap_or(0).max(it.chat_at.unwrap_or(0));
        activity > 0 && activity > seen
    });

    let header = parity_modal_header(
        &icons::SLIDERS,
        t.brand,
        &title,
        Some(if cwd.is_empty() {
            "Session actions"
        } else {
            cwd.as_str()
        }),
        t,
    );

    // Inline rename input
    let rename_key = format!("{EDIT_PREFIX}session_rename:{session_id}");
    let fallback_edit = TextEdit::new(&title);
    let edit_ref = s
        .surface_text_edits
        .get(&rename_key)
        .unwrap_or(&fallback_edit);
    let init_title = title.clone();
    let rename_key_edit = rename_key.clone();
    let rename_key_sub = rename_key.clone();
    let rename_key_btn = rename_key.clone();

    let rename_input = TextInput::new(edit_ref)
        .placeholder("Rename session…")
        .width(None)
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(rename_key_edit.clone())
                .or_insert_with(|| TextEdit::new(&init_title))
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_session_rename(st, session_id, &rename_key_sub);
        })
        .build(k);

    let rename_bar = col()
        .w_full()
        .gap(5.0)
        .child(text("RENAME SESSION").font(k.ty.small_medium).color(t.faint))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(el().grow(1.0).min_w(0.0).child(rename_input))
                .child(icon_primary_button(&icons::EDIT, "Rename", k, t, move |st| {
                    submit_session_rename(st, session_id, &rename_key_btn);
                })),
        );

    let cwd_new = cwd.clone();
    let cwd_copy = cwd.clone();
    let cwd_hint = if cwd.is_empty() {
        "Fresh conversation"
    } else {
        path_basename(&cwd)
    };

    let mut body = col().w_full().padding(16.0).gap(14.0).child(rename_bar);

    // Group: Workspace
    body = body.child(
        col()
            .w_full()
            .gap(2.0)
            .child(
                el().px(12.0)
                    .pb(4.0)
                    .child(text("WORKSPACE").font(k.ty.small_medium).color(t.faint)),
            )
            .child(sheet_action_row(
                "sa-split",
                &icons::SPLIT,
                if is_split {
                    "Close split pane"
                } else {
                    "Open in split pane"
                },
                "View side-by-side",
                false,
                k,
                t,
                move |st| {
                    if st.app.split_session == Some(session_id) {
                        st.app.split_session = None;
                    } else {
                        st.app.split_session = Some(session_id);
                    }
                    close_parity_overlay(st);
                },
            ))
            .child(sheet_action_row(
                "sa-fork",
                &icons::FORK,
                "Fork session",
                "Branch conversation",
                false,
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::ForkSession {
                        id: session_id,
                        entry_id: None,
                        worktree: false,
                    });
                    close_parity_overlay(st);
                },
            ))
            .child(sheet_action_row(
                "sa-new-same-folder",
                &icons::PLUS,
                "New session in same folder",
                cwd_hint,
                false,
                k,
                t,
                move |st| {
                    let target_cwd = if cwd_new.is_empty() {
                        st.app
                            .server_meta
                            .default_cwd
                            .clone()
                            .unwrap_or_else(|| "/".into())
                    } else {
                        cwd_new.clone()
                    };
                    close_parity_overlay(st);
                    st.app.new_session_cwd = target_cwd.clone();
                    st.new_session_cwd_edit.replace_text(&target_cwd);
                    st.new_session_title_edit.clear();
                    st.app.active_modal = Some(ActiveModal::NewSession);
                    st.dispatch(AppAction::BrowseFs {
                        path: Some(target_cwd),
                        hidden: false,
                    });
                },
            )),
    );

    // Group: Organize & Share
    body = body.child(
        col()
            .w_full()
            .gap(2.0)
            .child(
                el().px(12.0).pb(4.0).child(
                    text("ORGANIZE & COLLABORATE")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                ),
            )
            .child(sheet_action_row(
                "sa-pin",
                &icons::PIN,
                if is_pinned { "Unpin" } else { "Pin to top" },
                "Anchor in sidebar",
                false,
                k,
                t,
                move |st| {
                    st.app.toggle_pin_session(session_id);
                    st.save_prefs();
                    close_parity_overlay(st);
                },
            ))
            .child(sheet_action_row(
                "sa-read",
                if is_unread { &icons::CHECK } else { &icons::EYE },
                if is_unread {
                    "Mark read"
                } else {
                    "Mark unread"
                },
                "Sync read state",
                false,
                k,
                t,
                move |st| {
                    if is_unread {
                        st.maybe_mark_seen(session_id);
                    } else {
                        st.app.seen_at.remove(&session_id);
                        st.last_seen_sent.remove(&session_id);
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        st.send_command(BackendCommand::MarkSeen {
                            items: vec![(session_id, 0)],
                        });
                    }
                    close_parity_overlay(st);
                },
            ))
            .child(sheet_action_row(
                "sa-tags",
                &icons::TAG,
                "Edit tags",
                "Manage shared tags",
                false,
                k,
                t,
                move |st| {
                    st.tag_edit_ids = vec![session_id];
                    st.tag_edit_input.clear();
                    st.surface_text_edits.remove(KEY_EDIT_TAGS);
                    st.open_overlay(Overlay::EditTags);
                    st.send_command(BackendCommand::LoadSessionTags);
                },
            ))
            .child(sheet_action_row(
                "sa-invite",
                &icons::USERS,
                "Share / Invite to session",
                "Scoped invite link",
                false,
                k,
                t,
                move |st| {
                    st.invite_scope_session = true;
                    st.invite_as_owner = false;
                    if st.app.active_session != Some(session_id) {
                        st.select_session(session_id);
                    }
                    st.open_overlay(Overlay::Invite);
                },
            )),
    );

    // Group: Export & Path
    body = body.child(
        col()
            .w_full()
            .gap(2.0)
            .child(
                el().px(12.0)
                    .pb(4.0)
                    .child(text("EXPORT & PATH").font(k.ty.small_medium).color(t.faint)),
            )
            .child(
                row()
                    .key("sa-copy-path")
                    .w_full()
                    .px(12.0)
                    .py(8.0)
                    .gap(10.0)
                    .items_center()
                    .radius(8.0)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                        tx.copy(cwd_copy.clone());
                        st.app.push_notice("info", "Copied folder path");
                        close_parity_overlay(st);
                    })
                    .child(icons::svg(&icons::COPY, 15.0, t.muted))
                    .child(
                        text("Copy folder path")
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        text(if cwd.is_empty() { "—" } else { path_basename(&cwd) })
                            .font(k.ty.mono)
                            .color(t.muted)
                            .truncate()
                            .max_w(220.0),
                    )
                    .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint)),
            )
            .child(sheet_action_row(
                "sa-export",
                &icons::EXTERNAL,
                "Export Markdown",
                "Full transcript",
                false,
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::ExportMarkdown { id: session_id });
                    close_parity_overlay(st);
                },
            )),
    );

    // Group: Lifecycle
    body = body.child(
        col()
            .w_full()
            .gap(2.0)
            .child(
                el().px(12.0)
                    .pb(4.0)
                    .child(text("LIFECYCLE").font(k.ty.small_medium).color(t.faint)),
            )
            .child(sheet_action_row(
                "sa-archive",
                &icons::ARCHIVE,
                if is_archived { "Unarchive" } else { "Archive" },
                if is_archived {
                    "Restore to active"
                } else {
                    "Undoable"
                },
                !is_archived,
                k,
                t,
                move |st| {
                    if !is_archived {
                        st.record_undo_archive(vec![session_id]);
                    }
                    st.dispatch(AppAction::UpdateSession {
                        id: session_id,
                        title: None,
                        archived: Some(!is_archived),
                    });
                    close_parity_overlay(st);
                },
            ))
            .child(sheet_action_row(
                "sa-cleanup",
                &icons::TRASH,
                "Remove & clean up",
                "Delete permanently",
                true,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.open_overlay(Overlay::SessionCleanup);
                    st.send_command(BackendCommand::CleanupPlan {
                        ids: Some(vec![session_id]),
                        older_than_days: None,
                    });
                    st.send_command(BackendCommand::CleanupJob);
                },
            )),
    );

    let card = col().w_full().child(header).child(
        col()
            .key("session-actions-scroll")
            .w_full()
            .h(470.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "session-actions",
        520.0,
        610.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn submit_session_rename(st: &mut DesktopState, session_id: ConversationId, key: &str) {
    let next = st
        .surface_text_edits
        .get(key)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if next.is_empty() {
        return;
    }
    st.dispatch(AppAction::UpdateSession {
        id: session_id,
        title: Some(next),
        archived: None,
    });
    close_parity_overlay(st);
}

// ===========================================================================
// 4. Overlay::ImageLightbox
// ===========================================================================

fn push_image_lightbox(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let title = if s.lightbox_title.trim().is_empty() {
        "Image Preview"
    } else {
        s.lightbox_title.as_str()
    };
    let img = s
        .lightbox_image_key
        .as_deref()
        .and_then(|key| s.decoded_images.get(key));
    let dims = img
        .and_then(|i| i.size())
        .map(|[w, h]| format!("{w} x {h} px"));

    let header = parity_modal_header(&icons::EYE, t.brand, title, dims.as_deref(), t);

    let viewport = if let Some(image) = img {
        el().key("lightbox-canvas")
            .w_full()
            .h(520.0)
            .padding(16.0)
            .fill(t.well)
            .child(
                el().key("lightbox-image")
                    .w_full()
                    .h_full()
                    .pixels_fit(image.pixels(), SurfaceFit::Fit),
            )
    } else {
        col()
            .w_full()
            .h(360.0)
            .fill(t.well)
            .center()
            .child(empty_state_box(
                "Loading image…",
                "Image pixels are decoding or unavailable for this key.",
                k,
                t,
            ))
    };

    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Close", k, t, close_parity_overlay));

    let card = col()
        .w_full()
        .child(header)
        .child(viewport)
        .child(footer);

    push_modal(
        overlays,
        "image-lightbox",
        860.0,
        660.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

// ===========================================================================
// 5. Overlay::ArtifactViewer
// ===========================================================================

fn normalize_artifact_kind(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("markdown") || lower == "md" {
        "MARKDOWN"
    } else if lower.contains("svg") {
        "SVG"
    } else if lower.contains("html") {
        "HTML"
    } else {
        "TEXT"
    }
}

fn push_artifact_viewer(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let Some(viewer) = s.artifact_viewer.as_ref() else {
        let card = col()
            .w_full()
            .child(parity_modal_header(
                &icons::ARTIFACT,
                t.brand,
                "Artifact Viewer",
                None,
                t,
            ))
            .child(empty_state_box(
                "No artifact selected",
                "Select an artifact from the Artifacts drawer or transcript card.",
                k,
                t,
            ));
        push_modal(
            overlays,
            "artifact-viewer",
            640.0,
            420.0,
            false,
            t,
            card,
            close_parity_overlay,
        );
        return;
    };

    let conv_id = viewer.conv_id;
    let art_id = viewer.artifact_id.clone();
    let kind_badge = normalize_artifact_kind(&viewer.artifact_type);
    let version = viewer.version.max(1);
    let versions = viewer.versions.max(version);
    let share_open = viewer.share_open;

    let cached_key = format!("{conv_id}:{art_id}:{version}");
    let content = viewer
        .content
        .as_deref()
        .or_else(|| s.artifact_contents.get(&cached_key).map(String::as_str));

    let art_id_reload = art_id.clone();
    let reload_btn = icon_secondary_button(&icons::RELOAD, "Reload", k, t, move |st| {
        if let Some(v) = st.artifact_viewer.as_mut() {
            v.loading = true;
        }
        st.send_command(BackendCommand::LoadArtifactContent {
            conv_id,
            artifact_id: art_id_reload.clone(),
            version: version.to_string(),
        });
    });

    let share_btn = row()
        .key("artifact-share-tab")
        .px(10.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(if share_open { t.brand_soft } else { t.card })
        .border(
            1.0,
            if share_open {
                t.brand.alpha(0.5)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if share_open { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            let opening = if let Some(v) = st.artifact_viewer.as_mut() {
                v.share_open = !v.share_open;
                v.share_open
            } else {
                false
            };
            if opening {
                st.send_command(BackendCommand::LoadShares { conv_id });
            }
        })
        .child(icons::svg(
            if share_open {
                &icons::EYE
            } else {
                &icons::EXTERNAL
            },
            13.0,
            if share_open { t.brand } else { t.muted },
        ))
        .child(
            text(if share_open { "Preview" } else { "Share" })
                .font(k.ty.small_medium)
                .color(if share_open { t.brand } else { t.text }),
        );

    let is_html_artifact = kind_badge == "HTML"
        || viewer
            .title
            .to_ascii_lowercase()
            .ends_with(".html")
        || art_id.to_ascii_lowercase().ends_with(".html");

    let mut header_actions = vec![badge_pill(kind_badge, t.brand, t.brand_soft, k, t)];
    if is_html_artifact {
        let art_id_design = art_id.clone();
        header_actions.push(icon_primary_button(
            &icons::SPARKLE,
            "Open in Design",
            k,
            t,
            move |st: &mut DesktopState| {
                close_parity_overlay(st);
                st.open_design_studio(Some(art_id_design.clone()));
            },
        ));
    }
    header_actions.push(reload_btn);
    header_actions.push(share_btn);

    let header = parity_modal_header_with_actions(
        &icons::ARTIFACT,
        t.brand,
        &viewer.title,
        Some(&format!("v{version} of {versions} · session #{conv_id}")),
        header_actions,
        t,
    );

    // Version switcher pills
    let mut ver_row = row()
        .w_full()
        .px(16.0)
        .py(8.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text("Versions").font(k.ty.small_medium).color(t.muted));

    for vnum in 1..=versions {
        let active = vnum == version;
        let art_cl = art_id.clone();
        ver_row = ver_row.child(
            row()
                .key(format!("art-ver-{vnum}"))
                .px(8.0)
                .py(3.0)
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.well })
                .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    let cache_k = format!("{conv_id}:{art_cl}:{vnum}");
                    let cached = st.artifact_contents.get(&cache_k).cloned();
                    if let Some(v) = st.artifact_viewer.as_mut() {
                        v.version = vnum;
                        v.content = cached.clone();
                        v.loading = cached.is_none();
                    }
                    st.send_command(BackendCommand::LoadArtifactContent {
                        conv_id,
                        artifact_id: art_cl.clone(),
                        version: vnum.to_string(),
                    });
                })
                .child(
                    text(format!("v{vnum}"))
                        .font(k.ty.mono)
                        .color(if active { t.brand } else { t.muted }),
                ),
        );
    }

    let server_base = s.app.server_url.trim_end_matches('/');
    let browser_url = format!("{server_base}/a/{conv_id}/{art_id}/{version}");

    let body = if share_open {
        render_artifact_share_panel(s, viewer, conv_id, &art_id, version, k, t)
    } else {
        let mut inner = col().w_full().padding(16.0).gap(12.0);
        if viewer.loading && content.is_none() {
            inner = inner.child(empty_state_box(
                "Loading artifact…",
                "Fetching content from Pi Pocket server.",
                k,
                t,
            ));
        } else if let Some(raw) = content {
            match kind_badge {
                "MARKDOWN" => {
                    let md = Markdown::new(raw)
                        .key(format!("art-md-{conv_id}-{art_id}-{version}"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    inner = inner.child(col().w_full().min_w(0.0).child(md));
                }
                "SVG" => {
                    let svg_img = s
                        .decoded_images
                        .get(&cached_key)
                        .or_else(|| s.decoded_images.get(&format!("artifact:{cached_key}")));
                    if let Some(img) = svg_img {
                        inner = inner.child(
                            el().key("art-svg-img")
                                .w_full()
                                .h(340.0)
                                .radius(t.r_card)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .padding(12.0)
                                .child(
                                    el().w_full()
                                        .h_full()
                                        .pixels_fit(img.pixels(), SurfaceFit::Fit),
                                ),
                        );
                    } else {
                        let fenced = format!("```xml\n{raw}\n```");
                        let md = Markdown::new(&fenced)
                            .key(format!("art-svg-src-{conv_id}-{art_id}-{version}"))
                            .selectable(true)
                            .wrap_anywhere(true)
                            .build(k);
                        inner = inner
                            .child(artifact_open_bar(&browser_url, raw, "SVG Source", k, t))
                            .child(col().w_full().min_w(0.0).child(md));
                    }
                }
                "HTML" => {
                    let fenced = format!("```html\n{raw}\n```");
                    let md = Markdown::new(&fenced)
                        .key(format!("art-html-src-{conv_id}-{art_id}-{version}"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    inner = inner
                        .child(artifact_open_bar(
                            &browser_url,
                            raw,
                            "HTML Artifact — open in browser for interactive rendering",
                            k,
                            t,
                        ))
                        .child(col().w_full().min_w(0.0).child(md));
                }
                _ => {
                    inner = inner
                        .child(artifact_open_bar(&browser_url, raw, "Artifact Content", k, t))
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .padding(12.0)
                                .radius(t.r_card)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .child(text(raw).font(k.ty.mono).color(t.body).wrap()),
                        );
                }
            }
        } else {
            inner = inner.child(empty_state_box(
                "No content loaded",
                "Click Reload above to fetch this artifact version.",
                k,
                t,
            ));
        }

        col()
            .key("artifact-content-scroll")
            .w_full()
            .h(440.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(inner)
            .scroll_bar(k)
    };

    let card = col()
        .w_full()
        .child(header)
        .child(ver_row)
        .child(body);

    push_modal(
        overlays,
        "artifact-viewer",
        780.0,
        640.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn artifact_open_bar(
    browser_url: &str,
    raw_content: &str,
    caption: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let url_open = browser_url.to_string();
    let raw_copy = raw_content.to_string();
    row()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(caption).font(k.ty.small).color(t.muted).wrap()),
        )
        .child(
            row()
                .key("art-copy-src")
                .px(10.0)
                .py(5.0)
                .gap(5.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    tx.copy(raw_copy.clone());
                    st.app.push_notice("info", "Copied artifact source");
                })
                .child(icons::svg(&icons::COPY, 12.5, t.muted))
                .child(text("Copy source").font(k.ty.small_medium).color(t.text)),
        )
        .child(
            row()
                .key("art-open-browser")
                .px(10.0)
                .py(5.0)
                .gap(5.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.brand)
                .hover_fill(t.brand.alpha(0.88))
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    if let Err(err) = tx.open_url(&url_open) {
                        st.app
                            .push_notice("error", format!("Failed to open browser: {err:?}"));
                    }
                })
                .child(icons::svg(&icons::EXTERNAL, 12.5, t.brand_ink))
                .child(
                    text("Open in browser")
                        .font(k.ty.small_medium)
                        .color(t.brand_ink),
                ),
        )
}

fn render_artifact_share_panel(
    s: &DesktopState,
    viewer: &crate::app_state::ArtifactViewerState,
    conv_id: ConversationId,
    art_id: &str,
    version: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let follow_newest = viewer.share_follow_newest;
    let selected_hours = viewer.share_hours;

    let target_pill = |label: String, newest: bool| -> El {
        let active = follow_newest == newest;
        row()
            .key(format!("share-target-{newest}"))
            .px(10.0)
            .py(5.0)
            .radius(t.r_pill)
            .fill(if active { t.brand_soft } else { t.well })
            .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                if let Some(v) = st.artifact_viewer.as_mut() {
                    v.share_follow_newest = newest;
                }
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            )
    };

    let dur_options: &[(&str, Option<u32>)] = &[
        ("Indefinite", None),
        ("24h", Some(24)),
        ("7d", Some(168)),
        ("30d", Some(720)),
    ];
    let mut dur_row = row().gap(6.0).flex_wrap().items_center();
    for &(label, hrs) in dur_options {
        let active = selected_hours == hrs;
        dur_row = dur_row.child(
            row()
                .key(format!("share-dur-{label}"))
                .px(10.0)
                .py(5.0)
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.well })
                .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    if let Some(v) = st.artifact_viewer.as_mut() {
                        v.share_hours = hrs;
                    }
                })
                .child(
                    text(label)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                ),
        );
    }

    let art_publish = art_id.to_string();
    let publish_box = col()
        .w_full()
        .padding(12.0)
        .gap(10.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            text("PUBLISH SHAREABLE LINK")
                .font(k.ty.small_medium)
                .color(t.faint),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(text("Target").font(k.ty.small).color(t.muted))
                .child(target_pill(format!("Version {version}"), false))
                .child(target_pill("Newest".to_string(), true)),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(text("Duration").font(k.ty.small).color(t.muted))
                .child(dur_row),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .child(icon_primary_button(
                    &icons::EXTERNAL,
                    "Publish link",
                    k,
                    t,
                    move |st| {
                        let (ver, hrs) = st
                            .artifact_viewer
                            .as_ref()
                            .map(|v| {
                                let ver = if v.share_follow_newest {
                                    None
                                } else {
                                    Some(v.version)
                                };
                                (ver, v.share_hours)
                            })
                            .unwrap_or((Some(version), None));
                        st.send_command(BackendCommand::CreateShare {
                            conv_id,
                            artifact_id: art_publish.clone(),
                            version: ver,
                            hours: hrs,
                        });
                    },
                )),
        );

    let shares_resp = s.app.shares.get(&conv_id);
    let base = shares_resp
        .and_then(|r| r.base.as_deref())
        .filter(|b| !b.is_empty())
        .unwrap_or(&s.app.server_url)
        .trim_end_matches('/');

    let mut shares_col = col().w_full().gap(6.0).child(
        row()
            .w_full()
            .items_center()
            .justify_between()
            .child(text("ACTIVE SHARES").font(k.ty.small_medium).color(t.faint))
            .child(icon_secondary_button(&icons::RELOAD, "Refresh", k, t, move |st| {
                st.send_command(BackendCommand::LoadShares { conv_id });
            })),
    );

    let matching_shares: Vec<&ShareView> = shares_resp
        .map(|r| {
            r.shares
                .iter()
                .filter(|sh| sh.id.is_empty() || sh.id == art_id)
                .collect()
        })
        .unwrap_or_default();

    if matching_shares.is_empty() {
        shares_col = shares_col.child(empty_state_box(
            "No active shares",
            "Publish a link above to share this artifact outside your session.",
            k,
            t,
        ));
    } else {
        for sh in matching_shares {
            let full_url = if sh.path.starts_with("http://") || sh.path.starts_with("https://") {
                sh.path.clone()
            } else {
                format!("{base}{}", sh.path)
            };
            let url_copy = full_url.clone();
            let token_revoke = sh.token.clone();
            let ver_tag = match sh.version {
                Some(v) => format!("v{v}"),
                None => "Newest".to_string(),
            };
            shares_col = shares_col.child(
                row()
                    .key(format!("share-row-{}", sh.token))
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                row()
                                    .gap(6.0)
                                    .items_center()
                                    .child(badge_pill(&ver_tag, t.brand, t.brand_soft, k, t))
                                    .child(
                                        text(if sh.expires_at.is_some() {
                                            "Expiring"
                                        } else {
                                            "Indefinite"
                                        })
                                        .font(k.ty.small)
                                        .color(t.muted),
                                    ),
                            )
                            .child(text(&full_url).font(k.ty.mono).color(t.body).truncate()),
                    )
                    .child(
                        row()
                            .key(format!("share-copy-{}", sh.token))
                            .px(9.0)
                            .py(5.0)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_control)
                            .fill(t.well)
                            .border(1.0, t.hair_strong)
                            .hover_fill(k.c.hover)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                tx.copy(url_copy.clone());
                                st.app.push_notice("info", "Copied share URL");
                            })
                            .child(icons::svg(&icons::COPY, 12.5, t.muted))
                            .child(text("Copy URL").font(k.ty.small_medium).color(t.text)),
                    )
                    .child(icon_danger_button(&icons::TRASH, "Revoke", k, t, move |st| {
                        st.send_command(BackendCommand::RevokeShare {
                            conv_id,
                            token: token_revoke.clone(),
                        });
                    })),
            );
        }
    }

    col()
        .key("artifact-share-scroll")
        .w_full()
        .h(440.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .padding(16.0)
                .gap(14.0)
                .child(publish_box)
                .child(shares_col),
        )
        .scroll_bar(k)
}

// ===========================================================================
// 6. Overlay::Invite & Overlay::People
// ===========================================================================

fn format_invite_code(code: &str) -> String {
    let clean: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() == 10 {
        format!("{} {}", &clean[..5], &clean[5..])
    } else {
        clean
    }
}

pub(crate) fn render_access_mode_panel(
    key_prefix: &str,
    regenerate_invite_on_switch: bool,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let active_mode = s.effective_access_mode();
    let switching = s.access_switching;
    let is_local_only = active_mode == "local";

    let status_pill = if switching {
        badge_pill("Switching…", t.warn, t.warn_soft, k, t)
    } else if is_local_only {
        badge_pill(access_mode_label(active_mode), t.muted, t.well, k, t)
    } else {
        badge_pill(access_mode_label(active_mode), t.ok, t.ok_soft, k, t)
    };

    let mut mode_pills = row()
        .key(format!("{key_prefix}-pills"))
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center();

    for &(mode_id, short_label, _desc) in ACCESS_MODES {
        let is_selected = active_mode == mode_id;
        let id_owned = mode_id.to_string();
        mode_pills = mode_pills.child(pill_choice(
            &format!("{key_prefix}-mode-{mode_id}"),
            short_label,
            is_selected,
            k,
            t,
            move |st: &mut DesktopState| {
                if st.access_switching {
                    return;
                }
                if st.effective_access_mode() == id_owned && st.access_switch_error.is_none() {
                    return;
                }
                let regen = regenerate_invite_on_switch && st.app.active_invite.is_some();
                st.request_access_mode_switch(id_owned.clone(), regen);
            },
        ));
    }

    let mut panel = col()
        .key(format!("{key_prefix}-panel"))
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::SMARTPHONE, 14.0, t.brand))
                        .child(
                            text("Phone & Remote Access")
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        ),
                )
                .child(status_pill),
        )
        .child(mode_pills)
        .child(
            text(access_mode_description(active_mode))
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );

    if let Some(access_url) = s.effective_access_url() {
        let url_copy = access_url.to_string();
        panel = panel.child(
            row()
                .key(format!("{key_prefix}-url-row"))
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.ok))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(access_url).font(k.ty.mono).color(t.text).truncate()),
                )
                .child(
                    row()
                        .key(format!("{key_prefix}-copy-url"))
                        .px(7.0)
                        .py(3.0)
                        .gap(4.0)
                        .items_center()
                        .radius(t.r_control)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .hover_fill(k.c.hover)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                            tx.copy(url_copy.clone());
                            st.app.push_notice("info", "Copied server access URL");
                        })
                        .child(icons::svg(&icons::COPY, 11.0, t.muted))
                        .child(text("Copy").font(k.ty.small).color(t.text)),
                ),
        );
    }

    if let Some((err_msg, ext_cmd)) = s.access_switch_error.as_ref() {
        let mut err_box = col()
            .key(format!("{key_prefix}-error"))
            .w_full()
            .padding(9.0)
            .gap(6.0)
            .radius(t.r_row)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.45))
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_start()
                    .child(icons::svg(&icons::ALERT, 13.5, t.warn))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(text(err_msg).font(k.ty.small).color(t.text).wrap()),
                    ),
            );

        if let Some(cmd) = ext_cmd.as_ref() {
            let cmd_copy = cmd.clone();
            err_box = err_box.child(
                row()
                    .w_full()
                    .px(8.0)
                    .py(5.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(text(cmd).font(k.ty.mono).color(t.text).truncate()),
                    )
                    .child(
                        row()
                            .key(format!("{key_prefix}-copy-cmd"))
                            .px(8.0)
                            .py(3.5)
                            .gap(4.0)
                            .items_center()
                            .radius(t.r_control)
                            .fill(t.card)
                            .border(1.0, t.hair_strong)
                            .hover_fill(k.c.hover)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                tx.copy(cmd_copy.clone());
                                st.app.push_notice("info", "Copied CLI command");
                            })
                            .child(icons::svg(&icons::COPY, 11.5, t.muted))
                            .child(text("Copy cmd").font(k.ty.small).color(t.text)),
                    ),
            );
        }

        panel = panel.child(err_box);
    }

    panel
}

fn push_invite(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = parity_modal_header(
        &icons::QR_CODE,
        t.brand,
        "Invite Someone or Pair Your Phone",
        Some("Scan a QR code, share a one-time join code, or switch phone access mode."),
        t,
    );

    let as_owner = s.invite_as_owner;
    let role_is_viewer = s.invite_role.eq_ignore_ascii_case("viewer");
    let scope_session = s.invite_scope_session;
    let active_cid = s.app.active_session;
    let minutes = s.invite_minutes;

    let mut body = col().w_full().padding(16.0).gap(12.0);

    // Phone / Remote Access mode switcher
    body = body.child(render_access_mode_panel("invite-access", true, s, k, t));

    // Owner checkbox + warning
    body = body.child(
        row()
            .key("invite-owner-toggle")
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(10.0)
            .items_center()
            .radius(t.r_card)
            .fill(if as_owner { t.err_soft } else { t.card })
            .border(1.0, if as_owner { t.err.alpha(0.55) } else { t.hair })
            .hover_fill(if as_owner { t.err_soft } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(|st: &mut DesktopState| {
                st.invite_as_owner = !st.invite_as_owner;
            })
            .child(checkbox_box(as_owner, k, t))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        text("Sign in as me (owner)")
                            .font(k.ty.ui_medium)
                            .color(if as_owner { t.err } else { t.text }),
                    )
                    .child(
                        text("Pair your own phone, tablet, or secondary desktop with full owner access.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .wrap(),
                    ),
            ),
    );

    if as_owner {
        body = body.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.65))
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.5, t.err))
                        .child(
                            text("OWNER ACCESS WARNING")
                                .font(k.ty.small_medium)
                                .color(t.err),
                        ),
                )
                .child(
                    text("Anyone who redeems this code receives full owner privileges: all sessions, approvals, settings, providers, and user management. Only use this for your own devices.")
                        .font(k.ty.small)
                        .color(t.text)
                        .wrap(),
                ),
        );
    } else {
        // Role selector
        let role_row = row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(text("Role").font(k.ty.ui_medium).color(t.text))
            .child(
                row()
                    .gap(6.0)
                    .child(pill_choice("invite-role-steer", "Can steer", !role_is_viewer, k, t, |st| {
                        st.invite_role = "guest".to_string();
                    }))
                    .child(pill_choice("invite-role-view", "View only", role_is_viewer, k, t, |st| {
                        st.invite_role = "viewer".to_string();
                    })),
            );

        // Scope selector
        let scope_label = match active_cid {
            Some(cid) => format!("Only this session (#{cid})"),
            None => "Only this session (none active)".to_string(),
        };
        let scope_row = row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(text("Scope").font(k.ty.ui_medium).color(t.text))
            .child(
                row()
                    .gap(6.0)
                    .child(pill_choice(
                        "invite-scope-all",
                        "Every session",
                        !scope_session,
                        k,
                        t,
                        |st| {
                            st.invite_scope_session = false;
                        },
                    ))
                    .child(pill_choice(
                        "invite-scope-one",
                        &scope_label,
                        scope_session,
                        k,
                        t,
                        move |st| {
                            if active_cid.is_some() {
                                st.invite_scope_session = true;
                            } else {
                                st.app.push_notice("info", "Open a session first to scope an invite");
                            }
                        },
                    )),
            );

        body = body.child(role_row).child(scope_row);
    }

    // Duration selector
    let durations: &[(&str, u32)] = &[("15m", 15), ("1h", 60), ("1d", 1440), ("1w", 10080)];
    let mut dur_pills = row().gap(6.0);
    for &(lbl, mins) in durations {
        dur_pills = dur_pills.child(pill_choice(
            &format!("invite-dur-{mins}"),
            lbl,
            minutes == mins,
            k,
            t,
            move |st| {
                st.invite_minutes = mins;
            },
        ));
    }
    body = body.child(
        row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(text("Duration").font(k.ty.ui_medium).color(t.text))
            .child(dur_pills),
    );

    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .justify_between()
            .child(icon_secondary_button(&icons::USERS, "Manage People", k, t, |st| {
                st.open_overlay(Overlay::People);
                st.send_command(BackendCommand::ListUsers);
            }))
            .child(icon_primary_button(&icons::QR_CODE, "Generate invite & QR", k, t, |st| {
                st.create_current_invite();
            })),
    );

    // Active invite display with crisp native QR code
    if let Some(inv) = s.app.active_invite.as_ref() {
        let code_formatted = format_invite_code(&inv.code);
        let code_copy = inv.code.clone();
        let url_copy = inv.url.clone();
        let code_cancel = inv.code.clone();
        let qr_pixels = s
            .invite_qr_pixels
            .as_ref()
            .filter(|(c, _)| c == &inv.code)
            .map(|(_, px)| px.clone())
            .or_else(|| inv.svg.as_deref().and_then(crate::qr::qr_svg_to_pixels));

        let mut detail_col = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .justify_between()
                    .child(text("ACTIVE INVITE CODE").font(k.ty.small_medium).color(t.brand))
                    .child(badge_pill(
                        &format!("{} · {}m", inv.grant.role, inv.minutes),
                        t.text,
                        t.well,
                        k,
                        t,
                    )),
            )
            .child(
                row()
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text(code_formatted)
                            .font(rune::TextStyle {
                                size: 22.0,
                                ..k.ty.mono
                            })
                            .color(t.text),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .flex_wrap()
                    .items_center()
                    .child(
                        row()
                            .key("invite-copy-code")
                            .px(10.0)
                            .py(5.5)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_control)
                            .fill(t.brand)
                            .hover_fill(t.brand.alpha(0.88))
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                tx.copy(code_copy.clone());
                                st.app.push_notice("info", "Copied invite code");
                            })
                            .child(icons::svg(&icons::COPY, 12.5, t.brand_ink))
                            .child(text("Copy code").font(k.ty.small_medium).color(t.brand_ink)),
                    )
                    .child(
                        row()
                            .key("invite-copy-url")
                            .px(10.0)
                            .py(5.5)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_control)
                            .fill(t.well)
                            .border(1.0, t.hair_strong)
                            .hover_fill(k.c.hover)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                tx.copy(url_copy.clone());
                                st.app.push_notice("info", "Copied invite link");
                            })
                            .child(icons::svg(&icons::COPY, 12.5, t.muted))
                            .child(text("Copy link").font(k.ty.small_medium).color(t.text)),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(8.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text(&inv.url).font(k.ty.mono).color(t.body).wrap()),
            );

        if qr_pixels.is_some() {
            detail_col = detail_col.child(
                text("Scan the QR code with your phone camera to sign in instantly.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            );
        }

        let mut top_section = row().w_full().gap(14.0).items_start();
        if let Some(px) = qr_pixels {
            top_section = top_section.child(
                col()
                    .key("invite-qr-card")
                    .padding(10.0)
                    .radius(10.0)
                    .fill(Color::srgb_u8(255, 255, 255))
                    .border(1.0, t.hair_strong)
                    .center()
                    .child(
                        el().key("invite-qr-image")
                            .size(196.0, 196.0)
                            .pixels_fit(&px, SurfaceFit::Fit),
                    ),
            );
        }
        top_section = top_section.child(detail_col);

        let mut inv_card = col()
            .key("active-invite-card")
            .w_full()
            .padding(14.0)
            .gap(12.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.brand.alpha(0.45))
            .child(top_section);

        if inv.local {
            inv_card = inv_card.child(
                col()
                    .key("invite-local-warning")
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .radius(t.r_row)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.5))
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_start()
                            .child(icons::svg(&icons::ALERT, 14.0, t.warn))
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(
                                        text("Local-only mode (127.0.0.1) — phones can't reach this link yet. Switch access to LAN, Cloudflare Tunnel, or Tailscale above to connect from your phone.")
                                            .font(k.ty.small)
                                            .color(t.text)
                                            .wrap(),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .flex_wrap()
                            .items_center()
                            .child(icon_secondary_button(
                                &icons::GLOBE,
                                "Switch to LAN",
                                k,
                                t,
                                |st| {
                                    st.request_access_mode_switch("lan", true);
                                },
                            ))
                            .child(icon_primary_button(
                                &icons::GLOBE,
                                "Switch to Cloudflare",
                                k,
                                t,
                                |st| {
                                    st.request_access_mode_switch("cloudflare", true);
                                },
                            )),
                    ),
            );
        }

        if !inv.alternatives.is_empty() {
            let mut alts = col()
                .w_full()
                .gap(4.0)
                .child(text("LAN ALTERNATIVES").font(k.ty.small_medium).color(t.faint));
            for (idx, alt) in inv.alternatives.iter().enumerate() {
                let alt_copy = alt.clone();
                alts = alts.child(
                    row()
                        .key(format!("invite-alt-{idx}"))
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(alt).font(k.ty.mono).color(t.muted).truncate()),
                        )
                        .child(
                            row()
                                .key(format!("invite-alt-copy-{idx}"))
                                .px(8.0)
                                .py(3.5)
                                .gap(4.0)
                                .items_center()
                                .radius(t.r_control)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .hover_fill(k.c.hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                    tx.copy(alt_copy.clone());
                                    st.app.push_notice("info", "Copied LAN invite link");
                                })
                                .child(icons::svg(&icons::COPY, 11.5, t.muted))
                                .child(text("Copy").font(k.ty.small).color(t.text)),
                        ),
                );
            }
            inv_card = inv_card.child(alts);
        }

        inv_card = inv_card.child(
            row()
                .w_full()
                .justify_end()
                .child(icon_danger_button(&icons::TRASH, "Cancel invite", k, t, move |st| {
                    st.app.active_invite = None;
                    st.invite_qr_pixels = None;
                    st.send_command(BackendCommand::CancelInvite {
                        code: code_cancel.clone(),
                    });
                })),
        );

        body = body.child(inv_card);
    }

    let card = col().w_full().child(header).child(
        col()
            .key("invite-scroll")
            .w_full()
            .h(540.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "invite-modal",
        680.0,
        680.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn push_people(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let online_count = s.app.users.iter().filter(|u| u.online).count();
    let header = parity_modal_header_with_actions(
        &icons::USERS,
        t.brand,
        "People & Access",
        Some(&format!("{} people · {online_count} online", s.app.users.len())),
        vec![
            icon_secondary_button(&icons::RELOAD, "Refresh", k, t, |st| {
                st.send_command(BackendCommand::ListUsers);
            }),
            icon_primary_button(&icons::PLUS, "Create Invite", k, t, |st| {
                st.open_overlay(Overlay::Invite);
            }),
        ],
        t,
    );

    let mut sorted: Vec<&PersonSummary> = s.app.users.iter().collect();
    sorted.sort_by(|a, b| {
        b.online
            .cmp(&a.online)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner") || s.app.user.role.is_empty();
    let mut list_inner = col().w_full().padding(14.0).gap(8.0);

    if sorted.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No collaborators yet",
            "Create an invite link to bring someone else into Pi Pocket.",
            k,
            t,
        ));
    } else {
        for person in sorted {
            let is_self = person.id == s.app.user.id;
            let person_is_owner = person.role.eq_ignore_ascii_case("owner");
            let person_is_viewer = person.role.eq_ignore_ascii_case("viewer");
            let scope_text = match person.sessions.as_ref() {
                None => "All sessions".to_string(),
                Some(list) => format!("{} session(s)", list.len()),
            };
            let (role_fg, role_bg) = if person_is_owner {
                (t.brand, t.brand_soft)
            } else if person_is_viewer {
                (t.muted, t.well)
            } else {
                (t.ok, t.ok_soft)
            };

            let mut card_row = col()
                .key(format!("person-row-{}", person.id))
                .w_full()
                .padding(11.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            el().size(8.0, 8.0)
                                .radius(t.r_pill)
                                .fill(if person.online { t.ok } else { t.faint }),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(1.0)
                                .child(
                                    text(if is_self {
                                        format!("{} (you)", person.name)
                                    } else {
                                        person.name.clone()
                                    })
                                    .font(k.ty.ui_medium)
                                    .color(t.text)
                                    .truncate(),
                                )
                                .child(text(scope_text).font(k.ty.small).color(t.muted)),
                        )
                        .child(badge_pill(&person.role, role_fg, role_bg, k, t)),
                );

            if is_owner && !is_self && !person_is_owner {
                let uid_role = person.id.clone();
                let next_role = if person_is_viewer { "guest" } else { "viewer" };
                let role_btn_label = if person_is_viewer {
                    "Allow steering"
                } else {
                    "Make view only"
                };

                let mut actions = row().w_full().gap(6.0).flex_wrap().items_center().child(
                    secondary_button(role_btn_label, k, t, move |st| {
                        st.send_command(BackendCommand::UpdateUser {
                            user_id: uid_role.clone(),
                            patch: json!({ "role": next_role }),
                        });
                    }),
                );

                if person.sessions.is_some() {
                    let uid_all = person.id.clone();
                    actions = actions.child(secondary_button("Allow all sessions", k, t, move |st| {
                        st.send_command(BackendCommand::UpdateUser {
                            user_id: uid_all.clone(),
                            patch: json!({ "sessions": Value::Null }),
                        });
                    }));
                }

                let uid_rm = person.id.clone();
                actions = actions.child(el().grow(1.0)).child(icon_danger_button(
                    &icons::TRASH,
                    "Remove",
                    k,
                    t,
                    move |st| {
                        st.send_command(BackendCommand::RemoveUser {
                            user_id: uid_rm.clone(),
                        });
                    },
                ));

                card_row = card_row.child(actions);
            }

            list_inner = list_inner.child(card_row);
        }
    }

    let card = col().w_full().child(header).child(
        col()
            .key("people-scroll")
            .w_full()
            .h(420.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list_inner)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "people-modal",
        600.0,
        560.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

// ===========================================================================
// 7. Overlay::EditTags & Overlay::FilterTags (session-tags)
// ===========================================================================

fn push_edit_tags(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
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
                .scroll_bar(k),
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

fn push_filter_tags(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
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
                .scroll_bar(k),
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

// ===========================================================================
// 8. Overlay::AgyRuns & Overlay::AgyRunView (antigravity)
// ===========================================================================

fn is_agy_running(run: &AgyRunSummary) -> bool {
    matches!(
        run.status.to_ascii_lowercase().as_str(),
        "running" | "queued" | "pending" | "starting" | "active"
    ) || (run.ended_at.is_none() && run.outcome.is_empty() && run.status != "finished")
}

fn push_agy_runs(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let runs: &[AgyRunSummary] = room.map(|r| r.agy_runs.as_slice()).unwrap_or(&[]);

    let header = parity_modal_header_with_actions(
        &icons::SPARKLE,
        t.spark,
        "Antigravity Runs",
        Some(&format!("{} run(s) in session", runs.len())),
        cid.map(|id| {
            icon_secondary_button(&icons::RELOAD, "Refresh", k, t, move |st| {
                st.send_command(BackendCommand::LoadAgyRuns { conv_id: id });
            })
        })
        .into_iter()
        .collect(),
        t,
    );

    let running: Vec<&AgyRunSummary> = runs.iter().filter(|r| is_agy_running(r)).collect();
    let finished: Vec<&AgyRunSummary> = runs.iter().filter(|r| !is_agy_running(r)).collect();

    let mut list_inner = col().w_full().padding(14.0).gap(12.0);
    if cid.is_none() {
        list_inner = list_inner.child(empty_state_box(
            "No active session",
            "Open a session to inspect Antigravity runs.",
            k,
            t,
        ));
    } else if room.is_some_and(|r| r.agy_eligible == Some(false)) {
        list_inner = list_inner.child(empty_state_box(
            "Antigravity unavailable here",
            "Subagent and board conversations are not ordinary sessions.",
            k,
            t,
        ));
    } else if let Some(err) = room.and_then(|r| r.agy_error.as_deref())
        && runs.is_empty()
    {
        list_inner = list_inner.child(empty_state_box(
            "Could not load Antigravity runs",
            err,
            k,
            t,
        ));
    } else if runs.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No Antigravity runs",
            "Runs launched via the Antigravity extension appear here.",
            k,
            t,
        ));
    } else if let Some(conv_id) = cid {
        if !running.is_empty() {
            let mut grp = col().w_full().gap(6.0).child(
                text(format!("RUNNING ({})", running.len()))
                    .font(k.ty.small_medium)
                    .color(t.ok),
            );
            for run in running {
                grp = grp.child(render_agy_run_card(conv_id, run, true, k, t));
            }
            list_inner = list_inner.child(grp);
        }
        if !finished.is_empty() {
            let mut grp = col().w_full().gap(6.0).child(
                text(format!("FINISHED ({})", finished.len()))
                    .font(k.ty.small_medium)
                    .color(t.faint),
            );
            for run in finished {
                grp = grp.child(render_agy_run_card(conv_id, run, false, k, t));
            }
            list_inner = list_inner.child(grp);
        }
    }

    let card = col().w_full().child(header).child(
        col()
            .key("agy-runs-scroll")
            .w_full()
            .h(420.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list_inner)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "agy-runs",
        640.0,
        560.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn render_agy_run_card(
    conv_id: ConversationId,
    run: &AgyRunSummary,
    running: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = run
        .title
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&run.id);
    let status_lbl = if !run.status.is_empty() {
        run.status.as_str()
    } else if !run.outcome.is_empty() {
        run.outcome.as_str()
    } else if running {
        "running"
    } else {
        "finished"
    };
    let (st_fg, st_bg) = if run.error.is_some() || run.outcome.eq_ignore_ascii_case("failed") {
        (t.err, t.err_soft)
    } else if running {
        (t.ok, t.ok_soft)
    } else {
        (t.muted, t.well)
    };

    let mut meta_parts = Vec::new();
    if let Some(model) = run.model.as_deref().filter(|m| !m.is_empty()) {
        meta_parts.push(model.to_string());
    }
    meta_parts.push(format!("{} tools", run.tool_count));
    if let Some(turns) = run.turns {
        meta_parts.push(format!("{turns} turns"));
    }
    if let Some(last) = run.last_tool.as_deref().filter(|l| !l.is_empty()) {
        meta_parts.push(format!("last: {last}"));
    }

    let run_id_open = run.id.clone();
    let run_id_stop = run.id.clone();

    let mut actions = row().gap(6.0).items_center();
    if running {
        actions = actions.child(icon_danger_button(&icons::STOP, "Stop", k, t, move |st| {
            st.send_command(BackendCommand::StopAgyRun {
                conv_id,
                run_id: run_id_stop.clone(),
            });
        }));
    }
    actions = actions.child(trailing_icon_primary_button(
        "Open",
        &icons::ARROW_RIGHT,
        k,
        t,
        move |st| {
            st.agy_run_viewer = Some(AgyRunViewerState {
                conv_id,
                run_id: run_id_open.clone(),
                steps: None,
                raw_mode: false,
                raw_output: None,
                steer_draft: String::new(),
            });
            st.open_overlay(Overlay::AgyRunView);
        },
    ));

    let mut card = col()
        .key(format!("agy-run-{}", run.id))
        .w_full()
        .padding(11.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, if running { t.ok.alpha(0.38) } else { t.hair })
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(badge_pill(status_lbl, st_fg, st_bg, k, t))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
                        .child(
                            text(meta_parts.join(" · "))
                                .font(k.ty.small)
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(actions),
        );

    if let Some(err) = run.error.as_deref().filter(|e| !e.is_empty()) {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .radius(t.r_row)
                .fill(t.err_soft)
                .child(text(err).font(k.ty.small).color(t.err).wrap()),
        );
    }

    card
}

fn agy_friendly_tool_name(raw: &str) -> &str {
    match raw {
        "read_file" => "ReadFile",
        "run_command" => "Shell",
        "edit_file" => "Edit",
        "write_file" => "WriteFile",
        "manage_task" => "Task",
        "schedule" => "Schedule",
        "search_web" => "WebSearch",
        "invoke_subagent" => "Subagent",
        "update_steps" => "Plan",
        "send_message" => "Message",
        "define_subagent" => "DefineSubagent",
        "manage_subagents" => "Subagents",
        "run_workflow" => "Workflow",
        "" => "Tool",
        other => other,
    }
}

fn agy_tool_icon(raw: &str) -> &'static Icon {
    match raw {
        "run_command" | "shell" | "bash" => &icons::TERMINAL,
        "edit_file" | "write_file" => &icons::EDIT,
        "read_file" => &icons::FILE,
        "search_web" => &icons::SEARCH,
        "invoke_subagent" | "define_subagent" | "manage_subagents" => &icons::CPU,
        "update_steps" => &icons::PLAN,
        _ => &icons::TERMINAL,
    }
}

fn agy_fmt_secs(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return String::new();
    }
    if secs >= 60.0 {
        let mins = (secs / 60.0).floor() as u64;
        let rem = (secs % 60.0).round() as u64;
        format!("{mins}m{rem:02}s")
    } else if secs < 10.0 {
        format!("{secs:.1}s")
    } else {
        format!("{}s", secs.round() as u64)
    }
}

fn agy_fmt_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

fn agy_usage_total(usage: Option<&Value>) -> u64 {
    let Some(u) = usage else {
        return 0;
    };
    let as_u64 = |k: &str| {
        u.get(k)
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64)))
            .unwrap_or(0)
    };
    let total = as_u64("total");
    if total > 0 {
        total
    } else {
        as_u64("input") + as_u64("output") + as_u64("thinking") + as_u64("cacheRead")
    }
}

fn agy_value_to_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn agy_step_is_open(
    s: &DesktopState,
    step_key: &str,
    default_open: bool,
) -> bool {
    let force_closed_key = format!("!{step_key}");
    if s.agy_expanded_steps.contains(&force_closed_key) {
        false
    } else if s.agy_expanded_steps.contains(step_key) {
        true
    } else {
        s.agy_expand_all || default_open
    }
}

fn toggle_agy_step_open(st: &mut DesktopState, step_key: &str, currently_open: bool) {
    let force_closed_key = format!("!{step_key}");
    if currently_open {
        st.agy_expanded_steps.remove(step_key);
        st.agy_expanded_steps.insert(force_closed_key);
    } else {
        st.agy_expanded_steps.remove(&force_closed_key);
        st.agy_expanded_steps.insert(step_key.to_string());
    }
}

fn agy_tui_chip(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, fg.alpha(0.28))
        .fluid()
        .child(text(label).font(k.ty.mono).color(fg).truncate())
}

fn agy_tui_toolbar_btn(
    key: &str,
    icon: Option<&'static Icon>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (bg, border, fg) = if active {
        (t.brand_soft, t.brand.alpha(0.45), t.brand)
    } else {
        (t.card, t.hair_strong, t.text)
    };
    let mut btn = row()
        .key(key)
        .px(9.0)
        .py(4.5)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(if active { t.brand_soft } else { t.card_raised })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press);
    if let Some(ic) = icon {
        btn = btn.child(icons::svg(ic, 12.5, if active { t.brand } else { t.muted }));
    }
    btn.child(text(label).font(k.ty.mono).color(fg))
}

fn push_agy_run_view(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let Some(viewer) = s.agy_run_viewer.as_ref() else {
        push_agy_runs(overlays, s, k, t);
        return;
    };

    let conv_id = viewer.conv_id;
    let run_id = viewer.run_id.clone();
    let raw_mode = viewer.raw_mode;

    let session_runs = s
        .app
        .rooms
        .get(&conv_id)
        .map(|r| r.agy_runs.as_slice())
        .unwrap_or(&[]);
    let run_summary = session_runs.iter().find(|r| r.id == run_id);
    let total_runs = session_runs.len();

    let steps_resp = viewer.steps.as_ref();
    let meta = steps_resp.map(|r| &r.meta);
    let run_val = steps_resp.map(|r| &r.run);

    let run_status = run_val
        .and_then(|v| v.get("status").and_then(Value::as_str))
        .or_else(|| run_summary.map(|r| r.status.as_str()))
        .unwrap_or("");
    let run_outcome = run_val
        .and_then(|v| v.get("outcome").and_then(Value::as_str))
        .or_else(|| run_summary.map(|r| r.outcome.as_str()))
        .unwrap_or("");
    let live = matches!(run_status, "running" | "starting")
        || (run_status.is_empty() && run_summary.is_some_and(is_agy_running));

    let raw_cwd = meta
        .and_then(|m| m.get("cwd").and_then(Value::as_str))
        .filter(|c| !c.is_empty() && *c != "." && *c != "./")
        .or_else(|| run_val.and_then(|r| r.get("cwd").and_then(Value::as_str)))
        .or_else(|| run_summary.map(|r| r.cwd.as_str()))
        .unwrap_or("");
    let folder = path_basename(raw_cwd);

    let model_name = meta
        .and_then(|m| m.get("model").and_then(Value::as_str))
        .or_else(|| run_summary.and_then(|r| r.model.as_deref()))
        .filter(|m| !m.is_empty());
    let agent_name = meta
        .and_then(|m| m.get("agent").and_then(Value::as_str))
        .or_else(|| run_summary.and_then(|r| r.agent.as_deref()))
        .filter(|a| !a.is_empty());
    let mode_name = meta
        .and_then(|m| m.get("mode").and_then(Value::as_str))
        .filter(|m| !m.is_empty());

    let can_steer = live
        && steps_resp
            .and_then(|r| r.steer.get("can").and_then(Value::as_bool))
            .unwrap_or_else(|| run_summary.is_some_and(|r| r.can_steer));
    let steer_reason = steps_resp
        .and_then(|r| r.steer.get("reason").and_then(Value::as_str))
        .or_else(|| run_summary.and_then(|r| r.steer_reason.as_deref()));

    // ── Top TUI Banner (dark monospace terminal header) ─────────────────────
    let title_str = if folder.is_empty() {
        format!("agy · {run_id}")
    } else {
        format!("agy · {run_id} · {folder}/")
    };

    let mut banner_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(text("◆").font(TextStyle::new(13.0, 700.0).lh(16.0)).color(t.brand))
        .child(
            text(title_str)
                .font(TextStyle::new(13.0, 620.0).lh(17.0).mono())
                .color(t.text)
                .truncate(),
        );
    if let Some(m) = model_name {
        banner_left = banner_left.child(agy_tui_chip(m, t.brand, t.brand_soft, k, t));
    }
    if let Some(a) = agent_name {
        banner_left = banner_left.child(agy_tui_chip(a, t.spark, t.card, k, t));
    }
    if let Some(md) = mode_name {
        banner_left = banner_left.child(agy_tui_chip(md, t.link, t.card, k, t));
    }

    let all_runs_label = if total_runs > 0 {
        format!("All runs ({total_runs})")
    } else {
        "All runs".to_string()
    };

    let banner = row()
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair_strong)
        .child(banner_left)
        .child(agy_tui_toolbar_btn(
            "agy-all-runs-btn",
            Some(&icons::LAYERS),
            &all_runs_label,
            false,
            k,
            t,
            move |st| {
                st.open_overlay(Overlay::AgyRuns);
                st.send_command(BackendCommand::LoadAgyRuns { conv_id });
            },
        ))
        .child(modal_close_button("agy-view-close", t));

    // ── Scrollable Virtual TUI Feed (`h(460.0)`, dark surface `t.desk`) ─────
    let mut feed = col().w_full().min_w(0.0).padding(14.0).gap(8.0);

    if raw_mode {
        let rid_raw_load = run_id.clone();
        match viewer.raw_output.as_deref() {
            None => {
                feed = feed.child(
                    col()
                        .w_full()
                        .py(36.0)
                        .gap(10.0)
                        .center()
                        .child(
                            text("Reading raw terminal output…")
                                .font(k.ty.mono)
                                .color(t.muted),
                        )
                        .child(agy_tui_toolbar_btn(
                            "agy-raw-retry",
                            Some(&icons::RELOAD),
                            "Load raw log",
                            false,
                            k,
                            t,
                            move |st| {
                                st.send_command(BackendCommand::LoadAgyRawOutput {
                                    conv_id,
                                    run_id: rid_raw_load.clone(),
                                });
                            },
                        )),
                );
            }
            Some(raw) if raw.trim().is_empty() => {
                feed = feed.child(
                    col()
                        .w_full()
                        .py(36.0)
                        .center()
                        .child(
                            text("It printed nothing yet.")
                                .font(k.ty.mono)
                                .color(t.muted),
                        ),
                );
            }
            Some(raw) => {
                let capped = if raw.len() > 24_000 {
                    let start = raw.len() - 24_000;
                    let safe_start = raw
                        .char_indices()
                        .find(|(idx, _)| *idx >= start)
                        .map(|(idx, _)| idx)
                        .unwrap_or(0);
                    &raw[safe_start..]
                } else {
                    raw
                };
                let ansi = AnsiLog::parse(capped);
                let ansi_view = AnsiLogView::new(&ansi)
                    .plain()
                    .wrap_anywhere(true)
                    .internal_scroll(false)
                    .pad_x(10.0)
                    .pad_y(8.0)
                    .build(k);
                feed = feed.child(
                    col()
                        .key("agy-raw-well")
                        .w_full()
                        .min_w(0.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .border(1.0, t.hair_strong)
                        .child(ansi_view),
                );
            }
        }
    } else {
        match steps_resp {
            None => {
                feed = feed.child(
                    col()
                        .w_full()
                        .py(48.0)
                        .gap(6.0)
                        .center()
                        .child(text("◆ Reading the run…").font(k.ty.mono).color(t.brand))
                        .child(
                            text("Streaming steps from Antigravity CLI")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                );
            }
            Some(resp) => {
                // Opening brief block (`> ...`)
                if let Some(brief) = resp.brief.as_deref().filter(|b| !b.trim().is_empty()) {
                    let brief_long = brief.lines().count() > 3 || brief.chars().count() > 220;
                    let brief_open = s.agy_expanded_steps.contains("__brief__");
                    let shown = if brief_long && !brief_open {
                        truncate_chars(brief, 220)
                    } else {
                        brief.to_string()
                    };
                    let mut brief_col = col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text(shown).font(k.ty.mono).color(t.text).wrap());
                    if brief_long {
                        brief_col = brief_col.child(
                            el().key("agy-brief-toggle")
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(|st: &mut DesktopState| {
                                    if !st.agy_expanded_steps.remove("__brief__") {
                                        st.agy_expanded_steps.insert("__brief__".to_string());
                                    }
                                })
                                .child(
                                    text(if brief_open {
                                        "[- collapse task]"
                                    } else {
                                        "[+ expand task]"
                                    })
                                    .font(k.ty.mono)
                                    .color(t.brand),
                                ),
                        );
                    }
                    feed = feed.child(
                        row()
                            .key("agy-brief")
                            .w_full()
                            .min_w(0.0)
                            .px(10.0)
                            .py(8.0)
                            .gap(8.0)
                            .items_start()
                            .radius(t.r_row)
                            .fill(t.well)
                            .border(1.0, t.brand.alpha(0.32))
                            .child(text(">").font(k.ty.mono).color(t.brand))
                            .child(brief_col),
                    );
                }

                // Delivered steering messages
                for (si, steer) in resp
                    .steers
                    .iter()
                    .enumerate()
                    .filter(|(_, st)| st.get("delivered").and_then(Value::as_bool) == Some(true))
                {
                    feed = feed.child(render_agy_steer_line(si, steer, k, t));
                }

                // Trimmed / earlier folded summary
                if resp.gone > 0 {
                    feed = feed.child(
                        text(format!(
                            "··· oldest {}B of log trimmed",
                            agy_fmt_tokens(resp.gone)
                        ))
                        .font(k.ty.mono)
                        .color(t.faint),
                    );
                }
                if let Some(earlier) = resp.earlier.as_ref() {
                    let count = earlier.get("count").and_then(Value::as_u64).unwrap_or(0);
                    let summary = earlier
                        .get("summary")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if count > 0 {
                        let rid_full = run_id.clone();
                        feed = feed.child(
                            row()
                                .key("agy-earlier-fold")
                                .w_full()
                                .px(10.0)
                                .py(6.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_row)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .hover_fill(t.card)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.send_command(BackendCommand::LoadAgySteps {
                                        conv_id,
                                        run_id: rid_full.clone(),
                                        since: 0,
                                        r#gen: String::new(),
                                        tail: 0,
                                    });
                                })
                                .child(
                                    text(format!(
                                        "··· {count} earlier steps ({summary}) · load all"
                                    ))
                                    .font(k.ty.mono)
                                    .color(t.muted),
                                ),
                        );
                    }
                }

                // Find newest plan key (defaults open like run-view.js)
                let newest_plan_key: Option<String> = resp
                    .steps
                    .iter()
                    .rev()
                    .find(|st| {
                        st.get("kind")
                            .or_else(|| st.get("type"))
                            .and_then(Value::as_str)
                            == Some("plan")
                    })
                    .and_then(|st| st.get("key").and_then(Value::as_str))
                    .map(String::from);

                if resp.steps.is_empty() {
                    feed = feed.child(
                        col()
                            .w_full()
                            .py(28.0)
                            .center()
                            .child(
                                text(if live {
                                    "Waiting for first step from Antigravity…"
                                } else {
                                    "No steps recorded for this run."
                                })
                                .font(k.ty.mono)
                                .color(t.muted),
                            ),
                    );
                } else {
                    for (idx, step) in resp.steps.iter().enumerate() {
                        if let Some(el_step) = render_agy_tui_step(
                            s,
                            conv_id,
                            &run_id,
                            idx,
                            step,
                            live,
                            newest_plan_key.as_deref(),
                            k,
                            t,
                        ) {
                            feed = feed.child(el_step);
                        }
                    }
                }

                // Queued (not yet delivered) steering messages
                for (si, steer) in resp
                    .steers
                    .iter()
                    .enumerate()
                    .filter(|(_, st)| st.get("delivered").and_then(Value::as_bool) != Some(true))
                {
                    feed = feed.child(render_agy_steer_line(si + 1000, steer, k, t));
                }

                // Live thinking indicator when no non-user step is currently ACTIVE
                let has_active_step = resp.steps.iter().any(|st| {
                    st.get("state").and_then(Value::as_str) == Some("ACTIVE")
                        && st
                            .get("kind")
                            .and_then(Value::as_str)
                            .is_some_and(|k_str| k_str != "user" && k_str != "system")
                });
                if live && !has_active_step {
                    feed = feed.child(
                        row()
                            .key("agy-thinking-line")
                            .w_full()
                            .px(6.0)
                            .py(4.0)
                            .gap(6.0)
                            .items_center()
                            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.spark))
                            .child(text("Thinking…").font(k.ty.mono).color(t.spark)),
                    );
                }

                // Final agy-report card OR ended/error box
                let result = resp.meta.get("result");
                let result_status = result
                    .and_then(|r| r.get("status").and_then(Value::as_str))
                    .unwrap_or("");
                let finished_reason = result
                    .and_then(|r| r.get("finishedReason").and_then(Value::as_str))
                    .filter(|s| !s.is_empty());
                let has_report = resp.meta.get("report").is_some_and(|v| !v.is_null());
                let is_success = result_status == "SUCCESS" && finished_reason.is_none();

                if has_report || (!live && is_success && result.is_some()) {
                    feed = feed.child(render_agy_report_card(
                        &resp.meta,
                        run_outcome,
                        k,
                        t,
                    ));
                } else if !live
                    && (result_status == "ERROR"
                        || finished_reason.is_some()
                        || run_status == "stopped"
                        || (result.is_some() && !is_success))
                {
                    let rid_raw_err = run_id.clone();
                    feed = feed.child(render_agy_ended_box(
                        &resp.meta,
                        run_status,
                        run_outcome,
                        conv_id,
                        rid_raw_err,
                        k,
                        t,
                    ));
                }
            }
        }
    }

    let terminal_screen = col()
        .key("agy-steps-scroll")
        .w_full()
        .h(460.0)
        .min_h(0.0)
        .fill(t.desk)
        .scroll(ScrollSpec::default())
        .child(feed)
        .scroll_bar(k);

    // ── Bottom Steering Prompt ──────────────────────────────────────────────
    let steer_bar = if can_steer {
        let steer_key = format!("{EDIT_PREFIX}agy_steer:{run_id}");
        let fallback_edit = TextEdit::new(&viewer.steer_draft);
        let edit_ref = s
            .surface_text_edits
            .get(&steer_key)
            .unwrap_or(&fallback_edit);
        let init_steer = viewer.steer_draft.clone();
        let sk_edit = steer_key.clone();
        let sk_change = steer_key.clone();
        let sk_submit = steer_key.clone();
        let sk_btn = steer_key.clone();
        let rid_sub = run_id.clone();
        let rid_btn = run_id.clone();

        let steer_input = TextInput::new(edit_ref)
            .placeholder("Send a steering update to Antigravity…")
            .width(None)
            .on_edit(move |st: &mut DesktopState| {
                st.surface_text_edits
                    .entry(sk_edit.clone())
                    .or_insert_with(|| TextEdit::new(&init_steer))
            })
            .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                if let Some(ed) = st.surface_text_edits.get(&sk_change)
                    && let Some(v) = st.agy_run_viewer.as_mut()
                {
                    v.steer_draft = ed.text.clone();
                }
            })
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                submit_agy_steer(st, conv_id, &rid_sub, &sk_submit);
            })
            .build(k);

        row()
            .w_full()
            .px(14.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .fill(t.well)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair_strong)
            .child(
                text(">")
                    .font(TextStyle::new(14.0, 700.0).lh(18.0).mono())
                    .color(t.brand),
            )
            .child(el().grow(1.0).min_w(0.0).child(steer_input))
            .child(icon_primary_button(&icons::SEND, "Send", k, t, move |st| {
                submit_agy_steer(st, conv_id, &rid_btn, &sk_btn);
            }))
    } else {
        let hint = if live {
            steer_reason.unwrap_or("Steer is not open for this run.")
        } else {
            "Ask Pi to resume this run."
        };
        row()
            .w_full()
            .px(14.0)
            .py(7.0)
            .gap(8.0)
            .items_center()
            .fill(t.well)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(text(">").font(k.ty.mono).color(t.faint))
            .child(text(hint).font(k.ty.mono).color(t.faint).truncate())
    };

    // ── Bottom TUI Status & Toolbar ─────────────────────────────────────────
    let active_step_label: Option<String> = steps_resp.and_then(|resp| {
        resp.steps.iter().rev().find_map(|st| {
            if st.get("state").and_then(Value::as_str) != Some("ACTIVE") {
                return None;
            }
            let kind = st.get("kind").and_then(Value::as_str).unwrap_or("");
            match kind {
                "text" => Some("writing response".to_string()),
                "tool" => {
                    let nm = st
                        .get("name")
                        .and_then(Value::as_str)
                        .map(agy_friendly_tool_name)
                        .unwrap_or("tool");
                    Some(nm.to_string())
                }
                "subagent" => Some("subagent".to_string()),
                _ => None,
            }
        })
    });

    let result_obj = meta.and_then(|m| m.get("result"));
    let result_st = result_obj
        .and_then(|r| r.get("status").and_then(Value::as_str))
        .unwrap_or("");
    let (status_dot, status_text, status_fg) = if live {
        if let Some(act) = active_step_label {
            ("●", format!("running · {act}"), t.warn)
        } else {
            ("●", "running · thinking".to_string(), t.spark)
        }
    } else if result_st == "ERROR"
        || result_obj
            .and_then(|r| r.get("finishedReason").and_then(Value::as_str))
            .is_some_and(|s| !s.is_empty())
    {
        ("✗", "error".to_string(), t.err)
    } else if run_status == "stopped" {
        ("■", "stopped".to_string(), t.warn)
    } else if result_st == "SUCCESS" || run_status == "exited" {
        ("✓", "exited".to_string(), t.ok)
    } else if !run_outcome.is_empty() {
        ("·", run_outcome.to_string(), t.muted)
    } else {
        ("·", "idle".to_string(), t.muted)
    };

    let step_count = meta
        .and_then(|m| m.get("steps").and_then(Value::as_u64))
        .unwrap_or_else(|| steps_resp.map(|r| r.steps.len() as u64).unwrap_or(0));
    let tool_count = steps_resp
        .map(|r| {
            r.steps
                .iter()
                .filter(|st| st.get("kind").and_then(Value::as_str) == Some("tool"))
                .count() as u64
        })
        .unwrap_or_else(|| run_summary.map(|r| u64::from(r.tool_count)).unwrap_or(0));
    let turns_count = result_obj
        .and_then(|r| r.get("turns").and_then(Value::as_u64))
        .or_else(|| run_summary.and_then(|r| r.turns.map(u64::from)));
    let total_tok = agy_usage_total(meta.and_then(|m| m.get("usage")))
        .max(agy_usage_total(result_obj.and_then(|r| r.get("usage"))));

    let mut status_bits = vec![format!("{step_count} steps"), format!("{tool_count} tools")];
    if let Some(turns) = turns_count
        && turns > 0
    {
        status_bits.push(format!("{turns} {}", if turns == 1 { "turn" } else { "turns" }));
    }
    if total_tok > 0 {
        status_bits.push(format!("{} tok", agy_fmt_tokens(total_tok)));
    }

    let status_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            text(format!("{status_dot} {status_text}"))
                .font(TextStyle::new(12.0, 600.0).lh(16.0).mono())
                .color(status_fg)
                .truncate(),
        )
        .child(
            text(status_bits.join(" · "))
                .font(k.ty.mono)
                .color(t.muted)
                .truncate(),
        );

    let rid_raw_toggle = run_id.clone();
    let rid_refresh = run_id.clone();
    let rid_stop = run_id.clone();

    let mut toolbar_right = row().gap(6.0).items_center();

    // Steps / Raw toggle (auto-loads raw output when entering Raw mode)
    toolbar_right = toolbar_right.child(agy_tui_toolbar_btn(
        "agy-toggle-raw",
        Some(&icons::TERMINAL),
        if raw_mode { "Steps" } else { "Raw" },
        raw_mode,
        k,
        t,
        move |st| {
            let mut should_load_raw = false;
            if let Some(v) = st.agy_run_viewer.as_mut() {
                v.raw_mode = !v.raw_mode;
                if v.raw_mode {
                    should_load_raw = true;
                }
            }
            if should_load_raw {
                st.send_command(BackendCommand::LoadAgyRawOutput {
                    conv_id,
                    run_id: rid_raw_toggle.clone(),
                });
            }
        },
    ));

    // Expand all / Collapse toggle
    if !raw_mode {
        toolbar_right = toolbar_right.child(agy_tui_toolbar_btn(
            "agy-toggle-expand",
            None,
            if s.agy_expand_all {
                "Collapse"
            } else {
                "Expand all"
            },
            s.agy_expand_all,
            k,
            t,
            |st| {
                st.agy_expand_all = !st.agy_expand_all;
                st.agy_expanded_steps.clear();
            },
        ));
    }

    // Refresh
    toolbar_right = toolbar_right.child(agy_tui_toolbar_btn(
        "agy-refresh-btn",
        Some(&icons::RELOAD),
        "Refresh",
        false,
        k,
        t,
        move |st| {
            st.send_command(BackendCommand::LoadAgySteps {
                conv_id,
                run_id: rid_refresh.clone(),
                since: 0,
                r#gen: String::new(),
                tail: 300,
            });
            if st.agy_run_viewer.as_ref().is_some_and(|v| v.raw_mode) {
                st.send_command(BackendCommand::LoadAgyRawOutput {
                    conv_id,
                    run_id: rid_refresh.clone(),
                });
            }
        },
    ));

    // Two-step Stop -> Confirm Stop / Keep when live
    if live {
        if s.agy_stop_armed {
            toolbar_right = toolbar_right
                .child(icon_danger_button(
                    &icons::STOP,
                    "Confirm Stop",
                    k,
                    t,
                    move |st| {
                        st.agy_stop_armed = false;
                        st.send_command(BackendCommand::StopAgyRun {
                            conv_id,
                            run_id: rid_stop.clone(),
                        });
                        st.app.push_notice("info", format!("Stopped Antigravity run {rid_stop}."));
                    },
                ))
                .child(agy_tui_toolbar_btn(
                    "agy-stop-keep",
                    None,
                    "Keep",
                    false,
                    k,
                    t,
                    |st| {
                        st.agy_stop_armed = false;
                    },
                ));
        } else {
            toolbar_right = toolbar_right.child(icon_danger_button(
                &icons::STOP,
                "Stop",
                k,
                t,
                |st| {
                    st.agy_stop_armed = true;
                },
            ));
        }
    }

    let status_toolbar = row()
        .w_full()
        .px(14.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair_strong)
        .child(status_left)
        .child(toolbar_right);

    let card = col()
        .w_full()
        .fill(t.desk)
        .child(banner)
        .child(terminal_screen)
        .child(steer_bar)
        .child(status_toolbar);

    push_modal(
        overlays,
        "agy-run-view",
        880.0,
        680.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn submit_agy_steer(st: &mut DesktopState, conv_id: ConversationId, run_id: &str, key: &str) {
    let msg = st
        .surface_text_edits
        .get(key)
        .map(|e| e.text.trim().to_string())
        .or_else(|| {
            st.agy_run_viewer
                .as_ref()
                .map(|v| v.steer_draft.trim().to_string())
        })
        .unwrap_or_default();
    if msg.is_empty() {
        return;
    }
    if let Some(ed) = st.surface_text_edits.get_mut(key) {
        ed.clear();
    }
    if let Some(v) = st.agy_run_viewer.as_mut() {
        v.steer_draft.clear();
    }
    st.send_command(BackendCommand::SteerAgyRun {
        conv_id,
        run_id: run_id.to_string(),
        message: msg,
    });
    st.app
        .push_notice("info", "Queued: Antigravity receives it before its next model call.");
}

fn render_agy_steer_line(idx: usize, steer: &Value, k: &Kit, t: &PocketTokens) -> El {
    let from = match steer.get("from").and_then(Value::as_str) {
        Some("owner") => "you",
        Some(other) if !other.is_empty() => other,
        _ => "Pi",
    };
    let delivered = steer.get("delivered").and_then(Value::as_bool) == Some(true);
    let msg = steer
        .get("message")
        .or_else(|| steer.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let badge_fg = if delivered { t.ok } else { t.warn };
    let badge_bg = if delivered { t.ok_soft } else { t.warn_soft };
    let badge_lbl = if delivered { "delivered" } else { "queued" };

    row()
        .key(format!("agy-steer-{idx}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_start()
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.link.alpha(0.35))
        .child(text(">").font(k.ty.mono).color(t.link))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(text(format!("steer · {from}")).font(k.ty.mono).color(t.link).truncate())
                        .child(agy_tui_chip(badge_lbl, badge_fg, badge_bg, k, t)),
                )
                .child(text(msg).font(k.ty.mono).color(t.text).wrap()),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_agy_tui_step(
    s: &DesktopState,
    conv_id: ConversationId,
    run_id: &str,
    idx: usize,
    step: &Value,
    live: bool,
    newest_plan_key: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let kind = step
        .get("kind")
        .or_else(|| step.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("step");
    let step_key = step
        .get("key")
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or_else(|| format!("step-{idx}"));

    match kind {
        "text" => Some(render_agy_text_step(idx, &step_key, step, k, t)),
        "tool" | "tool_call" | "toolcall" => Some(render_agy_tool_step(
            s, conv_id, run_id, idx, &step_key, step, live, k, t,
        )),
        "plan" => {
            let default_open = newest_plan_key == Some(step_key.as_str());
            Some(render_agy_plan_step(
                s,
                idx,
                &step_key,
                step,
                default_open,
                k,
                t,
            ))
        }
        "subagent" | "agent" => Some(render_agy_subagent_step(s, idx, &step_key, step, k, t)),
        "user" => {
            if step.get("opening").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let msg = step
                .get("text")
                .or_else(|| step.get("message"))
                .and_then(Value::as_str)
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("input delivered");
            Some(
                row()
                    .key(format!("agy-user-{idx}-{step_key}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.link.alpha(0.3))
                    .child(text("›").font(k.ty.mono).color(t.link))
                    .child(text(msg).font(k.ty.mono).color(t.link).flow()),
            )
        }
        "checkpoint" => {
            let secs = step
                .get("seconds")
                .and_then(Value::as_f64)
                .map(agy_fmt_secs)
                .filter(|s| !s.is_empty());
            let label = match secs {
                Some(sec) => format!("⟲ context compacted · {sec}"),
                None => "⟲ context compacted".to_string(),
            };
            Some(
                row()
                    .key(format!("agy-ckpt-{idx}-{step_key}"))
                    .w_full()
                    .px(8.0)
                    .py(3.0)
                    .child(text(label).font(k.ty.mono).color(t.faint)),
            )
        }
        "notice" => {
            let msg = step.get("text").and_then(Value::as_str).unwrap_or("");
            if msg.is_empty() {
                return None;
            }
            Some(
                row()
                    .key(format!("agy-notice-{idx}-{step_key}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(6.0)
                    .radius(t.r_row)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.35))
                    .child(text("!").font(k.ty.mono).color(t.warn))
                    .child(text(msg).font(k.ty.mono).color(t.warn).flow()),
            )
        }
        "system" => None,
        _ => {
            let body = step
                .get("text")
                .or_else(|| step.get("summary"))
                .or_else(|| step.get("output"))
                .and_then(Value::as_str)
                .map(|s| truncate_chars(s, 300))
                .unwrap_or_else(|| truncate_chars(&step.to_string(), 240));
            Some(
                row()
                    .key(format!("agy-other-{idx}-{step_key}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(agy_tui_chip(kind, t.muted, t.well, k, t))
                    .child(text(body).font(k.ty.mono).color(t.body).flow()),
            )
        }
    }
}

fn render_agy_text_step(
    idx: usize,
    step_key: &str,
    step: &Value,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let state = step.get("state").and_then(Value::as_str).unwrap_or("DONE");
    let thinking = step.get("thinking").and_then(Value::as_u64).unwrap_or(0);
    let secs = step.get("seconds").and_then(Value::as_f64);
    let body = step.get("text").and_then(Value::as_str).unwrap_or("");
    let has_report = step.get("hasReport").and_then(Value::as_bool) == Some(true);

    let mut wrap = col()
        .key(format!("agy-text-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .gap(4.0);

    if state != "ACTIVE" && thinking > 0 {
        let sec_str = secs.map(agy_fmt_secs).unwrap_or_default();
        let thought_lbl = if sec_str.is_empty() {
            format!("✻ Thought · {} tok", agy_fmt_tokens(thinking))
        } else {
            format!("✻ Thought for {sec_str} · {} tok", agy_fmt_tokens(thinking))
        };
        wrap = wrap.child(
            row()
                .px(6.0)
                .child(text(thought_lbl).font(k.ty.mono).color(t.spark.alpha(0.85))),
        );
    }

    if !body.trim().is_empty() {
        let md = Markdown::new(body)
            .key(format!("agy-md-{idx}-{step_key}"))
            .selectable(true)
            .wrap_anywhere(true)
            .build(k);
        wrap = wrap.child(
            row()
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(6.0)
                .gap(8.0)
                .items_start()
                .child(text("✦").font(k.ty.mono).color(t.brand))
                .child(col().grow(1.0).min_w(0.0).child(md)),
        );
    }

    if has_report {
        wrap = wrap.child(
            row()
                .px(22.0)
                .child(text("⎿ agy-report below").font(k.ty.mono).color(t.faint)),
        );
    }

    wrap
}

#[allow(clippy::too_many_arguments)]
fn render_agy_tool_step(
    s: &DesktopState,
    conv_id: ConversationId,
    run_id: &str,
    idx: usize,
    step_key: &str,
    step: &Value,
    live: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let raw_name = step
        .get("name")
        .or_else(|| step.get("tool"))
        .and_then(Value::as_str)
        .unwrap_or("tool");
    let display_name = agy_friendly_tool_name(raw_name);
    let icon = agy_tool_icon(raw_name);
    let state = step.get("state").and_then(Value::as_str).unwrap_or("DONE");
    let is_active = state == "ACTIVE";
    let detail = step
        .get("detail")
        .or_else(|| step.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let path = step.get("path").and_then(Value::as_str).filter(|p| !p.is_empty());
    let secs = step
        .get("seconds")
        .and_then(Value::as_f64)
        .map(agy_fmt_secs)
        .filter(|s| !s.is_empty());
    let exit_code = step.get("exit").and_then(Value::as_i64);
    let error = step
        .get("error")
        .and_then(Value::as_str)
        .filter(|e| !e.trim().is_empty());
    let output = step
        .get("output")
        .and_then(Value::as_str)
        .filter(|o| !o.trim().is_empty());

    let open = agy_step_is_open(s, step_key, is_active);

    let (st_fg, st_bg) = match state {
        "ACTIVE" => (t.warn, t.warn_soft),
        "ERROR" => (t.err, t.err_soft),
        "STOPPED" => (t.warn, t.warn_soft),
        _ => (t.ok, t.ok_soft),
    };

    let key_for_toggle = step_key.to_string();
    let mut header = row()
        .key(format!("agy-tool-hdr-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(7.0)
        .items_center()
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            toggle_agy_step_open(st, &key_for_toggle, open);
        })
        .child(icons::svg(
            if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.0,
            t.faint,
        ))
        .child(icons::svg(icon, 13.0, if is_active { t.warn } else { t.link }))
        .child(
            text(display_name)
                .font(TextStyle::new(12.0, 620.0).lh(16.0).mono())
                .color(t.text)
                .truncate(),
        )
        .child(
            text(detail)
                .font(k.ty.mono)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if let Some(code) = exit_code {
        let (efg, ebg) = if code == 0 {
            (t.ok, t.ok_soft)
        } else {
            (t.err, t.err_soft)
        };
        header = header.child(agy_tui_chip(&format!("exit {code}"), efg, ebg, k, t));
    }
    if let Some(sec) = secs {
        header = header.child(text(sec).font(k.ty.mono).color(t.faint));
    }
    header = header.child(agy_tui_chip(state, st_fg, st_bg, k, t));

    let mut block = col()
        .key(format!("agy-tool-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(
            1.0,
            if is_active {
                t.warn.alpha(0.45)
            } else if state == "ERROR" {
                t.err.alpha(0.4)
            } else {
                t.hair
            },
        )
        .child(header);

    if !open
        && let Some(err) = error
    {
        block = block.child(
            row()
                .w_full()
                .px(12.0)
                .pb(7.0)
                .child(
                    text(format!("⎿ {}", truncate_chars(err, 180)))
                        .font(k.ty.mono)
                        .color(t.err)
                        .flow(),
                ),
        );
    }

    if open {
        let mut body = col()
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .pb(10.0)
            .pt(6.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

        // CommandLine or structured args
        if let Some(cmd) = step
            .get("args")
            .and_then(|a| a.get("CommandLine"))
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
        {
            body = body.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .px(8.0)
                    .py(5.0)
                    .gap(6.0)
                    .radius(t.r_control)
                    .fill(t.well)
                    .child(text("$").font(k.ty.mono).color(t.ok))
                    .child(text(cmd).font(k.ty.mono).color(t.text).flow()),
            );
        } else if let Some(args_obj) = step.get("args").and_then(Value::as_object) {
            let mut arg_lines = col().w_full().min_w(0.0).gap(2.0);
            let mut any_arg = false;
            for (ak, av) in args_obj {
                let val_str = agy_value_to_string(Some(av));
                if path.is_some_and(|p| p == val_str) || val_str.is_empty() {
                    continue;
                }
                any_arg = true;
                arg_lines = arg_lines.child(
                    text(format!("{ak}: {}", truncate_chars(&val_str, 240)))
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap(),
                );
            }
            if any_arg {
                body = body.child(arg_lines);
            }
        }

        if is_active && live {
            body = body.child(
                text("● Running… (output arrives when it ends)")
                    .font(k.ty.mono)
                    .color(t.warn),
            );
        }

        if let Some(out) = output {
            let clipped_out = truncate_chars(out, 4000);
            body = body.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(t.r_control)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text(clipped_out).font(k.ty.mono).color(t.body).wrap()),
            );
        }

        if let Some(err) = error {
            body = body.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(7.0)
                    .radius(t.r_control)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.35))
                    .child(text(format!("✗ {err}")).font(k.ty.mono).color(t.err).wrap()),
            );
        }

        // On-demand git diff for edit_file / write_file
        let is_edit = matches!(raw_name, "edit_file" | "write_file");
        if is_edit && let Some(file_path) = path {
            let p_owned = file_path.to_string();
            let rid_diff = run_id.to_string();
            if let Some(diff_raw) = s.agy_step_diffs.get(file_path) {
                body = body.child(render_agy_inline_diff(
                    conv_id,
                    rid_diff,
                    p_owned,
                    diff_raw,
                    k,
                    t,
                ));
            } else {
                body = body.child(
                    row().child(agy_tui_toolbar_btn(
                        &format!("agy-diff-btn-{idx}-{step_key}"),
                        Some(&icons::DIFF),
                        "Diff",
                        false,
                        k,
                        t,
                        move |st| {
                            st.send_command(BackendCommand::LoadAgyDiff {
                                conv_id,
                                run_id: rid_diff.clone(),
                                path: p_owned.clone(),
                            });
                        },
                    )),
                );
            }
        }

        block = block.child(body);
    }

    block
}

fn render_agy_inline_diff(
    conv_id: ConversationId,
    run_id: String,
    path: String,
    diff_raw: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut box_el = col()
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(2.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair_strong);

    if let Some(info) = diff_raw.strip_prefix("#info:") {
        box_el = box_el.child(text(info).font(k.ty.mono).color(t.muted));
    } else {
        let all_lines: Vec<&str> = diff_raw.lines().collect();
        let first_hunk = all_lines
            .iter()
            .position(|l| l.starts_with("@@"))
            .unwrap_or(0);
        let slice = &all_lines[first_hunk..];
        let max_lines = 120;
        for line in slice.iter().take(max_lines) {
            let (fg, bg) = if line.starts_with('+') && !line.starts_with("+++") {
                (t.ok, t.ok_soft)
            } else if line.starts_with('-') && !line.starts_with("---") {
                (t.err, t.err_soft)
            } else if line.starts_with("@@") {
                (t.link, Color::TRANSPARENT)
            } else {
                (t.muted, Color::TRANSPARENT)
            };
            box_el = box_el.child(
                el().w_full()
                    .min_w(0.0)
                    .px(4.0)
                    .py(1.0)
                    .fill(bg)
                    .child(text(*line).font(k.ty.mono).color(fg).flow()),
            );
        }
        if slice.len() > max_lines {
            box_el = box_el.child(
                text(format!("… {} more diff lines omitted", slice.len() - max_lines))
                    .font(k.ty.mono)
                    .color(t.faint),
            );
        }
    }

    let p_reload = path.clone();
    let rid_reload = run_id;
    box_el.child(
        row()
            .pt(4.0)
            .justify_between()
            .items_center()
            .child(
                text("Working tree vs HEAD")
                    .font(k.ty.mono)
                    .color(t.faint),
            )
            .child(agy_tui_toolbar_btn(
                &format!("agy-diff-reload-{path}"),
                Some(&icons::RELOAD),
                "Reload diff",
                false,
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::LoadAgyDiff {
                        conv_id,
                        run_id: rid_reload.clone(),
                        path: p_reload.clone(),
                    });
                },
            )),
    )
}

fn render_agy_plan_step(
    s: &DesktopState,
    idx: usize,
    step_key: &str,
    step: &Value,
    default_open: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let items = step
        .get("plan")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let done_count = items
        .iter()
        .filter(|it| {
            matches!(
                it.get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "done" | "completed" | "complete"
            )
        })
        .count();

    let open = agy_step_is_open(s, step_key, default_open);
    let key_for_toggle = step_key.to_string();

    let header = row()
        .key(format!("agy-plan-hdr-{idx}-{step_key}"))
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(7.0)
        .items_center()
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            toggle_agy_step_open(st, &key_for_toggle, open);
        })
        .child(icons::svg(
            if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.0,
            t.faint,
        ))
        .child(icons::svg(&icons::PLAN, 13.0, t.spark))
        .child(
            text("Plan")
                .font(TextStyle::new(12.0, 620.0).lh(16.0).mono())
                .color(t.text),
        )
        .child(
            text(format!("{done_count}/{} done", items.len()))
                .font(k.ty.mono)
                .color(t.muted)
                .grow(1.0),
        )
        .child(agy_tui_chip("PLAN", t.spark, t.well, k, t));

    let mut card = col()
        .key(format!("agy-plan-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.spark.alpha(0.32))
        .child(header);

    if open {
        let mut checklist = col()
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .gap(4.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
        for item in items {
            let status = item
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("pending")
                .to_ascii_lowercase();
            let title = item.get("title").and_then(Value::as_str).unwrap_or("");
            let (glyph, g_color, t_color) = match status.as_str() {
                "done" | "completed" | "complete" => ("✓", t.ok, t.muted),
                "in_progress" => ("◼", t.warn, t.text),
                "skipped" | "cancelled" | "canceled" => ("⊘", t.faint, t.faint),
                "failed" | "error" => ("✗", t.err, t.err),
                _ => ("◻", t.muted, t.body),
            };
            checklist = checklist.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(7.0)
                    .items_start()
                    .child(text(glyph).font(k.ty.mono).color(g_color))
                    .child(text(title).font(k.ty.mono).color(t_color).flow()),
            );
        }
        card = card.child(checklist);
    }

    card
}

fn render_agy_subagent_step(
    s: &DesktopState,
    idx: usize,
    step_key: &str,
    step: &Value,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let state = step.get("state").and_then(Value::as_str).unwrap_or("DONE");
    let detail = step.get("detail").and_then(Value::as_str).unwrap_or("");
    let secs = step
        .get("seconds")
        .and_then(Value::as_f64)
        .map(agy_fmt_secs)
        .filter(|s| !s.is_empty());
    let agents = step
        .get("agents")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let open = agy_step_is_open(s, step_key, state == "ACTIVE");
    let key_for_toggle = step_key.to_string();

    let (st_fg, st_bg) = match state {
        "ACTIVE" => (t.warn, t.warn_soft),
        "ERROR" => (t.err, t.err_soft),
        _ => (t.brand, t.brand_soft),
    };

    let mut header = row()
        .key(format!("agy-sub-hdr-{idx}-{step_key}"))
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(7.0)
        .items_center()
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            toggle_agy_step_open(st, &key_for_toggle, open);
        })
        .child(icons::svg(
            if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.0,
            t.faint,
        ))
        .child(icons::svg(&icons::CPU, 13.0, t.brand))
        .child(
            text("Subagent")
                .font(TextStyle::new(12.0, 620.0).lh(16.0).mono())
                .color(t.text),
        )
        .child(
            text(detail)
                .font(k.ty.mono)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if let Some(sec) = secs {
        header = header.child(text(sec).font(k.ty.mono).color(t.faint));
    }
    header = header.child(agy_tui_chip(state, st_fg, st_bg, k, t));

    let mut card = col()
        .key(format!("agy-sub-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.brand.alpha(0.3))
        .child(header);

    if open {
        let mut body = col()
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
        for agent in agents {
            let role = agent.get("role").and_then(Value::as_str).unwrap_or("");
            let atype = agent.get("type").and_then(Value::as_str).unwrap_or("");
            let prompt = agent.get("prompt").and_then(Value::as_str).unwrap_or("");
            let heading = match (atype.is_empty(), role.is_empty()) {
                (false, false) => format!("{atype} · {role}"),
                (false, true) => atype.to_string(),
                (true, false) => role.to_string(),
                (true, true) => "subagent".to_string(),
            };
            let mut sub_col = col()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(text(heading).font(k.ty.mono).color(t.text));
            if !prompt.is_empty() {
                sub_col = sub_col.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .px(8.0)
                        .py(6.0)
                        .radius(t.r_control)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            text(truncate_chars(prompt, 1200))
                                .font(k.ty.mono)
                                .color(t.body)
                                .wrap(),
                        ),
                );
            }
            body = body.child(sub_col);
        }
        card = card.child(body);
    }

    card
}

fn render_agy_report_card(
    meta: &Value,
    run_outcome: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let report = meta.get("report");
    let result = meta.get("result");
    let report_status = report
        .and_then(|r| r.get("status").and_then(Value::as_str))
        .or_else(|| result.and_then(|r| r.get("status").and_then(Value::as_str)))
        .filter(|s| !s.is_empty())
        .unwrap_or(if run_outcome.is_empty() {
            "completed"
        } else {
            run_outcome
        });
    let is_bad = matches!(report_status, "failed" | "blocked")
        || result.and_then(|r| r.get("status").and_then(Value::as_str)) == Some("ERROR");
    let accent = if is_bad { t.err } else { t.ok };
    let border = if is_bad {
        t.err.alpha(0.45)
    } else {
        t.ok.alpha(0.42)
    };

    let mut card = col()
        .key("agy-report-card")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, border)
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text(format!("agy-report · {report_status}"))
                        .font(TextStyle::new(12.5, 680.0).lh(16.0).mono())
                        .color(accent),
                ),
        );

    if let Some(summary) = report
        .and_then(|r| r.get("summary").and_then(Value::as_str))
        .filter(|s| !s.is_empty())
    {
        card = card.child(text(summary).font(k.ty.mono).color(t.text).wrap());
    }

    if let Some(files) = report
        .and_then(|r| r.get("files_changed").and_then(Value::as_array))
        .filter(|a| !a.is_empty())
    {
        let mut sec = col().w_full().min_w(0.0).gap(3.0).child(
            text("files_changed")
                .font(TextStyle::new(11.0, 620.0).lh(15.0).mono())
                .color(t.muted),
        );
        for f in files {
            let fpath = f
                .get("path")
                .and_then(Value::as_str)
                .or_else(|| f.as_str())
                .unwrap_or("");
            let change = f.get("change").and_then(Value::as_str).unwrap_or("");
            let line = if change.is_empty() {
                format!("• {fpath}")
            } else {
                format!("• {fpath} — {change}")
            };
            sec = sec.child(text(line).font(k.ty.mono).color(t.link).wrap());
        }
        card = card.child(sec);
    }

    if let Some(checks) = report
        .and_then(|r| r.get("verification").and_then(Value::as_array))
        .filter(|a| !a.is_empty())
    {
        let mut sec = col().w_full().min_w(0.0).gap(3.0).child(
            text("verification")
                .font(TextStyle::new(11.0, 620.0).lh(15.0).mono())
                .color(t.muted),
        );
        for chk in checks {
            let exit_code = chk.get("exit_code").and_then(Value::as_i64);
            let ok = exit_code.is_none() || exit_code == Some(0);
            let claim = agy_value_to_string(chk.get("claim"));
            let cmd = chk.get("command").and_then(Value::as_str).unwrap_or("");
            let glyph = if ok { "✓" } else { "✗" };
            let mut chk_col = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(claim).font(k.ty.mono).color(t.text).wrap());
            if !cmd.is_empty() {
                let code_lbl = exit_code
                    .map(|c| format!(" (exit {c})"))
                    .unwrap_or_default();
                chk_col = chk_col.child(
                    text(format!("$ {cmd}{code_lbl}"))
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap(),
                );
            }
            sec = sec.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .items_start()
                    .child(text(glyph).font(k.ty.mono).color(if ok { t.ok } else { t.err }))
                    .child(chk_col),
            );
        }
        card = card.child(sec);
    }

    if let Some(decisions) = report
        .and_then(|r| r.get("decisions_needed").and_then(Value::as_array))
        .filter(|a| !a.is_empty())
    {
        let mut sec = col().w_full().min_w(0.0).gap(3.0).child(
            text("decisions_needed")
                .font(TextStyle::new(11.0, 620.0).lh(15.0).mono())
                .color(t.muted),
        );
        for d in decisions {
            let q = d
                .get("question")
                .and_then(Value::as_str)
                .or_else(|| d.as_str())
                .unwrap_or("");
            sec = sec.child(text(format!("? {q}")).font(k.ty.mono).color(t.warn).wrap());
        }
        card = card.child(sec);
    }

    if let Some(err) = meta
        .get("reportError")
        .and_then(Value::as_str)
        .filter(|e| !e.is_empty())
    {
        card = card.child(text(err).font(k.ty.mono).color(t.err).wrap());
    }

    // Usage summary footer inside report card
    if let Some(usage) = result
        .and_then(|r| r.get("usage"))
        .or_else(|| meta.get("usage"))
    {
        let get_n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
        let turns = result.and_then(|r| r.get("turns").and_then(Value::as_u64));
        let mut parts = vec![
            format!("{} in", agy_fmt_tokens(get_n("input"))),
            format!("{} out", agy_fmt_tokens(get_n("output"))),
            format!("{} thinking", agy_fmt_tokens(get_n("thinking"))),
            format!("{} cache", agy_fmt_tokens(get_n("cacheRead"))),
        ];
        if let Some(tn) = turns
            && tn > 0
        {
            parts.push(format!("{tn} {}", if tn == 1 { "turn" } else { "turns" }));
        }
        card = card.child(
            text(parts.join(" · "))
                .font(k.ty.mono)
                .color(t.faint)
                .wrap(),
        );
    }

    card
}

fn render_agy_ended_box(
    meta: &Value,
    run_status: &str,
    run_outcome: &str,
    conv_id: ConversationId,
    run_id: String,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let result = meta.get("result");
    let stopped = run_status == "stopped" && result.is_none();
    let finished_reason = result
        .and_then(|r| r.get("finishedReason").and_then(Value::as_str))
        .filter(|s| !s.is_empty());
    let err_msg = result
        .and_then(|r| r.get("error").and_then(Value::as_str))
        .filter(|s| !s.is_empty());
    let legend = if stopped {
        "■ stopped".to_string()
    } else if let Some(fr) = finished_reason {
        format!("✗ ended early · {fr}")
    } else if result.and_then(|r| r.get("status").and_then(Value::as_str)) == Some("ERROR") {
        "✗ ended with an error".to_string()
    } else {
        format!(
            "✗ {}",
            if run_outcome.is_empty() {
                "ended"
            } else {
                run_outcome
            }
        )
    };
    let (accent, bg) = if stopped {
        (t.warn, t.warn_soft)
    } else {
        (t.err, t.err_soft)
    };

    let mut box_el = col()
        .key("agy-ended-box")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(bg)
        .border(1.0, accent.alpha(0.45))
        .child(
            text(legend)
                .font(TextStyle::new(12.5, 660.0).lh(16.0).mono())
                .color(accent),
        );
    if let Some(msg) = err_msg {
        box_el = box_el.child(text(msg).font(k.ty.mono).color(t.text).wrap());
    }
    box_el = box_el
        .child(
            text("Turn did not finish; work may be incomplete. Ask Pi to resume.")
                .font(k.ty.mono)
                .color(t.muted)
                .wrap(),
        )
        .child(row().child(agy_tui_toolbar_btn(
            "agy-ended-raw-btn",
            Some(&icons::TERMINAL),
            "Raw log",
            false,
            k,
            t,
            move |st| {
                if let Some(v) = st.agy_run_viewer.as_mut() {
                    v.raw_mode = true;
                }
                st.send_command(BackendCommand::LoadAgyRawOutput {
                    conv_id,
                    run_id: run_id.clone(),
                });
            },
        )));
    box_el
}

// ===========================================================================
// 9. Overlay::AskSomeone (Questions for Others)
// ===========================================================================

fn extract_ask_answer(answer: Option<&Value>) -> Option<String> {
    let v = answer?;
    if let Some(s) = v.as_str() {
        return (!s.trim().is_empty()).then(|| s.to_string());
    }
    v.get("text")
        .or_else(|| v.get("answer"))
        .or_else(|| v.get("value"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(String::from)
        .or_else(|| Some(v.to_string()))
}

fn extract_ask_url(link: Option<&Value>, server_url: &str) -> Option<String> {
    let v = link?;
    let raw = if let Some(s) = v.as_str() {
        s
    } else {
        v.get("url")
            .or_else(|| v.get("path"))
            .and_then(Value::as_str)?
    };
    if raw.trim().is_empty() {
        return None;
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        Some(raw.to_string())
    } else {
        Some(format!("{}{raw}", server_url.trim_end_matches('/')))
    }
}

fn draft_hours_for(s: &DesktopState, qid: &str) -> u32 {
    s.surface_pending
        .get("__ask_someone_hours__")
        .and_then(|m| m.get(qid))
        .and_then(Value::as_u64)
        .map(|h| h as u32)
        .unwrap_or(168)
}

fn push_ask_someone(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let questions: &[AskSomeoneQuestion] = room
        .map(|r| r.ask_someone_questions.as_slice())
        .unwrap_or(&[]);

    let header = parity_modal_header_with_actions(
        &icons::HELP,
        t.brand,
        "Questions for Others",
        Some(&format!("{} question(s) in session", questions.len())),
        cid.map(|id| {
            icon_secondary_button(&icons::RELOAD, "Refresh", k, t, move |st| {
                st.send_command(BackendCommand::LoadAskSomeone { conv_id: id });
            })
        })
        .into_iter()
        .collect(),
        t,
    );

    let mut answered = Vec::new();
    let mut sent = Vec::new();
    let mut draft = Vec::new();
    for q in questions {
        let st_lower = q.status.to_ascii_lowercase();
        if st_lower == "answered" || q.answer.is_some() {
            answered.push(q);
        } else if st_lower == "sent" || q.link.is_some() {
            sent.push(q);
        } else {
            draft.push(q);
        }
    }

    let mut body = col().w_full().padding(14.0).gap(14.0);
    if cid.is_none() {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to view external questions.",
            k,
            t,
        ));
    } else if let Some(err) = room.and_then(|r| r.ask_someone_error.as_deref())
        && questions.is_empty()
    {
        body = body.child(empty_state_box(
            "Could not load questions",
            err,
            k,
            t,
        ));
    } else if questions.is_empty() {
        body = body.child(empty_state_box(
            "No questions yet",
            "Questions drafted by Pi for teammates or stakeholders appear here.",
            k,
            t,
        ));
    } else if let Some(conv_id) = cid {
        if !answered.is_empty() {
            let mut grp = col().w_full().gap(8.0).child(
                text(format!("ANSWERED ({})", answered.len()))
                    .font(k.ty.small_medium)
                    .color(t.ok),
            );
            for q in answered {
                let ans = extract_ask_answer(q.answer.as_ref()).unwrap_or_default();
                let qid_use = q.id.clone();
                let title_use = q.title.clone();
                let ans_use = ans.clone();
                grp = grp.child(
                    col()
                        .key(format!("ask-ans-{}", q.id))
                        .w_full()
                        .min_w(0.0)
                        .padding(11.0)
                        .gap(8.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.ok.alpha(0.4))
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(if q.title.is_empty() { "Question" } else { &q.title })
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(if q.used {
                                    badge_pill("Given to Pi", t.muted, t.well, k, t)
                                } else {
                                    badge_pill("Answered", t.ok, t.ok_soft, k, t)
                                }),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(text(&q.text).font(k.ty.small).color(t.muted).wrap()),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .padding(9.0)
                                .radius(t.r_row)
                                .fill(t.ok_soft)
                                .child(text(&ans).font(k.ty.small).color(t.text).wrap()),
                        )
                        .child(
                            row()
                                .w_full()
                                .justify_end()
                                .child(icon_primary_button(&icons::SEND, "Give to Pi", k, t, move |st| {
                                    let formatted = if title_use.trim().is_empty() {
                                        format!("Answer received:\n{ans_use}")
                                    } else {
                                        format!("Answer to \"{title_use}\":\n{ans_use}")
                                    };
                                    let next = if st.composer_edit.text.trim().is_empty() {
                                        formatted
                                    } else {
                                        format!("{}\n\n{formatted}", st.composer_edit.text.trim_end())
                                    };
                                    st.composer_edit.replace_text(&next);
                                    st.app.set_active_draft(next);
                                    st.send_command(BackendCommand::MarkAskSomeoneUsed {
                                        conv_id,
                                        qid: qid_use.clone(),
                                    });
                                    close_parity_overlay(st);
                                })),
                        ),
                );
            }
            body = body.child(grp);
        }

        if !sent.is_empty() {
            let mut grp = col().w_full().gap(8.0).child(
                text(format!("SENT ({})", sent.len()))
                    .font(k.ty.small_medium)
                    .color(t.link),
            );
            for q in sent {
                let url = extract_ask_url(q.link.as_ref(), &s.app.server_url).unwrap_or_default();
                let url_copy = url.clone();
                let qid_end = q.id.clone();
                grp = grp.child(
                    col()
                        .key(format!("ask-sent-{}", q.id))
                        .w_full()
                        .min_w(0.0)
                        .padding(11.0)
                        .gap(8.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.link.alpha(0.38))
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(if q.title.is_empty() { "Question" } else { &q.title })
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(badge_pill("Link active", t.link, t.well, k, t)),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(text(&q.text).font(k.ty.small).color(t.body).wrap()),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .items_center()
                                .child(
                                    col()
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .child(text(&url).font(k.ty.mono).color(t.muted).truncate()),
                                )
                                .child(
                                    row()
                                        .key(format!("ask-copy-{}", q.id))
                                        .px(9.0)
                                        .py(5.0)
                                        .gap(5.0)
                                        .items_center()
                                        .radius(t.r_control)
                                        .fill(t.well)
                                        .border(1.0, t.hair_strong)
                                        .hover_fill(k.c.hover)
                                        .cursor(Cursor::Pointer)
                                        .hit()
                                        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                            tx.copy(url_copy.clone());
                                            st.app.push_notice("info", "Copied question URL");
                                        })
                                        .child(icons::svg(&icons::COPY, 12.5, t.muted))
                                        .child(
                                            text("Copy URL")
                                                .font(k.ty.small_medium)
                                                .color(t.text),
                                        ),
                                )
                                .child(icon_danger_button(&icons::CLOSE, "End link", k, t, move |st| {
                                    st.send_command(BackendCommand::DeleteAskSomeoneLink {
                                        conv_id,
                                        qid: qid_end.clone(),
                                    });
                                })),
                        ),
                );
            }
            body = body.child(grp);
        }

        if !draft.is_empty() {
            let mut grp = col().w_full().gap(8.0).child(
                text(format!("DRAFT ({})", draft.len()))
                    .font(k.ty.small_medium)
                    .color(t.faint),
            );
            for q in draft {
                let hrs = draft_hours_for(s, &q.id);
                let qid_create = q.id.clone();
                let qid_del = q.id.clone();

                let mut life_row = row().gap(5.0).items_center();
                for &(lbl, hval) in &[("24h", 24u32), ("7d", 168), ("30d", 720)] {
                    let qid_h = q.id.clone();
                    life_row = life_row.child(pill_choice(
                        &format!("ask-h-{}-{hval}", q.id),
                        lbl,
                        hrs == hval,
                        k,
                        t,
                        move |st| {
                            st.surface_pending
                                .entry("__ask_someone_hours__".to_string())
                                .or_default()
                                .insert(qid_h.clone(), json!(hval));
                        },
                    ));
                }

                grp = grp.child(
                    col()
                        .key(format!("ask-draft-{}", q.id))
                        .w_full()
                        .min_w(0.0)
                        .padding(11.0)
                        .gap(8.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text(if q.title.is_empty() { "Draft question" } else { &q.title })
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(text(&q.text).font(k.ty.small).color(t.body).wrap()),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .items_center()
                                .child(life_row)
                                .child(el().grow(1.0))
                                .child(icon_danger_button(&icons::TRASH, "Delete", k, t, move |st| {
                                    st.send_command(BackendCommand::DeleteAskSomeone {
                                        conv_id,
                                        qid: qid_del.clone(),
                                    });
                                }))
                                .child(icon_primary_button(
                                    &icons::EXTERNAL,
                                    "Create link",
                                    k,
                                    t,
                                    move |st| {
                                        let chosen = draft_hours_for(st, &qid_create);
                                        st.send_command(BackendCommand::CreateAskSomeoneLink {
                                            conv_id,
                                            qid: qid_create.clone(),
                                            hours: chosen,
                                        });
                                    },
                                )),
                        ),
                );
            }
            body = body.child(grp);
        }
    }

    let card = col().w_full().child(header).child(
        col()
            .key("ask-someone-scroll")
            .w_full()
            .h(440.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "ask-someone",
        640.0,
        580.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

// ===========================================================================
// 10. Overlay::Updates (Update Pi Pocket)
// ===========================================================================

fn push_updates(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let status = s.app.updates_status.as_ref();

    let subtitle = status
        .map(|st| {
            if st.version.is_empty() {
                "Server version status".to_string()
            } else {
                format!("Current v{}", st.version)
            }
        })
        .unwrap_or_else(|| "Checking server update status…".to_string());

    let header = parity_modal_header_with_actions(
        &icons::RELOAD,
        t.brand,
        "Update Pi Pocket",
        Some(&subtitle),
        vec![icon_secondary_button(&icons::RELOAD, "Check now", k, t, |st| {
            st.send_command(BackendCommand::CheckUpdates);
        })],
        t,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(st) = status {
        // Current installation summary
        let commit_short = st
            .commit
            .as_deref()
            .map(|c| c.chars().take(8).collect::<String>())
            .unwrap_or_else(|| "—".to_string());
        let branch = st.branch.as_deref().unwrap_or("—");

        body = body.child(
            col()
                .w_full()
                .padding(12.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("Pi Pocket v{}", st.version))
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        )
                        .child(
                            row()
                                .gap(6.0)
                                .child(if !st.install_kind.is_empty() {
                                    badge_pill(&st.install_kind, t.muted, t.well, k, t)
                                } else {
                                    el()
                                })
                                .child(if st.available {
                                    badge_pill("Update available", t.ok, t.ok_soft, k, t)
                                } else {
                                    badge_pill("Up to date", t.muted, t.well, k, t)
                                }),
                        ),
                )
                .child(
                    text(format!("branch: {branch} · commit: {commit_short}"))
                        .font(k.ty.mono)
                        .color(t.muted),
                ),
        );

        if st.busy > 0 || st.step.is_some() {
            let step_msg = st
                .step
                .as_deref()
                .unwrap_or("Update in progress…");
            body = body.child(
                row()
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .child(text(step_msg).font(k.ty.small_medium).color(t.brand).flow()),
            );
        }

        if let Some(err) = st.error.as_deref().filter(|e| !e.is_empty()) {
            body = body.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err).font(k.ty.small).color(t.err).wrap()),
            );
        }

        // Latest release notes
        if let Some(latest) = st.latest.as_ref() {
            let title = latest
                .get("title")
                .or_else(|| latest.get("name"))
                .or_else(|| latest.get("version"))
                .and_then(Value::as_str)
                .unwrap_or("Latest Release");
            let notes = latest
                .get("notes")
                .or_else(|| latest.get("body"))
                .or_else(|| latest.get("changelog"))
                .and_then(Value::as_str)
                .unwrap_or("");

            let mut rel_box = col()
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(text(title).font(k.ty.ui_medium).color(t.text));

            if !notes.trim().is_empty() {
                let md = Markdown::new(notes)
                    .key("updates-release-notes")
                    .selectable(true)
                    .wrap_anywhere(true)
                    .build(k);
                rel_box = rel_box.child(col().w_full().min_w(0.0).child(md));
            }
            body = body.child(rel_box);
        }

        if !st.blockers.is_empty() {
            let mut blk = col()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(5.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    row()
                        .gap(5.5)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.0, t.err))
                        .child(text("BLOCKERS").font(k.ty.small_medium).color(t.err)),
                );
            for b in &st.blockers {
                blk = blk.child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_start()
                        .child(
                            el().mt(6.0)
                                .size(4.5, 4.5)
                                .radius(t.r_pill)
                                .fill(t.err),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(b).font(k.ty.small).color(t.text).wrap()),
                        ),
                );
            }
            body = body.child(blk);
        }

        if !st.cautions.is_empty() {
            let mut caut = col()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(5.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.45))
                .child(
                    row()
                        .gap(5.5)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                        .child(text("CAUTIONS").font(k.ty.small_medium).color(t.warn)),
                );
            for c in &st.cautions {
                caut = caut.child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_start()
                        .child(
                            el().mt(6.0)
                                .size(4.5, 4.5)
                                .radius(t.r_pill)
                                .fill(t.warn),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(c).font(k.ty.small).color(t.text).wrap()),
                        ),
                );
            }
            body = body.child(caut);
        }
    } else {
        body = body.child(empty_state_box(
            "Loading update status…",
            "Click \"Check now\" to query the latest Pi Pocket release.",
            k,
            t,
        ));
    }

    let can_apply = status.is_some_and(|st| st.available && st.blockers.is_empty() && st.busy == 0);
    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_between()
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Close", k, t, close_parity_overlay))
        .child(if can_apply {
            icon_primary_button(&icons::RELOAD, "Update & Restart", k, t, |st| {
                st.send_command(BackendCommand::ApplyUpdates {
                    confirm_warning: true,
                });
            })
        } else {
            row()
                .px(12.0)
                .py(6.0)
                .gap(5.5)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::RELOAD, 12.5, t.faint))
                .child(
                    text("Update & Restart")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
        });

    let card = col()
        .w_full()
        .child(header)
        .child(
            col()
                .key("updates-scroll")
                .w_full()
                .h(420.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "updates-modal",
        620.0,
        580.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

// ===========================================================================
// 11. Overlay::SessionCleanup (Clean up Archived Sessions)
// ===========================================================================

fn extract_cleanup_ids(sessions: &[Value]) -> Vec<ConversationId> {
    sessions
        .iter()
        .filter_map(|v| {
            v.get("id")
                .and_then(|id| {
                    id.as_u64()
                        .or_else(|| id.as_str().and_then(|s| s.parse::<u64>().ok()))
                })
        })
        .collect()
}

fn push_session_cleanup(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = parity_modal_header(
        &icons::TRASH,
        t.err,
        "Clean up Archived Sessions",
        Some("Reclaim disk space and remove stale git worktrees."),
        t,
    );

    let age_days = s.cleanup_age_days;
    let age_options: &[(&str, u32)] = &[("Any", 0), ("7d", 7), ("30d", 30), ("90d", 90)];
    let mut age_row = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(6.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text("Older than").font(k.ty.small_medium).color(t.muted));

    for &(lbl, days) in age_options {
        age_row = age_row.child(pill_choice(
            &format!("cleanup-age-{days}"),
            lbl,
            age_days == days,
            k,
            t,
            move |st| {
                st.cleanup_age_days = days;
                st.send_command(BackendCommand::CleanupPlan {
                    ids: None,
                    older_than_days: (days > 0).then_some(days),
                });
            },
        ));
    }

    let mut body = col().w_full().padding(16.0).gap(12.0);
    let mut planned_ids: Vec<ConversationId> = Vec::new();

    if let Some(plan) = s.cleanup_plan.as_ref() {
        planned_ids = extract_cleanup_ids(&plan.sessions);
        let sess_count = plan.sessions.len();
        let wt_count = plan
            .sessions
            .iter()
            .filter(|v| v.get("worktree").is_some_and(|w| !w.is_null()))
            .count();
        let total_bytes = plan
            .storage
            .get("totalBytes")
            .or_else(|| plan.storage.get("bytes"))
            .or_else(|| plan.storage.get("reclaimableBytes"))
            .and_then(Value::as_u64)
            .unwrap_or_else(|| {
                plan.sessions
                    .iter()
                    .filter_map(|v| v.get("bytes").and_then(Value::as_u64))
                    .sum()
            });

        // Summary metrics row
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .child(summary_stat_tile("Sessions", &sess_count.to_string(), t.text, k, t))
                .child(summary_stat_tile("Worktrees", &wt_count.to_string(), t.link, k, t))
                .child(summary_stat_tile(
                    "Storage",
                    &format_bytes(total_bytes as f64),
                    t.warn,
                    k,
                    t,
                )),
        );

        if plan.sessions.is_empty() {
            body = body.child(empty_state_box(
                "Nothing to clean up",
                "No archived sessions match this age filter.",
                k,
                t,
            ));
        } else {
            let mut list = col().w_full().gap(5.0);
            for (idx, sess) in plan.sessions.iter().enumerate() {
                let sid = sess
                    .get("id")
                    .and_then(Value::as_u64)
                    .map(|n| format!("#{n}"))
                    .unwrap_or_default();
                let title = sess
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Untitled session");
                let bytes = sess.get("bytes").and_then(Value::as_u64).unwrap_or(0);
                let has_wt = sess.get("worktree").is_some_and(|w| !w.is_null());

                list = list.child(
                    row()
                        .key(format!("cleanup-sess-{idx}-{sid}"))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(8.0)
                        .items_center()
                        .radius(t.r_row)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(text(sid).font(k.ty.mono).color(t.faint))
                        .child(
                            text(title)
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(if has_wt {
                            badge_pill("worktree", t.link, t.well, k, t)
                        } else {
                            el()
                        })
                        .child(if bytes > 0 {
                            text(format_bytes(bytes as f64))
                                .font(k.ty.mono)
                                .color(t.muted)
                        } else {
                            el()
                        }),
                );
            }
            body = body.child(list);
        }
    } else {
        body = body.child(empty_state_box(
            "Loading cleanup plan…",
            "Scanning archived sessions and worktrees.",
            k,
            t,
        ));
    }

    // Live job progress bar
    if let Some(job) = s.cleanup_job.as_ref() {
        let state_str = job
            .get("status")
            .or_else(|| job.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("running");
        let done = job.get("done").and_then(Value::as_u64).unwrap_or(0);
        let total = job.get("total").and_then(Value::as_u64).unwrap_or(0);
        let frac = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else if state_str.eq_ignore_ascii_case("done") {
            1.0
        } else {
            0.0
        };
        let progress_track = if frac <= 0.0 {
            el().w_full().h(6.0).radius(t.r_pill).fill(t.well)
        } else if frac >= 1.0 {
            el().w_full()
                .h(6.0)
                .radius(t.r_pill)
                .fill(t.ok)
        } else {
            row()
                .w_full()
                .h(6.0)
                .radius(t.r_pill)
                .fill(t.well)
                .clip_rounded(t.r_pill)
                .child(el().h_full().grow(frac).fill(t.brand))
                .child(el().h_full().grow(1.0 - frac))
        };

        body = body.child(
            col()
                .w_full()
                .padding(11.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.brand.alpha(0.4))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("Cleanup job: {state_str} ({done}/{total})"))
                                .font(k.ty.small_medium)
                                .color(t.text),
                        )
                        .child(icon_secondary_button(
                            &icons::RELOAD,
                            "Refresh job",
                            k,
                            t,
                            |st| {
                                st.send_command(BackendCommand::CleanupJob);
                            },
                        )),
                )
                .child(progress_track),
        );
    }

    let ids_wt = planned_ids.clone();
    let ids_rm = planned_ids.clone();
    let has_targets = !planned_ids.is_empty();

    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Close", k, t, close_parity_overlay))
        .child(if has_targets {
            icon_secondary_button(
                &icons::BRANCH,
                "Remove clean worktrees",
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::CleanupWorktrees {
                        ids: ids_wt.clone(),
                    });
                },
            )
        } else {
            el()
        })
        .child(if has_targets {
            icon_danger_button(
                &icons::TRASH,
                "Remove & clean up",
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::CleanupRemove {
                        ids: ids_rm.clone(),
                    });
                },
            )
        } else {
            el()
        });

    let card = col()
        .w_full()
        .child(header)
        .child(age_row)
        .child(
            col()
                .key("cleanup-scroll")
                .w_full()
                .h(380.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "session-cleanup",
        620.0,
        590.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

// ===========================================================================
// 12. Overlay::Worktree, Overlay::HistorySearch, Overlay::Trust
// ===========================================================================

fn push_worktree(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);

    let header = parity_modal_header_with_actions(
        &icons::BRANCH,
        t.brand,
        "Worktree Info",
        Some(room.map(|r| r.display_title()).unwrap_or("No active session")),
        cid.map(|id| {
            icon_secondary_button(&icons::RELOAD, "Refresh preview", k, t, move |st| {
                st.send_command(BackendCommand::LoadWorktreePreview {
                    conv_id: Some(id),
                    cwd: None,
                });
            })
        })
        .into_iter()
        .collect(),
        t,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(room) = room {
        if let Some(wt) = room.header.worktree.as_ref() {
            let copy_path = wt.path.clone().unwrap_or_else(|| room.header.cwd.clone());
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.brand.alpha(0.4))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(badge_pill("Active Worktree", t.brand, t.brand_soft, k, t))
                            .child(
                                row()
                                    .key("wt-copy-path")
                                    .px(9.0)
                                    .py(4.5)
                                    .gap(5.0)
                                    .items_center()
                                    .radius(t.r_control)
                                    .fill(t.well)
                                    .border(1.0, t.hair)
                                    .hover_fill(k.c.hover)
                                    .cursor(Cursor::Pointer)
                                    .hit()
                                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                        tx.copy(copy_path.clone());
                                        st.app.push_notice("info", "Copied worktree path");
                                    })
                                    .child(icons::svg(&icons::COPY, 12.0, t.muted))
                                    .child(text("Copy path").font(k.ty.small).color(t.text)),
                            ),
                    )
                    .child(kv_line("Branch", &wt.branch, k, t))
                    .child(kv_line(
                        "Path",
                        wt.path.as_deref().unwrap_or(&room.header.cwd),
                        k,
                        t,
                    ))
                    .child(kv_line("Source", &wt.source, k, t)),
            );
        } else {
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text("Standard Workspace Checkout")
                            .font(k.ty.ui_medium)
                            .color(t.text),
                    )
                    .child(kv_line("Folder", &room.header.cwd, k, t))
                    .child(kv_line(
                        "Git Repo",
                        match room.header.in_repository {
                            Some(true) => "Yes",
                            Some(false) => "No",
                            None => "Unknown",
                        },
                        k,
                        t,
                    )),
            );
        }

        if let Some(preview) = room.worktree_preview.as_ref() {
            body = body.child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        text("LIVE WORKTREE PREVIEW")
                            .font(k.ty.small_medium)
                            .color(t.faint),
                    )
                    .child(worktree_preview_banner(preview, k, t)),
            );
        }
    } else {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to inspect git worktree details.",
            k,
            t,
        ));
    }

    let card = col().w_full().child(header).child(
        col()
            .key("worktree-scroll")
            .w_full()
            .h(340.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "worktree-info",
        560.0,
        460.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn push_history_search(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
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

fn push_trust(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let header = parity_modal_header(
        &icons::SHIELD,
        t.brand,
        "Project Trust",
        room.map(|r| r.header.cwd.as_str()),
        t,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(room) = room {
        if let Some(trust) = room.trust.as_ref() {
            let trusted = trust
                .get("trusted")
                .and_then(Value::as_bool)
                .or_else(|| {
                    trust
                        .get("status")
                        .and_then(Value::as_str)
                        .map(|s| s.eq_ignore_ascii_case("trusted"))
                });
            let (badge_lbl, fg, bg) = match trusted {
                Some(true) => ("Trusted", t.ok, t.ok_soft),
                Some(false) => ("Untrusted", t.warn, t.warn_soft),
                None => ("Configured", t.link, t.card),
            };
            let reason = trust
                .get("reason")
                .or_else(|| trust.get("message"))
                .and_then(Value::as_str);

            let mut info_card = col()
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, fg.alpha(0.4))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .gap(6.0)
                                .items_center()
                                .child(icons::svg(&icons::SHIELD, 14.0, fg))
                                .child(
                                    text("Workspace Skills & Project Settings")
                                        .font(k.ty.ui_medium)
                                        .color(t.text),
                                ),
                        )
                        .child(badge_pill(badge_lbl, fg, bg, k, t)),
                );

            if let Some(r) = reason {
                info_card = info_card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(r).font(k.ty.small).color(t.muted).wrap()),
                );
            }

            if let Some(skills) = trust.get("skills").and_then(Value::as_array)
                && !skills.is_empty()
            {
                let names: Vec<String> = skills
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(String::from)
                            .or_else(|| v.get("name").and_then(Value::as_str).map(String::from))
                    })
                    .collect();
                if !names.is_empty() {
                    info_card = info_card.child(kv_line("Skills", &names.join(", "), k, t));
                }
            }

            let pretty = serde_json::to_string_pretty(trust).unwrap_or_default();
            body = body.child(info_card).child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .gap(4.0)
                    .radius(t.r_card)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text("TRUST DETAILS").font(k.ty.small_medium).color(t.faint))
                    .child(text(pretty).font(k.ty.mono).color(t.muted).wrap()),
            );
        } else {
            body = body.child(empty_state_box(
                "No project trust metadata",
                "This workspace has no untrusted local skills or settings reported by the server.",
                k,
                t,
            ));
        }

        let has_trust_cmd = s
            .app
            .server_meta
            .extension_commands
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case("trust"));
        if has_trust_cmd {
            body = body.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(icon_danger_button(&icons::ALERT, "Distrust Project", k, t, |st| {
                        st.execute_slash_command("/trust distrust");
                        close_parity_overlay(st);
                    }))
                    .child(icon_primary_button(&icons::SHIELD, "Trust Project", k, t, |st| {
                        st.execute_slash_command("/trust trust");
                        close_parity_overlay(st);
                    })),
            );
        }
    } else {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to inspect workspace project trust.",
            k,
            t,
        ));
    }

    let card = col().w_full().child(header).child(
        col()
            .key("trust-scroll")
            .w_full()
            .h(360.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "project-trust",
        560.0,
        490.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

// ===========================================================================
// Shared Parity Primitives
// ===========================================================================

fn header_icon_badge(icon: &'static Icon, color: Color, t: &PocketTokens) -> El {
    row()
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(icons::svg(icon, 16.0, color))
}

fn modal_close_button(key: &str, t: &PocketTokens) -> El {
    row()
        .key(key)
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .help("Close")
        .on_press(close_parity_overlay)
        .child(icons::svg(&icons::CLOSE, 14.5, t.muted))
}

fn parity_modal_header(
    icon: &'static Icon,
    icon_color: Color,
    title: &str,
    subtitle: Option<&str>,
    t: &PocketTokens,
) -> El {
    parity_modal_header_with_actions(icon, icon_color, title, subtitle, Vec::new(), t)
}

fn parity_modal_header_with_actions(
    icon: &'static Icon,
    icon_color: Color,
    title: &str,
    subtitle: Option<&str>,
    actions: Vec<El>,
    t: &PocketTokens,
) -> El {
    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(title)
                .font(TextStyle::new(15.0, 620.0).lh(19.0))
                .color(t.text)
                .truncate(),
        );
    if let Some(sub) = subtitle {
        title_col = title_col.child(
            text(sub)
                .font(TextStyle::new(12.0, 420.0).lh(16.0))
                .color(t.muted)
                .truncate(),
        );
    }

    let mut hdr = row()
        .w_full()
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(header_icon_badge(icon, icon_color, t))
        .child(title_col);

    for act in actions {
        hdr = hdr.child(act);
    }

    hdr.child(modal_close_button(&format!("modal-close-{title}"), t))
}

fn icon_primary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .hover_fill(t.brand.alpha(0.88))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, t.brand_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn trailing_icon_primary_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .hover_fill(t.brand.alpha(0.88))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
        .child(icons::svg(icon, 13.0, t.brand_ink))
}

fn icon_secondary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn icon_danger_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}

fn kbd_hint(key_label: &str, desc: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .gap(4.0)
        .items_center()
        .child(
            el().px(5.0)
                .py(1.5)
                .radius(4.0)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(key_label)
                        .font(TextStyle::new(10.0, 560.0).mono().lh(12.0))
                        .color(t.muted),
                ),
        )
        .child(text(desc).font(k.ty.small).color(t.faint))
}

#[allow(clippy::too_many_arguments)]
fn sheet_action_row(
    key: &str,
    icon: &'static Icon,
    label: &str,
    hint: &str,
    danger: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let fg = if danger { t.err } else { t.text };
    let icon_fg = if danger { t.err } else { t.muted };
    let hover = if danger { t.err_soft } else { t.card_raised };
    row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 15.0, icon_fg))
        .child(
            text(label)
                .font(k.ty.ui_medium)
                .color(fg)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(text(hint).font(k.ty.small).color(t.muted).truncate().max_w(220.0))
        .child(icons::svg(
            &icons::CHEVRON_RIGHT,
            13.0,
            if danger { t.err.alpha(0.75) } else { t.faint },
        ))
}

fn pill_choice(
    key: &str,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .px(10.0)
        .py(5.0)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.muted }),
        )
}

fn summary_stat_tile(
    label: &str,
    value: &str,
    color: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .padding(10.0)
        .gap(2.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
        .child(text(value).font(k.ty.ui_medium).color(color).truncate())
}

fn kv_line(label: &str, value: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(text(label).font(k.ty.small_medium).color(t.muted).w(68.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(value).font(k.ty.mono).color(t.body).wrap()),
        )
}
