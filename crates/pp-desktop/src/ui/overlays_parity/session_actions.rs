
use pp_protocol::types::ConversationId;
use pp_state::{ActiveModal, AppAction};
use rune::{
    Cursor, El, ScrollSpec, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    path_basename, push_modal,
};

use super::widgets::{parity_modal_header, icon_primary_button, sheet_action_row};
use super::{EDIT_PREFIX, KEY_EDIT_TAGS, close_parity_overlay};

// ===========================================================================
// 3. Overlay::SessionActions { session_id } (SessionSheet)
// ===========================================================================

pub(super) fn push_session_actions(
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

