
use pp_protocol::types::{
    ClientBlock, ClientEntry,
    ModelSummary,
};
use pp_state::{ActiveModal, AppAction, RoomState};
use rune::{
    AutoComplete, Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text,
};
use rune_kit::{Kit, TextArea, TextInput, headless};

use crate::app_state::{DesktopState, full_entry_markdown};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, checkbox_box, push_modal,
};
use crate::ui::sheets_settings::widgets::{kit_focus_ring, segment_item, segmented_container};

use super::find::entry_searchable_text;
use super::widgets::{overlay_edit_text, truncate_chars, collapse_whitespace, worktree_preview_banner, empty_state_box, parity_modal_header, icon_primary_button, icon_secondary_button, sheet_action_row};
use super::{EDIT_PREFIX, KEY_MSG_MODEL, close_parity_overlay};

// ===========================================================================
// 2. Overlay::MessageActions { entry_id } (MessageSheet)
// ===========================================================================

const ATTACHMENTS_HEADING: &str = "\n\nAttached files (saved on the server):\n";

const SCOPE_RESEND_MODEL: &str = "message_sheet_resend_model";
const KEY_RESEND_SELECTED: &str = "selected";

fn resend_model_row_key(provider: &str, id: &str) -> String {
    format!("resend-model-{provider}-{id}")
}

fn resend_model_selected(s: &DesktopState) -> usize {
    s.surface_pending
        .get(SCOPE_RESEND_MODEL)
        .and_then(|m| m.get(KEY_RESEND_SELECTED))
        .and_then(serde_json::Value::as_u64)
        .map_or(0, |n| n as usize)
}

fn set_resend_model_selected(st: &mut DesktopState, idx: usize) {
    st.surface_pending
        .entry(SCOPE_RESEND_MODEL.to_string())
        .or_default()
        .insert(
            KEY_RESEND_SELECTED.to_string(),
            serde_json::Value::from(idx as u64),
        );
}

fn clear_resend_model_selected(st: &mut DesktopState) {
    st.surface_pending.remove(SCOPE_RESEND_MODEL);
}

