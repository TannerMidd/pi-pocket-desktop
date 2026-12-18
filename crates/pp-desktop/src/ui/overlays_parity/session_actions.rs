
use pp_protocol::types::ConversationId;
use pp_state::{ActiveModal, AppAction, Priority};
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

    // X-83: the one unread rule of the list (`Priority::unread`), with the marks of Mark unread.
    let is_unread = item.is_some_and(|it| Priority::new(&s.app).unread(it));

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
            // X-84, as web `sheets/session.js`: Mark read clears the seen gap and the mark; Mark
            // unread keeps a mark in this app until the session opens. Not for an archived one.
            .children((!is_archived).then(|| {
                sheet_action_row(
                    "sa-read",
                    if is_unread { &icons::CHECK } else { &icons::EYE },
                    if is_unread { "Mark read" } else { "Mark unread" },
                    "In this app",
                    false,
                    k,
                    t,
                    move |st| {
                        let marked = if is_unread {
                            st.maybe_mark_seen(session_id);
                            st.app.seen_clock.set_unread(session_id, false)
                        } else {
                            st.app.seen_clock.set_unread(session_id, true)
                        };
                        if marked {
                            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        }
                        close_parity_overlay(st);
                    },
                )
            }))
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


#[cfg(test)]
mod tests {
    use pp_state::{Priority, SidebarTab};
    use rune::{Env, Runtime};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::rect_of;

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 900.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    /// X-84: Mark unread on a run older than `since` (old news by the seen rule) puts the session
    /// in Ready to read with its unread mark, in this app only; opening it clears the mark.
    #[test]
    fn t41_x84_mark_unread_on_an_old_run_shows_it_unread_until_opened() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        let ended = st.app.session_by_id(106).and_then(|s| s.ended_at).expect("106 ended");
        st.app.seen_clock.since = Some(ended + 1);
        st.app.seen_at.remove(&106);
        let seen_before = st.app.seen_at.clone();
        st.open_overlay(Overlay::SessionActions { session_id: 106 });

        let mut rt = run(st);
        let _ = rect_of(&rt, "sess-row-quiet-106");
        rt.click("sa-read");
        rt.frame(2.5);
        assert!(rt.state.app.seen_clock.is_unread(106), "marked unread here");
        assert_eq!(rt.state.app.seen_at, seen_before, "no seen mark changes");
        let _ = rect_of(&rt, "sess-row-ready-106");
        let _ = rect_of(&rt, "sess-unread-dot-ready-106");
        assert!(!has_key(&rt, "sess-row-quiet-106"));

        // The sheet now offers Mark read, which clears the mark again.
        rt.state.open_overlay(Overlay::SessionActions { session_id: 106 });
        rt.invalidate();
        rt.frame(3.0);
        assert!(
            rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some("Mark read")),
            "a marked session offers Mark read"
        );
        rt.click("sa-read");
        rt.frame(3.5);
        assert!(!rt.state.app.seen_clock.is_unread(106));
        let sess = rt.state.app.session_by_id(106).expect("106");
        assert!(!Priority::new(&rt.state.app).unread(sess), "read again");

        // Mark unread again, then open it: opening clears the mark.
        rt.state.open_overlay(Overlay::SessionActions { session_id: 106 });
        rt.invalidate();
        rt.frame(4.0);
        rt.click("sa-read");
        rt.frame(4.5);
        assert!(rt.state.app.seen_clock.is_unread(106));
        rt.click("sess-main-ready-106");
        rt.frame(5.0);
        assert_eq!(rt.state.app.active_session, Some(106));
        assert!(!rt.state.app.seen_clock.is_unread(106), "opening clears the mark");
    }
}
