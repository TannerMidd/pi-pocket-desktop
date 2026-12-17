
use pp_protocol::types::{
    ClientBlock, ClientEntry,
    ModelSummary,
};
use pp_state::{ActiveModal, AppAction};
use rune::{
    Cursor, El, ScrollSpec, TextEdit, Tx, col, row, text,
};
use rune_kit::{Kit, ScrollBar, TextArea, TextInput};

use crate::app_state::{DesktopState, full_entry_markdown};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, checkbox_box, push_modal,
};

use super::find::entry_searchable_text;
use super::widgets::{overlay_edit_text, truncate_chars, collapse_whitespace, worktree_preview_banner, empty_state_box, parity_modal_header, icon_primary_button, icon_secondary_button, sheet_action_row};
use super::{EDIT_PREFIX, KEY_MSG_MODEL, close_parity_overlay};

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