fn is_entry_clipped(entry: &ClientEntry) -> bool {
    match entry {
        ClientEntry::User { presentation, .. } => {
            presentation.as_ref().is_some_and(|p| p.clipped.is_some())
        }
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

/// Whether a user entry can be sent to Pi again (`resendable` in `web/entry-presentation.js`).
/// A module's own entry kind presented as a message (`presentation.prefixed == false`) cannot.
fn is_resendable(entry: &ClientEntry) -> bool {
    match entry {
        ClientEntry::User { presentation, .. } => {
            presentation.as_ref().is_none_or(|p| p.prefixed)
        }
        _ => false,
    }
}

/// The resendable user prompt for `entry_id` (`promptBefore` in `web/entry-presentation.js`):
/// for a user entry, returns it when resendable; for any later entry (assistant, tool, etc.),
/// walks backward in `room.order` to find the nearest resendable user entry before it.
fn prompt_for_resend(room: &RoomState, entry_id: u64) -> Option<&ClientEntry> {
    if let Some(entry) = room
        .entries
        .get(&entry_id)
        .or_else(|| room.history_entries.iter().find(|e| e.id() == entry_id))
        && matches!(entry, ClientEntry::User { .. })
    {
        return is_resendable(entry).then_some(entry);
    }

    let pos = room.order.iter().position(|&id| id == entry_id)?;
    for &prev_id in room.order[..pos].iter().rev() {
        if let Some(prev) = room.entries.get(&prev_id)
            && is_resendable(prev)
        {
            return Some(prev);
        }
    }
    None
}

/// What a person wrote in a user entry, without the server's trailing attachment list
/// (`writtenText` / `splitAttachments` in `web/ui.js`).
fn prompt_written_text(entry: &ClientEntry) -> String {
    let raw = full_entry_markdown(entry);
    let trimmed_heading = ATTACHMENTS_HEADING.trim_start();
    if raw.starts_with(trimmed_heading) {
        return String::new();
    }
    if let Some(at) = raw.rfind(ATTACHMENTS_HEADING) {
        let fence_end = raw.rfind("\n</linked-session-message>");
        if fence_end.is_none_or(|end| at >= end) {
            return raw[..at].to_string();
        }
    }
    raw
}

/// Only finished assistant replies can be forked (`fork.ts:125-128`, `web/sheets/message.js:497`).
fn is_forkable_entry(entry: &ClientEntry) -> bool {
    matches!(
        entry,
        ClientEntry::Assistant { stop_reason, .. } if stop_reason.as_deref() != Some("toolUse")
    )
}

/// Viewers read and chat; they never steer Pi (`canSteer` in `web/people-state.js`).
fn can_steer(s: &DesktopState) -> bool {
    !s.app.user.role.eq_ignore_ascii_case("viewer")
}

/// People invited to one session cannot start new sessions (`scoped` in `web/people-state.js`).
fn is_scoped(s: &DesktopState) -> bool {
    s.app.user.sessions.is_some()
}

/// Only ordinary sessions (not subagents, board/non-session conversations, or PiP) can branch.
fn is_branchable_session(room: &RoomState) -> bool {
    room.header.kind == "session"
        && room.header.parent.is_none()
        && room.header.pip != Some(true)
}

/// Whether this session's worktree is releasing or released (`worktreeReleasedOf` in `web/store-state.js`).
fn is_worktree_released(s: &DesktopState, cid: u64) -> bool {
    s.app
        .session_by_id(cid)
        .and_then(|sess| sess.worktree_released.as_ref())
        .is_some()
}

/// Forks and resends open a new session: who may start one may fork (`canBranch` in `web/sheets/message.js`).
fn can_branch(s: &DesktopState, room: &RoomState) -> bool {
    can_steer(s)
        && !is_scoped(s)
        && is_branchable_session(room)
        && !is_worktree_released(s, room.header.id)
}

/// Active presentation mode for `entry_kind` (`presentationMode` in `web/entry-presentation.js`).
fn current_presentation_mode(s: &DesktopState, kind: &str) -> &'static str {
    match s.presentation_mode.get(kind).map(String::as_str) {
        Some("open") => "open",
        Some("hidden") => "hidden",
        _ => "folded",
    }
}

/// Updates the presentation mode for `kind` across rooms, resets per-entry open toggles for that
/// kind (matching web `onPresentationMode`), invalidates transcript memos, and fetches clipped
/// entries in the active room when switching to `"open"`.
fn set_presentation_mode_for_kind(st: &mut DesktopState, kind: &str, mode: &str) {
    if !st.presentation_mode.choose(kind, mode) {
        return;
    }
    st.save_prefs();

    let active_cid = st.app.active_session;
    let mut fetch_clipped: Vec<(u64, u64)> = Vec::new();
    for (&cid, room) in &mut st.app.rooms {
        let mut matching_ids: Vec<(u64, bool)> = Vec::new();
        for entry in room.entries.values() {
            if let ClientEntry::User {
                id,
                presentation: Some(pres),
                ..
            } = entry
                && pres.entry_kind == kind
            {
                matching_ids.push((*id, pres.clipped.is_some()));
            }
        }
        for entry in &room.history_entries {
            if let ClientEntry::User {
                id,
                presentation: Some(pres),
                ..
            } = entry
                && pres.entry_kind == kind
            {
                matching_ids.push((*id, pres.clipped.is_some()));
            }
        }
        if !matching_ids.is_empty() {
            room.entries_rev = room.entries_rev.wrapping_add(1);
        }
        for (eid, is_clipped) in matching_ids {
            st.app
                .expanded_tools
                .remove(&format!("presented:{cid}:{eid}"));
            let rev = room.entry_revs.entry(eid).or_insert(0);
            *rev = rev.wrapping_add(1);
            if mode == "open" && is_clipped && active_cid == Some(cid) {
                fetch_clipped.push((cid, eid));
            }
        }
    }
    for (cid, eid) in fetch_clipped {
        st.send_command(BackendCommand::LoadFullEntry {
            id: cid,
            entry_id: eid,
        });
    }
}

pub(super) fn push_message_actions(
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
    let steer_allowed = can_steer(s);
    let scoped = is_scoped(s);
    let branchable_session = is_branchable_session(room);
    let released_worktree = is_worktree_released(s, cid);
    let branch_allowed = can_branch(s, room);
    let resend_entry_allowed = matches!(
        entry,
        ClientEntry::User { .. } | ClientEntry::Assistant { .. }
    );
    let resend_target: Option<(u64, String)> = resend_entry_allowed
        .then(|| prompt_for_resend(room, entry_id))
        .flatten()
        .map(|prompt| (prompt.id(), prompt_written_text(prompt)));
    let can_fork = branch_allowed && is_forkable_entry(entry);
    let can_resend = branch_allowed && resend_target.is_some();
    let presentation = match entry {
        ClientEntry::User {
            presentation: Some(pres),
            ..
        } if !pres.label.is_empty() => pres.label.clone(),
        _ => s
            .presentation_mode
            .get(&format!("{cid}:{entry_id}"))
            .cloned()
            .unwrap_or_else(|| match entry {
                ClientEntry::Assistant {
                    model: Some(m), ..
                } => format!("Assistant · {m}"),
                ClientEntry::User { from: Some(u), .. } => format!("User · {u}"),
                _ => role_label.to_string(),
            }),
    };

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
                    .child(text(preview_text).font(k.ty.small).color(t.body).flow()),
            ),
    );

    if !s.message_sheet_edit_mode
        && !s.message_sheet_model_picker
        && let ClientEntry::User {
            presentation: Some(pres),
            ..
        } = entry
        && !pres.entry_kind.is_empty()
    {
        let kind = pres.entry_kind.clone();
        let active_mode = current_presentation_mode(s, &kind);
        let desc = if pres.label.is_empty() {
            "Every input of this kind in this app. Pi still reads them in full.".to_string()
        } else {
            format!(
                "Every \u{201C}{}\u{201D} in this app. Pi still reads them in full.",
                pres.label
            )
        };

        let mut seg = segmented_container(t).key("msg-pres-segmented");
        for (value, label) in [("open", "Show"), ("folded", "Fold"), ("hidden", "Hide")] {
            let kind_press = kind.clone();
            seg = seg.child(segment_item(
                format!("msg-pres-mode-{value}"),
                label,
                active_mode == value,
                k,
                t,
                move |st: &mut DesktopState| {
                    set_presentation_mode_for_kind(st, &kind_press, value);
                },
            ));
        }

        body = body.child(
            row()
                .key("msg-sheet-presentation-choice")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    col()
                        .grow(1.0)
                        .fluid()
                        .gap(2.0)
                        .child(
                            text("Show inputs like this")
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .flow(),
                        )
                        .child(text(desc).font(k.ty.small).color(t.muted).flow()),
                )
                .child(seg),
        );
    }

    if released_worktree && steer_allowed && !scoped && branchable_session {
        body = body.child(
            row()
                .key("msg-sheet-wt-released")
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.35))
                .child(
                    text("Worktree released. Start a new session or worker to continue.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ),
        );
    }

    // Worktree toggle + live worktree preview status
    let wt_on = s.message_sheet_worktree;
    if (can_fork || can_resend) && (room.header.in_repository != Some(false) || wt_on) {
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
            .child({
                // AY-15: a named switch with its on and off state (web `role="switch"`).
                let visual = row()
                    .key("msg-sheet-wt-toggle-switch")
                    .grow(1.0)
                    .min_w(0.0)
                    .min_h(24.0)
                    .gap(10.0)
                    .items_center()
                    .radius(t.r_row)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .child(checkbox_box(wt_on, k, t).a11y_hidden())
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
                                    .flow()
                                    .a11y_hidden(),
                            ),
                    );
                headless::Switch::new(wt_on, kit_focus_ring(visual, k))
                    .label("Fork / resend into a new git worktree")
                    .description("Isolate the branched session on its own worktree checkout.")
                    .press_on_return(true)
                    .on_toggle(move |st: &mut DesktopState| {
                        st.message_sheet_worktree = !st.message_sheet_worktree;
                        if st.message_sheet_worktree {
                            st.send_command(BackendCommand::LoadWorktreePreview {
                                conv_id: Some(cid),
                                cwd: None,
                            });
                        }
                    })
                    .build()
            })
            .child(icon_secondary_button(
                &icons::BRANCH,
                "Check",
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::LoadWorktreePreview {
                        conv_id: Some(cid),
                        cwd: None,
                    });
                },
            ));
        body = body.child(wt_row);

        if let Some(preview) = room.worktree_preview.as_ref() {
            body = body.child(
                col()
                    .key("msg-sheet-wt-preview")
                    .w_full()
                    .child(worktree_preview_banner(preview, k, t)),
            );
        }
    }

    // Mode 1: Inline Edit & Send Again
    if s.message_sheet_edit_mode
        && let Some((prompt_id, _)) = resend_target.as_ref().filter(|_| can_resend)
    {
        let prompt_id = *prompt_id;
        let edit_key = format!("{EDIT_PREFIX}msg_edit:{prompt_id}");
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

        body = body.child(
            col()
                .key("msg-sheet-mode-edit")
                .w_full()
                .gap(12.0)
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
                        .child(icon_secondary_button(
                            &icons::ARROW_LEFT,
                            "Back",
                            k,
                            t,
                            |st| {
                                st.message_sheet_edit_mode = false;
                            },
                        ))
                        .child(
                            icon_primary_button(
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
                                        entry_id: prompt_id,
                                        text: Some(edited),
                                        model: None,
                                        worktree: wt,
                                    });
                                    close_parity_overlay(st);
                                },
                            )
                            .key("msg-act-edit-send"),
                        ),
                ),
        );
    } else if s.message_sheet_model_picker
        && let Some((prompt_id, _)) = resend_target.as_ref().filter(|_| can_resend)
    {
        let prompt_id = *prompt_id;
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
        matching.truncate(60);

        let selected_idx = if matching.is_empty() {
            0
        } else {
            resend_model_selected(s).min(matching.len() - 1)
        };
        let visible_models: Vec<(String, String)> = matching
            .iter()
            .map(|m| (m.provider.clone(), m.id.clone()))
            .collect();
        let visible_for_submit = visible_models.clone();
        // X-304: the filter field keeps the focus and names the active option (A11Y-15 pattern).
        let active_option = visible_models
            .get(selected_idx)
            .map(|(prov, mid)| resend_model_row_key(prov, mid));

        let search = TextInput::new(edit_ref)
            .placeholder("Filter models to resend with…")
            .width(None)
            .autofocus()
            .auto_complete(AutoComplete::List)
            .active_descendant(active_option)
            .on_edit(move |st: &mut DesktopState| {
                st.surface_text_edits
                    .entry(KEY_MSG_MODEL.to_string())
                    .or_insert_with(|| TextEdit::new(&init_q))
            })
            .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                if let Some(ed) = st.surface_text_edits.get(KEY_MSG_MODEL) {
                    st.message_sheet_model_query = ed.text.clone();
                }
                set_resend_model_selected(st, 0);
            })
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                let idx = resend_model_selected(st);
                if let Some((prov, mid)) = visible_for_submit
                    .get(idx)
                    .or_else(|| visible_for_submit.first())
                {
                    let wt = st.message_sheet_worktree;
                    st.send_command(BackendCommand::ResendEntry {
                        id: cid,
                        entry_id: prompt_id,
                        text: None,
                        model: Some((prov.clone(), mid.clone())),
                        worktree: wt,
                    });
                    clear_resend_model_selected(st);
                    close_parity_overlay(st);
                }
            })
            .on_key_preview(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                let len = visible_models.len();
                match ev.key {
                    Key::Down if !ev.mods.alt => {
                        if len > 0 {
                            let next = (resend_model_selected(st).min(len - 1) + 1) % len;
                            set_resend_model_selected(st, next);
                            let (prov, mid) = &visible_models[next];
                            tx.scroll_into_view_in(
                                "msg-sheet-models-scroll",
                                resend_model_row_key(prov, mid),
                            );
                        }
                        true
                    }
                    Key::Up if !ev.mods.alt => {
                        if len > 0 {
                            let next = match resend_model_selected(st).min(len - 1) {
                                0 => len - 1,
                                i => i - 1,
                            };
                            set_resend_model_selected(st, next);
                            let (prov, mid) = &visible_models[next];
                            tx.scroll_into_view_in(
                                "msg-sheet-models-scroll",
                                resend_model_row_key(prov, mid),
                            );
                        }
                        true
                    }
                    _ => false,
                }
            })
            .build(k);

        let mut model_rows = col()
            .key("msg-sheet-models-list")
            .role("listbox")
            .label("Models to resend with")
            .w_full()
            .padding(6.0)
            .gap(3.0);
        if matching.is_empty() {
            model_rows = model_rows.child(empty_state_box(
                "No matching models",
                "Try another filter or refresh models from the model picker.",
                k,
                t,
            ));
        } else {
            for (idx, m) in matching.into_iter().enumerate() {
                let is_sel = idx == selected_idx;
                let prov = m.provider.clone();
                let mid = m.id.clone();
                let is_fav = s
                    .app
                    .favorite_models
                    .contains(&format!("{}/{}", m.provider, m.id));
                model_rows = model_rows.child(
                    row()
                        .key(resend_model_row_key(&m.provider, &m.id))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(8.0)
                        .items_center()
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
                            let wt = st.message_sheet_worktree;
                            st.send_command(BackendCommand::ResendEntry {
                                id: cid,
                                entry_id: prompt_id,
                                text: None,
                                model: Some((prov.clone(), mid.clone())),
                                worktree: wt,
                            });
                            clear_resend_model_selected(st);
                            close_parity_overlay(st);
                        })
                        .child(
                            if is_fav {
                                icons::svg(&icons::STAR, 13.5, t.warn)
                            } else {
                                icons::svg(&icons::SPARKLE, 13.0, t.faint)
                            }
                            .a11y_hidden(),
                        )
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

        body = body.child(
            col()
                .key("msg-sheet-mode-model")
                .w_full()
                .gap(12.0)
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
                        .child(icon_secondary_button(
                            &icons::ARROW_LEFT,
                            "Back",
                            k,
                            t,
                            |st| {
                                st.message_sheet_model_picker = false;
                                clear_resend_model_selected(st);
                            },
                        )),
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
                        .pocket_scroll_bar(k),
                ),
        );
    } else {
        // Mode 0: Primary Action Menu
        let full_md_lesson = full_md.clone();
        let full_md_copy = full_md.clone();

        let mut actions = col().key("msg-sheet-mode-actions").w_full().gap(2.0);

        if can_fork {
            actions = actions.child(sheet_action_row(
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
            ));
        }

        if let Some((prompt_id, prompt_text)) = resend_target.as_ref().filter(|_| can_resend) {
            let prompt_id = *prompt_id;
            let prompt_text_edit = prompt_text.clone();
            actions = actions
                .child(sheet_action_row(
                    "msg-act-edit",
                    &icons::EDIT,
                    "Edit & send again",
                    "Modify and branch",
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.message_sheet_edit_text = prompt_text_edit.clone();
                        st.surface_text_edits.insert(
                            format!("{EDIT_PREFIX}msg_edit:{prompt_id}"),
                            TextEdit::new(&prompt_text_edit),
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
                            entry_id: prompt_id,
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
                ));
        }

        if steer_allowed {
            actions = actions.child(sheet_action_row(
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
            ));
        }

        // AY-15: a keyboard button (Tab stop, focus ring, Return and Space), as the other rows.
        let copy_visual = row()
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
            .child(icons::svg(&icons::COPY, 15.0, t.muted).a11y_hidden())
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
                    .color(t.muted)
                    .a11y_hidden(),
            )
            .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint).a11y_hidden());
        actions = actions.child(
            headless::Button::new(kit_focus_ring(copy_visual, k))
                .label("Copy full text")
                .description("Copy raw Markdown")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    tx.copy(full_md_copy.clone());
                    st.app.push_notice("info", "Copied full entry text");
                    close_parity_overlay(st);
                })
                .build(),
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
            .pocket_scroll_bar(k),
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

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClientBlock, ClientEntry, ConversationHeader, EntryPresentation, ModelSummary,
        SessionListItem, WorktreeReleased,
    };
    use pp_state::RoomState;
    use rune::{Env, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use super::{prompt_for_resend, prompt_written_text};
    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    #[test]
    fn b107b_p078_prompt_lookup_finds_nearest_user_prompt() {
        let room = make_room(vec![
            user_entry(1, "First prompt"),
            assistant_entry(2, "Calling tool", Some("toolUse")),
            tool_entry(3),
            assistant_entry(4, "Final answer", Some("stop")),
        ]);

        assert_eq!(prompt_for_resend(&room, 4).map(ClientEntry::id), Some(1));
        assert_eq!(prompt_for_resend(&room, 3).map(ClientEntry::id), Some(1));
        assert_eq!(prompt_for_resend(&room, 2).map(ClientEntry::id), Some(1));
        assert_eq!(prompt_for_resend(&room, 1).map(ClientEntry::id), Some(1));

        // Reply with no user entry before it returns None.
        let orphan_room = make_room(vec![
            assistant_entry(10, "System intro", Some("stop")),
            tool_entry(11),
            assistant_entry(12, "Follow-up", Some("stop")),
        ]);
        assert!(prompt_for_resend(&orphan_room, 10).is_none());
        assert!(prompt_for_resend(&orphan_room, 12).is_none());

        // Non-prefixed module-presented user entries are skipped; prefixed ones are resendable.
        let presented_room = make_room(vec![
            user_entry(1, "Real user prompt"),
            presented_user_entry(2, "Module event", false),
            assistant_entry(3, "Reply after module event", Some("stop")),
            presented_user_entry(4, "Prefixed prompt", true),
            assistant_entry(5, "Reply after prefixed prompt", Some("stop")),
        ]);
        assert!(prompt_for_resend(&presented_room, 2).is_none());
        assert_eq!(
            prompt_for_resend(&presented_room, 3).map(ClientEntry::id),
            Some(1)
        );
        assert_eq!(
            prompt_for_resend(&presented_room, 4).map(ClientEntry::id),
            Some(4)
        );
        assert_eq!(
            prompt_for_resend(&presented_room, 5).map(ClientEntry::id),
            Some(4)
        );

        // Attachment list is stripped from prompt text before editing.
        let with_files = user_entry(
            9,
            "Review this diff\n\nAttached files (saved on the server):\n- patch.diff",
        );
        assert_eq!(prompt_written_text(&with_files), "Review this diff");
    }

    fn user_entry(id: u64, text: &str) -> ClientEntry {
        ClientEntry::User {
            id,
            text: text.into(),
            images: 0,
            from: Some("u-owner".into()),
            files: None,
            at: None,
            presentation: None,
        }
    }

    fn presented_user_entry(id: u64, text: &str, prefixed: bool) -> ClientEntry {
        ClientEntry::User {
            id,
            text: text.into(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: Some(EntryPresentation {
                entry_kind: "x.mod.event".into(),
                label: "Event".into(),
                summary: Some("summary".into()),
                clipped: None,
                prefixed,
            }),
        }
    }

    fn assistant_entry(id: u64, text: &str, stop_reason: Option<&str>) -> ClientEntry {
        ClientEntry::Assistant {
            id,
            blocks: vec![ClientBlock::Text { text: text.into() }],
            stop_reason: stop_reason.map(str::to_string),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: None,
            partial: None,
        }
    }

    fn tool_entry(id: u64) -> ClientEntry {
        ClientEntry::ToolResult {
            id,
            call_id: format!("call-{id}"),
            name: "bash".into(),
            text: "ok".into(),
            is_error: false,
            at: None,
            details: None,
            clipped: None,
            images: None,
            partial: None,
        }
    }

    fn make_room(entries: Vec<ClientEntry>) -> RoomState {
        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "Test session".into(),
                cwd: "/tmp/repo".into(),
                in_repository: Some(true),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        for entry in entries {
            let id = entry.id();
            room.order.push(id);
            room.entries.insert(id, entry);
        }
        room
    }

    fn make_state(
        room: RoomState,
        role: &str,
        sessions_scope: Option<Vec<u64>>,
        worktree_released: Option<WorktreeReleased>,
    ) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.user.id = "u-me".into();
        st.app.user.name = "Tester".into();
        st.app.user.role = role.into();
        st.app.user.sessions = sessions_scope;
        st.app.models.push(ModelSummary {
            provider: "anthropic".into(),
            id: "claude-opus-4-6".into(),
            name: "Claude Opus 4.6".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec![],
            scoped: None,
            sign_in: None,
        });
        let cid = room.header.id;
        st.app.sessions.push(SessionListItem {
            id: cid,
            title: Some(room.header.title.clone()),
            cwd: room.header.cwd.clone(),
            worktree_released,
            ..SessionListItem::default()
        });
        st.app.rooms.insert(cid, room);
        st.app.active_session = Some(cid);
        (st, rx)
    }

    fn run_ui(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1440.0, 900.0),
            Env::new(true, 1.0),
        );
        for step in 0..3 {
            rt.frame(step as f64 * 0.1);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b107b_p078_resend_same_model_from_assistant_uses_preceding_user_id() {
        let room = make_room(vec![
            user_entry(1, "Explain the borrow checker"),
            assistant_entry(2, "Running a tool", Some("toolUse")),
            tool_entry(3),
            assistant_entry(4, "Here is the final answer.", Some("stop")),
        ]);
        let (mut st, mut rx) = make_state(room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 4 });
        let mut rt = run_ui(st);

        assert_no_horizontal_overflow(&rt, "message-actions", "message sheet assistant");
        assert!(has_key(&rt, "msg-act-fork"));
        assert!(has_key(&rt, "msg-act-resend-same"));

        rt.click("msg-act-resend-same");
        rt.frame(0.4);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::ResendEntry {
                    id: 101,
                    entry_id: 1,
                    text: None,
                    model: None,
                    worktree: false,
                }
            )),
            "expected ResendEntry for user entry 1, got: {cmds:?}"
        );
    }

    #[test]
    fn b107b_p078_resend_another_model_from_assistant_uses_preceding_user_id() {
        let room = make_room(vec![
            user_entry(1, "Explain the borrow checker"),
            assistant_entry(4, "Here is the final answer.", Some("stop")),
        ]);
        let (mut st, mut rx) = make_state(room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 4 });
        let mut rt = run_ui(st);

        rt.click("msg-act-resend-model");
        rt.frame(0.4);
        rt.frame(0.5);
        rt.click("resend-model-anthropic-claude-opus-4-6");
        rt.frame(0.6);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::ResendEntry {
                    id: 101,
                    entry_id: 1,
                    text: None,
                    model: Some((prov, mid)),
                    worktree: false,
                } if prov == "anthropic" && mid == "claude-opus-4-6"
            )),
            "expected ResendEntry with model for user entry 1, got: {cmds:?}"
        );
    }

    #[test]
    fn b107b_p078_edit_and_send_from_assistant_prefills_prompt_and_resends_user_id() {
        let room = make_room(vec![
            user_entry(1, "Explain the borrow checker"),
            assistant_entry(4, "Here is the final answer.", Some("stop")),
        ]);
        let (mut st, mut rx) = make_state(room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 4 });
        let mut rt = run_ui(st);

        rt.click("msg-act-edit");
        rt.frame(0.4);
        rt.frame(0.5);

        assert!(rt.state.message_sheet_edit_mode);
        assert_eq!(
            rt.state.message_sheet_edit_text,
            "Explain the borrow checker",
            "edit box must prefill with the preceding user prompt, not the reply"
        );

        rt.click("msg-act-edit-send");
        rt.frame(0.6);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::ResendEntry {
                    id: 101,
                    entry_id: 1,
                    text: Some(txt),
                    model: None,
                    worktree: false,
                } if txt == "Explain the borrow checker"
            )),
            "expected ResendEntry for user entry 1 with prompt text, got: {cmds:?}"
        );
    }

    #[test]
    fn b107b_p078_assistant_without_preceding_user_hides_resend_keeps_fork() {
        let room = make_room(vec![assistant_entry(10, "Opening reply", Some("stop"))]);
        let (mut st, _rx) = make_state(room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 10 });
        let rt = run_ui(st);

        assert!(has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-edit"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
        assert!(!has_key(&rt, "msg-act-resend-model"));
    }

    #[test]
    fn b107b_p077_viewer_hides_fork_and_resend_rows() {
        let room = make_room(vec![
            user_entry(1, "Prompt"),
            assistant_entry(4, "Reply", Some("stop")),
        ]);
        let (mut st, _rx) = make_state(room, "viewer", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 4 });
        let rt = run_ui(st);

        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-edit"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
        assert!(!has_key(&rt, "msg-act-resend-model"));
        assert!(!has_key(&rt, "msg-sheet-wt-toggle"));
        assert!(has_key(&rt, "msg-act-copy"));
    }

    /// Part 1 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_1() {
        // 1. Subagent room hides fork and resend.
        let mut sub_room = make_room(vec![
            user_entry(1, "Task"),
            assistant_entry(2, "Done", Some("stop")),
        ]);
        sub_room.header.kind = "subagent".into();
        let (mut st, _rx) = make_state(sub_room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 2 });
        let rt = run_ui(st);
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
        assert!(!has_key(&rt, "msg-act-edit"));
    }

    /// Part 2 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_2() {
        // 2. Scoped user (invited to one session) hides fork and resend.
        let room = make_room(vec![
            user_entry(1, "Task"),
            assistant_entry(2, "Done", Some("stop")),
        ]);
        let (mut st, _rx) = make_state(room, "collaborator", Some(vec![101]), None);
        st.open_overlay(Overlay::MessageActions { entry_id: 2 });
        let rt = run_ui(st);
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
    }

    /// Part 3 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_3() {
        // 3. Released worktree hides fork and resend and shows notice without overflow.
        let room = make_room(vec![
            user_entry(1, "Task"),
            assistant_entry(2, "Done", Some("stop")),
        ]);
        let (mut st, _rx) = make_state(
            room,
            "owner",
            None,
            Some(WorktreeReleased {
                branch: "wt-1".into(),
                source: Some("main".into()),
                at: 1000,
                state: "released".into(),
            }),
        );
        st.open_overlay(Overlay::MessageActions { entry_id: 2 });
        let rt = run_ui(st);
        assert_no_horizontal_overflow(&rt, "message-actions", "released worktree notice");
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
        assert!(!has_key(&rt, "msg-sheet-wt-toggle"));
        assert!(has_key(&rt, "msg-sheet-wt-released"));
    }

    /// Part 4 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_4(room: RoomState) {
        // 4. User entry hides Fork from here, keeps Edit & Send again.
        let (mut st, _rx) = make_state(room.clone(), "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 1 });
        let rt = run_ui(st);
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(has_key(&rt, "msg-act-edit"));
        assert!(has_key(&rt, "msg-act-resend-same"));
        assert!(has_key(&rt, "msg-act-resend-model"));
    }

    /// Part 5 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_5(room: RoomState) {
        // 5. ToolResult entry hides Fork and Resend.
        let (mut st, _rx) = make_state(room.clone(), "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 3 });
        let rt = run_ui(st);
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-edit"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
        assert!(!has_key(&rt, "msg-act-resend-model"));
    }

    /// Part 6 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_6(room: RoomState) {
        // 6. Unfinished toolUse assistant reply hides Fork from here, keeps Resend.
        let (mut st, _rx) = make_state(room.clone(), "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 2 });
        let rt = run_ui(st);
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(has_key(&rt, "msg-act-resend-same"));
    }

    /// Part 7 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_7(room: RoomState) {
        // 7. Non-prefixed module-presented user entry hides Fork and Resend.
        let (mut st, _rx) = make_state(room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 5 });
        let rt = run_ui(st);
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-edit"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
        assert!(!has_key(&rt, "msg-act-resend-model"));
    }

    /// Part 8 of `b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b107b_part_8() {
        // 8. PiP room hides Fork and Resend.
        let mut pip_room = make_room(vec![
            user_entry(1, "Hey PiP"),
            assistant_entry(2, "Hi there", Some("stop")),
        ]);
        pip_room.header.pip = Some(true);
        let (mut st, _rx) = make_state(pip_room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 2 });
        let rt = run_ui(st);
        assert!(!has_key(&rt, "msg-act-fork"));
        assert!(!has_key(&rt, "msg-act-edit"));
        assert!(!has_key(&rt, "msg-act-resend-same"));
        assert!(!has_key(&rt, "msg-act-resend-model"));
    }

    #[test]
    fn b107b_p077_subagent_scoped_released_worktree_and_entry_kind_rules() {
        b107b_part_1();
        b107b_part_2();
        b107b_part_3();
        let room = make_room(vec![
            user_entry(1, "Task"),
            assistant_entry(2, "Calling tool", Some("toolUse")),
            tool_entry(3),
            assistant_entry(4, "Done", Some("stop")),
            presented_user_entry(5, "Module event", false),
        ]);
        b107b_part_4(room.clone());
        b107b_part_5(room.clone());
        b107b_part_6(room.clone());
        b107b_part_7(room);
        b107b_part_8();
    }

    /// Part 1 of `b318d_p079_message_sheet_sets_mode_for_kind`, in its own frame so that its
    /// `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b318d_part_1(room: RoomState) {
        // Regular user entry must not show the presentation choice section.
        let (mut st, _rx) = make_state(room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 14 });
        let rt_plain = run_ui(st);
        assert!(
            !has_key(&rt_plain, "msg-sheet-presentation-choice"),
            "P-079: plain user entry must not show presentation mode choice"
        );
    }

    /// Part 2 of `b318d_p079_message_sheet_sets_mode_for_kind`, in its own frame so that its
    /// `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b318d_part_2(room: RoomState) {
        // Presented user entry shows Show / Fold / Hide segmented control and updates kind mode.
        let (mut st, mut rx) = make_state(room, "owner", None, None);
        st.open_overlay(Overlay::MessageActions { entry_id: 11 });
        let mut rt = run_ui(st);

        assert_no_horizontal_overflow(&rt, "message-actions", "message sheet presentation choice");
        assert!(
            has_key(&rt, "msg-sheet-presentation-choice"),
            "P-079: presented user entry must show presentation choice in message sheet"
        );
        assert!(has_key(&rt, "msg-pres-mode-open"));
        assert!(has_key(&rt, "msg-pres-mode-folded"));
        assert!(has_key(&rt, "msg-pres-mode-hidden"));

        // Switch to Show ("open"): sets mode for x.deploy.run, leaves x.other.note untouched,
        // fetches clipped deploy entry, and updates transcript rows to full messages.
        rt.click("msg-pres-mode-open");
        rt.frame(0.4);
        rt.frame(0.5);
        assert_eq!(
            rt.state.presentation_mode.get("x.deploy.run").map(String::as_str),
            Some("open")
        );
        assert!(
            !rt.state.presentation_mode.contains_key("x.other.note"),
            "P-079: setting mode for one kind must not alter other kinds"
        );
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadFullEntry {
                    id: 101,
                    entry_id: 11,
                }
            )),
            "P-079: switching to open must dispatch LoadFullEntry for clipped entries of that kind, got {cmds:?}"
        );
        assert!(
            has_key(&rt, "primary-user-12-card") || has_key(&rt, "primary-user-12"),
            "P-079: switching x.deploy.run to open must draw matching transcript entries as messages"
        );
        assert!(
            has_key(&rt, "primary-presented-13-head"),
            "P-079: other kind must remain folded"
        );

        // Switch to Hide ("hidden"): sets mode to "hidden" and hides both deploy entries.
        rt.click("msg-pres-mode-hidden");
        rt.frame(0.6);
        rt.frame(0.7);
        assert_eq!(
            rt.state.presentation_mode.get("x.deploy.run").map(String::as_str),
            Some("hidden")
        );
        assert!(
            has_key(&rt, "primary-presented-11-anchor")
                && has_key(&rt, "primary-presented-12-anchor"),
            "P-079: switching x.deploy.run to hidden must draw hidden anchors for all entries of that kind"
        );
        assert!(
            has_key(&rt, "primary-presented-13-head"),
            "P-079: hiding x.deploy.run must leave x.other.note folded"
        );

        // Switch back to Fold ("folded"): sets mode to "folded" and restores folded lines.
        rt.click("msg-pres-mode-folded");
        rt.frame(0.8);
        rt.frame(0.9);
        assert_eq!(
            rt.state.presentation_mode.get("x.deploy.run").map(String::as_str),
            Some("folded")
        );
        assert!(
            has_key(&rt, "primary-presented-11-head") && has_key(&rt, "primary-presented-12-head"),
            "P-079: switching back to folded must restore folded lines"
        );
    }

    /// Part 3 of `b318d_p079_message_sheet_sets_mode_for_kind`, in its own frame so that its
    /// `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b318d_part_3() {
        // Long unspaced presentation label inside MessageSheet wraps cleanly without overflow.
        let long_room = make_room(vec![ClientEntry::User {
            id: 99,
            text: "Long label payload".into(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: Some(EntryPresentation {
                entry_kind: "x.deploy.long".into(),
                label: "VeryLongUnspacedExtensionPresentationLabelForOverflowCheckInMessageSheet"
                    .into(),
                summary: None,
                clipped: None,
                prefixed: false,
            }),
        }]);
        let (mut st_long, _rx_long) = make_state(long_room, "owner", None, None);
        st_long.open_overlay(Overlay::MessageActions { entry_id: 99 });
        let rt_long = run_ui(st_long);
        assert_no_horizontal_overflow(
            &rt_long,
            "message-actions",
            "message sheet presentation choice with long label",
        );
    }

    #[test]
    fn b318d_p079_message_sheet_sets_mode_for_kind() {
        let clipped_deploy = ClientEntry::User {
            id: 11,
            text: "Clipped deploy log body".into(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: Some(EntryPresentation {
                entry_kind: "x.deploy.run".into(),
                label: "Deploy".into(),
                summary: Some("prod".into()),
                clipped: Some(4096),
                prefixed: false,
            }),
        };
        let second_deploy = ClientEntry::User {
            id: 12,
            text: "Second deploy body".into(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: Some(EntryPresentation {
                entry_kind: "x.deploy.run".into(),
                label: "Deploy".into(),
                summary: Some("staging".into()),
                clipped: None,
                prefixed: false,
            }),
        };
        let other_kind = ClientEntry::User {
            id: 13,
            text: "Other module body".into(),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: Some(EntryPresentation {
                entry_kind: "x.other.note".into(),
                label: "Other".into(),
                summary: Some("memo".into()),
                clipped: None,
                prefixed: false,
            }),
        };
        let plain_user = user_entry(14, "Normal user message");

        let room = make_room(vec![
            clipped_deploy,
            second_deploy,
            other_kind,
            plain_user,
        ]);
        b318d_part_1(room.clone());
        b318d_part_2(room);
        b318d_part_3();
    }

    /// Reads the exact key/value order serialized under `"presentationMode"` in a saved prefs JSON
    /// file (bypassing `serde_json::Value`'s alphabetical `BTreeMap` object).
    fn saved_presentation_mode_order(path: &std::path::Path) -> Vec<(String, String)> {
        let raw = std::fs::read_to_string(path).expect("saved prefs json should be readable");
        let marker = "\"presentationMode\":";
        let start = raw
            .find(marker)
            .expect("saved prefs json must contain presentationMode")
            + marker.len();
        let after = &raw[start..];
        let open = after
            .find('{')
            .expect("presentationMode must serialize as a JSON object");
        let body = &after[open + 1..];
        let close = body
            .find('}')
            .expect("presentationMode object must close");
        let inner = &body[..close];

        let mut pairs = Vec::new();
        for line in inner.lines() {
            let trimmed = line.trim().trim_end_matches(',');
            if trimmed.is_empty() {
                continue;
            }
            let (raw_key, raw_val) = trimmed
                .split_once(':')
                .expect("presentationMode entry line must have key: value");
            let key: String =
                serde_json::from_str(raw_key.trim()).expect("key must be a JSON string");
            let val: String =
                serde_json::from_str(raw_val.trim()).expect("value must be a JSON string");
            pairs.push((key, val));
        }
        pairs
    }

    #[inline(never)]
    fn t122_check_order_and_noop(path: &std::path::Path) {
        let mut st = DesktopState::default();
        // Deliberately non-alphabetical insertion order.
        super::set_presentation_mode_for_kind(&mut st, "x.order.z", "open");
        super::set_presentation_mode_for_kind(&mut st, "x.order.a", "hidden");
        super::set_presentation_mode_for_kind(&mut st, "x.order.m", "folded");
        super::set_presentation_mode_for_kind(&mut st, "x.order.b", "open");
        super::set_presentation_mode_for_kind(&mut st, "x.order.y", "hidden");

        // Re-selecting the same mode is a no-op and must not move `x.order.z` to the end.
        super::set_presentation_mode_for_kind(&mut st, "x.order.z", "open");
        // Changing `x.order.a` to a different mode moves it to the end (newest).
        super::set_presentation_mode_for_kind(&mut st, "x.order.a", "open");
        // Invalid modes must be ignored.
        super::set_presentation_mode_for_kind(&mut st, "x.order.bad", "slides");

        st.to_local_prefs()
            .save_to(path)
            .expect("save order prefs");
        let saved = saved_presentation_mode_order(path);
        let expected: Vec<(String, String)> = vec![
            ("x.order.z".into(), "open".into()),
            ("x.order.m".into(), "folded".into()),
            ("x.order.b".into(), "open".into()),
            ("x.order.y".into(), "hidden".into()),
            ("x.order.a".into(), "open".into()),
        ];
        assert_eq!(
            saved, expected,
            "X-268: saved presentationMode keys must be oldest-first with updates moved to end"
        );
    }

    #[inline(never)]
    fn t122_fill_270_and_save(path: &std::path::Path) -> Vec<(String, String)> {
        let modes = ["open", "folded", "hidden"];
        let mut st = DesktopState::default();

        for i in 0..270usize {
            let kind = format!("x.mod.k{i:03}");
            super::set_presentation_mode_for_kind(&mut st, &kind, modes[i % modes.len()]);
        }

        // Runtime map must already be capped at 256 with the 14 oldest kinds evicted.
        assert_eq!(
            st.presentation_mode.len(),
            256,
            "X-268: runtime presentation_mode must cap at 256 kinds"
        );
        for i in 0..14usize {
            let old = format!("x.mod.k{i:03}");
            assert!(
                !st.presentation_mode.contains_key(&old),
                "X-268: oldest kind {old} must be evicted at run time past 256 kinds"
            );
        }

        // Same-mode choice on oldest surviving kind (`k014`, currently "hidden") is a no-op.
        assert_eq!(
            st.presentation_mode.get("x.mod.k014").map(String::as_str),
            Some("hidden")
        );
        super::set_presentation_mode_for_kind(&mut st, "x.mod.k014", "hidden");

        // Changing `k014` to a different mode moves it to the end without evicting `k015`.
        super::set_presentation_mode_for_kind(&mut st, "x.mod.k014", "open");
        assert_eq!(st.presentation_mode.len(), 256);
        assert!(st.presentation_mode.contains_key("x.mod.k015"));

        // Adding a 257th kind evicts `k015` (now the oldest), keeping `k014` near the end.
        super::set_presentation_mode_for_kind(&mut st, "x.mod.k270", "folded");
        assert_eq!(st.presentation_mode.len(), 256);
        assert!(
            !st.presentation_mode.contains_key("x.mod.k015"),
            "X-268: next-oldest kind k015 must be evicted once k014 moved to the end"
        );
        assert_eq!(
            st.presentation_mode.get("x.mod.k014").map(String::as_str),
            Some("open")
        );
        assert_eq!(
            st.presentation_mode.get("x.mod.k270").map(String::as_str),
            Some("folded")
        );

        st.to_local_prefs()
            .save_to(path)
            .expect("save capped prefs");

        let mut expected: Vec<(String, String)> = (16..270usize)
            .map(|i| (format!("x.mod.k{i:03}"), modes[i % modes.len()].to_string()))
            .collect();
        expected.push(("x.mod.k014".into(), "open".into()));
        expected.push(("x.mod.k270".into(), "folded".into()));

        let saved = saved_presentation_mode_order(path);
        assert_eq!(
            saved, expected,
            "X-268: saved presentationMode must preserve oldest-first order at 256 cap"
        );
        expected
    }

    #[inline(never)]
    fn t122_reload_and_evict_oldest(
        path_in: &std::path::Path,
        path_out: &std::path::Path,
        mut prev_order: Vec<(String, String)>,
    ) {
        let loaded = pp_state::LocalPrefs::load_from(path_in);
        let mut st = DesktopState::default();
        st.hydrate_from_prefs(loaded);

        assert_eq!(st.presentation_mode.len(), 256);
        super::set_presentation_mode_for_kind(&mut st, "x.mod.k271", "open");
        assert_eq!(st.presentation_mode.len(), 256);
        assert!(
            !st.presentation_mode.contains_key("x.mod.k016"),
            "X-268: after reload, adding a new kind must evict the oldest loaded kind (k016)"
        );

        st.to_local_prefs()
            .save_to(path_out)
            .expect("save reloaded prefs");

        prev_order.remove(0);
        prev_order.push(("x.mod.k271".into(), "open".into()));
        let saved = saved_presentation_mode_order(path_out);
        assert_eq!(
            saved, prev_order,
            "X-268: load -> update -> save must keep oldest-first order across restart"
        );
    }

    #[test]
    fn t122_x268_modes_save_oldest_first_and_cap_256() {
        let dir = std::env::temp_dir().join(format!("pp-t122-x268-{}", uuid::Uuid::new_v4()));
        let order_path = dir.join("order.json");
        let cap_path = dir.join("cap.json");
        let reload_path = dir.join("reload.json");

        t122_check_order_and_noop(&order_path);
        let expected_after_cap = t122_fill_270_and_save(&cap_path);
        t122_reload_and_evict_oldest(&cap_path, &reload_path, expected_after_cap);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn a11y20_active_descendant(rt: &Runtime<DesktopState>) -> Option<String> {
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
            serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
        find(&tree)
    }

    fn a11y20_has_state(rt: &Runtime<DesktopState>, key: &str, state: &str) -> bool {
        fn find(node: &serde_json::Value, key: &str) -> Option<serde_json::Value> {
            if node.get("key").and_then(serde_json::Value::as_str) == Some(key) {
                return Some(node.clone());
            }
            node.get("children")
                .and_then(serde_json::Value::as_array)
                .and_then(|kids| kids.iter().find_map(|c| find(c, key)))
        }
        let tree: serde_json::Value =
            serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
        find(&tree, key).is_some_and(|n| {
            n.get("states")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
        })
    }

    #[test]
    fn a11y20_x304_resend_model_listbox_keys() {
        let room = make_room(vec![
            user_entry(1, "Explain the borrow checker"),
            assistant_entry(4, "Here is the final answer.", Some("stop")),
        ]);
        let (mut st, mut rx) = make_state(room, "owner", None, None);
        st.app.models.push(ModelSummary {
            provider: "openai".into(),
            id: "gpt-5".into(),
            name: "GPT-5".into(),
            context_window: 128_000,
            reasoning: true,
            images: true,
            levels: vec![],
            scoped: None,
            sign_in: None,
        });
        st.app.models.push(ModelSummary {
            provider: "google".into(),
            id: "gemini-2-5-pro".into(),
            name: "Gemini 2.5 Pro".into(),
            context_window: 1_000_000,
            reasoning: true,
            images: true,
            levels: vec![],
            scoped: None,
            sign_in: None,
        });
        st.open_overlay(Overlay::MessageActions { entry_id: 4 });
        let mut rt = run_ui(st);
        let mut clock = 0.4;

        rt.click("msg-act-resend-model");
        for _ in 0..4 {
            clock += 0.1;
            rt.frame(clock);
        }

        let rows = [
            ("resend-model-anthropic-claude-opus-4-6", "Claude Opus 4.6"),
            ("resend-model-openai-gpt-5", "GPT-5"),
            ("resend-model-google-gemini-2-5-pro", "Gemini 2.5 Pro"),
        ];

        let list = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("msg-sheet-models-list"))
            .expect("X-304: `msg-sheet-models-list` listbox must render");
        assert_eq!(list.role, "listbox", "X-304: model list must have role `listbox`");
        assert!(
            list.accessible_name
                .as_deref()
                .is_some_and(|n| !n.trim().is_empty()),
            "X-304: model listbox must have a name"
        );

        for (key, visible_prefix) in rows {
            let row_el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("X-304: missing row `{key}`"));
            assert_eq!(row_el.role, "option", "X-304: `{key}` must have role `option`");
            assert!(
                row_el
                    .accessible_name
                    .as_deref()
                    .is_some_and(|n| n.starts_with(visible_prefix)),
                "X-304: `{key}` name {:?} must start with {visible_prefix:?}",
                row_el.accessible_name
            );
        }

        let audit_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("resend-model-") || k == "msg-sheet-models-list")
            })
            .collect();
        assert!(
            audit_issues.is_empty(),
            "X-304: resend model list must have zero a11y audit issues: {audit_issues:#?}"
        );

        let field = rt.presented_focus_key().map(str::to_owned);
        assert!(field.is_some(), "X-304: filter field must be focused");
        assert_eq!(
            a11y20_active_descendant(&rt).as_deref(),
            Some(rows[0].0),
            "X-304: focused filter field must name the first model as activeDescendant"
        );
        assert!(
            a11y20_has_state(&rt, rows[0].0, "selected"),
            "X-304: first model must be selected"
        );
        assert!(
            a11y20_has_state(&rt, rows[1].0, "unselected"),
            "X-304: second model must be unselected"
        );

        for (key, want) in [
            (rune::Key::Down, 1usize),
            (rune::Key::Down, 2),
            (rune::Key::Up, 1),
            (rune::Key::Up, 0),
            (rune::Key::Up, 2),
        ] {
            rt.key(rune::KeyEvent {
                key: key.clone(),
                mods: rune::Mods::NONE,
            });
            for _ in 0..3 {
                clock += 0.1;
                rt.frame(clock);
            }
            assert_eq!(
                rt.presented_focus_key().map(str::to_owned),
                field,
                "X-304: {key:?} must keep focus in the filter field"
            );
            assert_eq!(
                a11y20_active_descendant(&rt).as_deref(),
                Some(rows[want].0),
                "X-304: {key:?} must select `{}`",
                rows[want].0
            );
            assert!(
                a11y20_has_state(&rt, rows[want].0, "selected"),
                "X-304: `{}` must be selected after {key:?}",
                rows[want].0
            );
        }

        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        for _ in 0..3 {
            clock += 0.1;
            rt.frame(clock);
        }

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::ResendEntry {
                    id: 101,
                    entry_id: 1,
                    text: None,
                    model: Some((prov, mid)),
                    worktree: false,
                } if prov == "google" && mid == "gemini-2-5-pro"
            )),
            "X-304: Return must resend with the active option (google/gemini-2-5-pro), got {cmds:?}"
        );
        assert!(
            rt.state.overlay.is_none(),
            "X-304: Return must close the message actions overlay"
        );
    }
}

