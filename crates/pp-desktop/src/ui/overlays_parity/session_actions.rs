
use pp_protocol::types::ConversationId;
use pp_state::{ActiveModal, AppAction, Priority};
use rune::{
    Cursor, El, Icon, ScrollSpec, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput, headless};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};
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
    let is_pinned = !is_archived && s.app.pinned_sessions.contains(&session_id);
    let active_pins: Vec<ConversationId> = s
        .app
        .pinned_sessions
        .iter()
        .copied()
        .filter(|each| {
            s.app
                .session_by_id(*each)
                .is_some_and(|one| !one.is_archived())
        })
        .collect();
    let can_move_pin_top = is_pinned && active_pins.first().copied() != Some(session_id);
    let can_move_pin_bottom = is_pinned && active_pins.last().copied() != Some(session_id);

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
            .children((!is_archived).then(|| {
                sheet_action_row(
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
                )
            }))
            .children(can_move_pin_top.then(|| {
                action_row_button(
                    "sa-pin-top",
                    &icons::PIN,
                    "Move pin to top",
                    "First in pin order",
                    false,
                    k,
                    t,
                    move |st| {
                        st.app.move_pin_session(session_id, false);
                        st.save_prefs();
                        close_parity_overlay(st);
                    },
                )
            }))
            .children(can_move_pin_bottom.then(|| {
                action_row_button(
                    "sa-pin-bottom",
                    &icons::PIN,
                    "Move pin to bottom",
                    "Last in pin order",
                    false,
                    k,
                    t,
                    move |st| {
                        st.app.move_pin_session(session_id, true);
                        st.save_prefs();
                        close_parity_overlay(st);
                    },
                )
            }))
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
                            st.save_prefs();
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
    let copy_link = session_link(s, session_id);
    body = body.child(
        col()
            .w_full()
            .gap(2.0)
            .child(
                el().px(12.0)
                    .pb(4.0)
                    .child(text("EXPORT & PATH").font(k.ty.small_medium).color(t.faint)),
            )
            .children(copy_link.map(|url| {
                action_row_button_tx(
                    "sa-copy-link",
                    &icons::COPY,
                    "Copy link",
                    "Other signed-in devices can open it",
                    k,
                    t,
                    move |st: &mut DesktopState, tx: &mut Tx| {
                        tx.copy(url.clone());
                        st.app.push_notice(
                            "info",
                            "Link copied. Other signed-in devices can open it.",
                        );
                        close_parity_overlay(st);
                    },
                )
            }))
            .child({
                let path_hint = if cwd.is_empty() {
                    "—"
                } else {
                    path_basename(&cwd)
                };
                let content = kit_focus_ring(
                    row()
                        .key("sa-copy-path")
                        .w_full()
                        .min_h(24.0)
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
                            text("Copy folder path")
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            text(path_hint)
                                .font(k.ty.mono)
                                .color(t.muted)
                                .truncate()
                                .max_w(220.0)
                                .a11y_hidden(),
                        )
                        .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint).a11y_hidden()),
                    k,
                );
                headless::Button::new(content)
                    .label("Copy folder path")
                    .description(if cwd.is_empty() {
                        "No folder path"
                    } else {
                        cwd.as_str()
                    })
                    .press_on_return(true)
                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                        tx.copy(cwd_copy.clone());
                        st.app.push_notice("info", "Copied folder path");
                        close_parity_overlay(st);
                    })
                    .build()
            })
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

    // Group: Session list (Select / Deselect all, web `sheets/session.js:145-154`, P-019)
    let selected_count = s.app.multi_selected.len();
    body = body.child(
        col()
            .w_full()
            .gap(2.0)
            .child(
                el().px(12.0)
                    .pb(4.0)
                    .child(text("SESSION LIST").font(k.ty.small_medium).color(t.faint)),
            )
            .child(if selected_count > 0 {
                let hint = format!("{selected_count} selected");
                action_row_button(
                    "sa-deselect-all",
                    &icons::CLOSE,
                    "Deselect all",
                    &hint,
                    false,
                    k,
                    t,
                    move |st| {
                        st.app.multi_selected.clear();
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        close_parity_overlay(st);
                    },
                )
            } else {
                action_row_button(
                    "sa-select",
                    &icons::CHECK,
                    "Select",
                    "Start bulk selection",
                    false,
                    k,
                    t,
                    move |st| {
                        st.app.multi_selected.insert(session_id);
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        close_parity_overlay(st);
                    },
                )
            }),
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
            .children(crate::ui::overlays::is_owner(s).then(|| {
                sheet_action_row(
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
                )
            })),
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

fn session_link(s: &DesktopState, session_id: ConversationId) -> Option<String> {
    let normalized = pp_state::normalize_origin(&s.app.server_url)?;
    let origin = normalized
        .strip_prefix("https://")
        .and_then(|rest| rest.strip_suffix(":443"))
        .map(|host| format!("https://{host}"))
        .or_else(|| {
            normalized
                .strip_prefix("http://")
                .and_then(|rest| rest.strip_suffix(":80"))
                .map(|host| format!("http://{host}"))
        })
        .unwrap_or(normalized);
    Some(format!("{origin}/s/{session_id}"))
}

#[allow(clippy::too_many_arguments)]
fn action_row_visual(
    key: &str,
    icon: &'static Icon,
    label: &str,
    hint: &str,
    danger: bool,
    k: &Kit,
    t: &PocketTokens,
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
        .child(icons::svg(icon, 15.0, icon_fg).a11y_hidden())
        .child(
            text(label)
                .font(k.ty.ui_medium)
                .color(fg)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(hint)
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
                .max_w(220.0),
        )
        .child(
            icons::svg(
                &icons::CHEVRON_RIGHT,
                13.0,
                if danger { t.err.alpha(0.75) } else { t.faint },
            )
            .a11y_hidden(),
        )
}

#[allow(clippy::too_many_arguments)]
fn action_row_button(
    key: &str,
    icon: &'static Icon,
    label: &str,
    hint: &str,
    danger: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content = action_row_visual(key, icon, label, hint, danger, k, t);
    sheet_button(content, label, false, k, on_press).description(hint)
}

#[allow(clippy::too_many_arguments)]
fn action_row_button_tx(
    key: &str,
    icon: &'static Icon,
    label: &str,
    hint: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let content = kit_focus_ring(
        action_row_visual(key, icon, label, hint, false, k, t)
            .cursor(Cursor::Pointer)
            .hit(),
        k,
    );
    headless::Button::new(content)
        .label(label)
        .description(hint)
        .press_on_return(true)
        .on_press(on_press)
        .build()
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

    fn b226e_find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected visible element with key `{key}`"))
    }

    fn b226e_hello(user: &str, now: u64) -> crate::worker::BackendEvent {
        let server: pp_protocol::types::ServerMeta =
            serde_json::from_value(serde_json::json!({ "now": now })).expect("server meta");
        crate::worker::BackendEvent::Server(pp_protocol::types::ServerEvent::Hello(Box::new(
            pp_protocol::types::HelloPayload {
                connection: format!("conn-{user}-{now}"),
                user: pp_protocol::types::UserInfo {
                    id: user.into(),
                    name: user.into(),
                    role: "owner".into(),
                    sessions: None,
                },
                users: Vec::new(),
                models: Vec::new(),
                guard: pp_protocol::types::GuardStatus::default(),
                server,
                folder_favorites: Vec::new(),
                themes: Vec::new(),
            },
        )))
    }

    fn b226e_connect(st: &mut DesktopState, url: &str, user: &str, now: u64) {
        if !st.app.server_url.is_empty()
            && pp_state::normalize_server_url(&st.app.server_url)
                != pp_state::normalize_server_url(url)
        {
            st.forget_server_scope();
        }
        st.app.server_url = url.into();
        st.take_backend_event(crate::worker::BackendEvent::Server(
            pp_protocol::types::ServerEvent::Connected { url: url.into() },
        ));
        st.take_backend_event(b226e_hello(user, now));
    }

    fn b226e_make_session(id: u64, title: &str, updated_at: u64) -> pp_protocol::types::SessionListItem {
        pp_protocol::types::SessionListItem {
            id,
            title: Some(title.into()),
            cwd: "/tmp/work".into(),
            updated_at,
            ..Default::default()
        }
    }

    #[inline(never)]
    fn b226e_run_copy_link() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.server_url = "https://pocket.example.test/".into();
        st.app.active_session = Some(101);
        st.open_overlay(Overlay::SessionActions { session_id: 106 });

        let mut rt = run(st);
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        let copy_el = b226e_find_el(&rt, "sa-copy-link");
        assert_eq!(copy_el.role, "button", "P-015: Copy link must be a button");
        assert!(copy_el.focusable, "P-015: Copy link must be keyboard focusable");
        let name = copy_el
            .accessible_name
            .as_deref()
            .or(copy_el.label.as_deref())
            .unwrap_or_default();
        assert_eq!(name, "Copy link");
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "session-actions-panel",
            "P-015 copy link row",
        );

        rt.click("sa-copy-link");
        rt.frame(2.5);

        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("https://pocket.example.test/s/106"),
            "P-015: Copy link must copy <origin>/s/<id> for the row's session"
        );
        assert_eq!(rt.state.overlay, None, "P-015: Copy link closes the menu");
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Link copied")),
            "P-015: Copy link must push a confirmation notice, got {:?}",
            rt.state.app.notices
        );
    }

    /// P-015: The row menu offers Copy link (`<origin>/s/<id>`) as a keyboard button.
    #[test]
    fn b226e_p015_row_menu_copy_link() {
        b226e_run_copy_link();
    }

    #[inline(never)]
    fn b226e_pin_and_reorder_then_save(prefs_path: &std::path::Path) {
        let mut st = DesktopState::new_with_demo(None, None, false);
        b226e_connect(&mut st, "http://127.0.0.1:4173", "alice", 10_000);
        // Deliberately give 101 > 102 > 103 in updated_at so user pin order [103, 102, 101]
        // disagrees with recency order.
        st.app.sessions = vec![
            b226e_make_session(101, "First newest", 30_000),
            b226e_make_session(102, "Second middle", 20_000),
            b226e_make_session(103, "Third oldest", 10_000),
            b226e_make_session(104, "Unpinned", 40_000),
        ];
        st.app.toggle_pin_session(101);
        st.app.toggle_pin_session(102);
        st.app.toggle_pin_session(103);

        // Open row menu on 103 (currently bottom pin): Move pin to top should appear; bottom should not.
        st.open_overlay(Overlay::SessionActions { session_id: 103 });
        let mut rt = run(st);
        let top_el = b226e_find_el(&rt, "sa-pin-top");
        assert_eq!(top_el.role, "button");
        assert!(top_el.focusable);
        assert!(!has_key(&rt, "sa-pin-bottom"), "bottom pin must not offer Move pin to bottom");
        rt.click("sa-pin-top");
        rt.frame(2.5);

        // Order is now [103, 101, 102]. Move 101 to bottom -> [103, 102, 101].
        rt.state
            .open_overlay(Overlay::SessionActions { session_id: 101 });
        rt.invalidate();
        rt.frame(3.0);
        assert!(has_key(&rt, "sa-pin-top"), "middle pin offers Move pin to top");
        let bot_el = b226e_find_el(&rt, "sa-pin-bottom");
        assert_eq!(bot_el.role, "button");
        assert!(bot_el.focusable);
        rt.click("sa-pin-bottom");
        rt.frame(3.5);

        let shortcut_ids: Vec<u64> = rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(
            shortcut_ids,
            vec![103, 102, 101, 104],
            "P-016: shortcut order must follow user pin order before unpinned sessions"
        );

        let prefs = rt.state.to_local_prefs();
        prefs.save_to(prefs_path).expect("save prefs");
    }

    #[inline(never)]
    fn b226e_restart_and_check_pin_order(prefs_path: &std::path::Path) {
        let loaded = pp_state::LocalPrefs::load_from(prefs_path);
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.server_url = String::new();
        st.hydrate_from_prefs(loaded);

        // Before hello of server A, scope has not restored A's pins.
        b226e_connect(&mut st, "http://127.0.0.1:4174", "alice", 11_000);
        st.app.sessions = vec![
            b226e_make_session(101, "Other A", 30_000),
            b226e_make_session(103, "Other C", 10_000),
        ];
        assert!(
            st.app.pinned_sessions.is_empty(),
            "P-016: another server must not inherit server A's pins"
        );

        // Connecting back to server A as alice restores the exact pin order [103, 102, 101].
        b226e_connect(&mut st, "http://127.0.0.1:4173", "alice", 12_000);
        st.app.sessions = vec![
            b226e_make_session(101, "First newest", 30_000),
            b226e_make_session(102, "Second middle", 20_000),
            b226e_make_session(103, "Third oldest", 10_000),
            b226e_make_session(104, "Unpinned", 40_000),
        ];
        let shortcut_ids: Vec<u64> = st
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(
            shortcut_ids,
            vec![103, 102, 101, 104],
            "P-016: pin order must survive restart in the server/person scope"
        );
    }

    /// P-016: Pins keep user order via Move pin to top/bottom, shortcut order follows it,
    /// and prefs keep it per server and person across a restart.
    #[test]
    fn b226e_p016_pin_order_kept_after_restart() {
        let dir = std::env::temp_dir().join(format!("pp-b226e-p016-{}", uuid::Uuid::new_v4()));
        let prefs_path = dir.join("prefs.json");
        b226e_pin_and_reorder_then_save(&prefs_path);
        b226e_restart_and_check_pin_order(&prefs_path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[inline(never)]
    fn b226e_run_select_from_menu() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        assert!(st.app.multi_selected.is_empty());
        st.open_overlay(Overlay::SessionActions { session_id: 106 });

        let mut rt = run(st);
        let sel_el = b226e_find_el(&rt, "sa-select");
        assert_eq!(sel_el.role, "button", "P-019: Select must be a button");
        assert!(sel_el.focusable, "P-019: Select must be keyboard focusable");
        let name = sel_el
            .accessible_name
            .as_deref()
            .or(sel_el.label.as_deref())
            .unwrap_or_default();
        assert_eq!(name, "Select");
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "session-actions-panel",
            "P-019 select row",
        );

        rt.update(|_, tx| tx.scroll_into_view_in("session-actions-scroll", "sa-select"));
        rt.frame(2.2);
        rt.click("sa-select");
        rt.frame(2.5);

        assert_eq!(rt.state.overlay, None, "P-019: Select closes the menu");
        assert_eq!(rt.state.app.multi_selected.len(), 1);
        assert!(
            rt.state.app.multi_selected.contains(&106),
            "P-019: Select starts selection with this session"
        );
        assert!(
            has_key(&rt, "select-bar-archive"),
            "P-019: sidebar bulk select bar must appear once a session is selected"
        );

        // Reopening the menu while selection is active offers Deselect all.
        rt.state
            .open_overlay(Overlay::SessionActions { session_id: 106 });
        rt.invalidate();
        rt.frame(3.0);
        let desel_el = b226e_find_el(&rt, "sa-deselect-all");
        assert_eq!(desel_el.role, "button");
        assert!(desel_el.focusable);
        rt.update(|_, tx| tx.scroll_into_view_in("session-actions-scroll", "sa-deselect-all"));
        rt.frame(3.2);
        rt.click("sa-deselect-all");
        rt.frame(3.5);
        assert!(
            rt.state.app.multi_selected.is_empty(),
            "P-019: Deselect all clears selection"
        );
        assert!(!has_key(&rt, "select-bar-archive"));
    }

    /// P-019: Row menu offers Select to start bulk selection with this session,
    /// and Deselect all once a selection is active.
    #[test]
    fn b226e_p019_select_from_menu() {
        b226e_run_select_from_menu();
    }

    #[inline(never)]
    fn b226e_mark_unread_and_save(prefs_path: &std::path::Path) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        b226e_connect(&mut st, "http://127.0.0.1:4173", "alice", 20_000);
        let mut sess = b226e_make_session(106, "Finished task", 15_000);
        sess.ended_at = Some(15_000);
        st.app.sessions = vec![sess];
        st.app.seen_at.insert(106, 16_000);
        st.open_overlay(Overlay::SessionActions { session_id: 106 });

        let mut rt = run(st);
        rt.click("sa-read");
        rt.frame(2.5);

        assert!(
            rt.state.app.seen_clock.is_unread(106),
            "P-017: Mark unread keeps a local unread mark"
        );
        while let Ok(cmd) = rx.try_recv() {
            assert!(
                !matches!(cmd, crate::worker::BackendCommand::MarkSeen { .. }),
                "P-017: Mark unread must never send /api/seen (got {cmd:?})"
            );
        }

        // A later `seen` event from another device with a newer timestamp must NOT clear the mark.
        rt.state.take_backend_event(crate::worker::BackendEvent::Server(
            pp_protocol::types::ServerEvent::Seen(std::collections::HashMap::from([(
                "106".to_string(),
                99_000_u64,
            )])),
        ));
        let item = rt.state.app.session_by_id(106).expect("106");
        assert!(
            Priority::new(&rt.state.app).unread(item),
            "P-017: local unread mark must survive a later ServerEvent::Seen from another device"
        );
        rt.state
            .to_local_prefs()
            .save_to(prefs_path)
            .expect("save prefs");
    }

    #[inline(never)]
    fn b226e_restart_and_check_unread(prefs_path: &std::path::Path) {
        let loaded = pp_state::LocalPrefs::load_from(prefs_path);
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.server_url = String::new();
        st.hydrate_from_prefs(loaded);
        b226e_connect(&mut st, "http://127.0.0.1:4173", "alice", 25_000);
        let mut sess = b226e_make_session(106, "Finished task", 15_000);
        sess.ended_at = Some(15_000);
        st.app.sessions = vec![sess];
        st.app.seen_at.insert(106, 99_000);

        let item = st.app.session_by_id(106).expect("106");
        assert!(
            st.app.seen_clock.is_unread(106) && Priority::new(&st.app).unread(item),
            "P-017: local unread mark must survive restart in the T-45 scope"
        );
    }

    /// P-017: Mark unread never sends `/api/seen` with `at: 0`, survives a later `seen` event
    /// from another device, and survives a restart in the T-45 scope.
    #[test]
    fn b226e_p017_local_unread_survives_seen_event_and_restart() {
        let dir = std::env::temp_dir().join(format!("pp-b226e-p017-{}", uuid::Uuid::new_v4()));
        let prefs_path = dir.join("prefs.json");
        b226e_mark_unread_and_save(&prefs_path);
        b226e_restart_and_check_unread(&prefs_path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[inline(never)]
    fn t117_assert_cleanup_entry_points_for_role(role: &str, expect_visible: bool) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.user.role = role.into();
        st.app.sidebar_folded = false;
        st.app.multi_selected.insert(106);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st.open_overlay(Overlay::SessionActions { session_id: 106 });

        let rt = run(st);
        assert_eq!(
            has_key(&rt, "sa-cleanup"),
            expect_visible,
            "X-254: row menu sa-cleanup for role={role:?} expected visible={expect_visible}"
        );
        assert_eq!(
            has_key(&rt, "select-bar-cleanup"),
            expect_visible,
            "X-254: select bar select-bar-cleanup for role={role:?} expected visible={expect_visible}"
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "session-actions-panel",
            &format!("t117-x254-session-actions-{role}"),
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "sidebar-panel",
            &format!("t117-x254-select-bar-{role}"),
        );
    }

    /// X-254: "Remove & clean up" in the row menu and "Clean up" in the select bar show for the
    /// owner only, matching T-99's owner rule.
    #[test]
    fn t117_x254_non_owner_has_no_cleanup_in_row_menu_or_select_bar() {
        t117_assert_cleanup_entry_points_for_role("guest", false);
        t117_assert_cleanup_entry_points_for_role("viewer", false);
        t117_assert_cleanup_entry_points_for_role("editor", false);
        t117_assert_cleanup_entry_points_for_role("", false);
        t117_assert_cleanup_entry_points_for_role("owner", true);
        t117_assert_cleanup_entry_points_for_role("Owner", true);
    }

    #[inline(never)]
    fn t118_check_copy_path_reachable_by_tab() {
        use rune::{A11yAuditRule, Key, KeyEvent, Mods};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_folded = false;
        let sess_id = st
            .app
            .ordered_sessions_for_shortcuts()
            .first()
            .map(|s| s.id)
            .expect("chat scene has sessions");

        let mut rt = run(st);
        rt.on_key = Some(crate::keys::on_key);
        let mut clock = 2.0;

        // Open the row menu via Shift+F10 on the focused sidebar row, matching X-260.
        let row_key = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .find(|k| k.starts_with("sess-main-") && k.ends_with(&format!("-{sess_id}")))
            .expect("sidebar must render session row");
        let focus_target = row_key.clone();
        rt.update(move |_, tx| tx.focus(focus_target, true));
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        rt.key(KeyEvent {
            key: Key::Function(10),
            mods: Mods::SHIFT,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions {
                session_id: sess_id
            }),
            "X-260: Shift+F10 must open SessionActions"
        );

        let info = b226e_find_el(&rt, "sa-copy-path");
        assert_eq!(info.role, "button", "X-260: sa-copy-path must have role=\"button\"");
        assert!(info.focusable, "X-260: sa-copy-path must be focusable (Tab stop)");
        let name = info
            .accessible_name
            .as_deref()
            .or(info.label.as_deref())
            .unwrap_or("");
        assert!(
            name.to_lowercase().starts_with("copy folder path"),
            "X-260: sa-copy-path name {name:?} must start with \"Copy folder path\""
        );
        let r = rect_of(&rt, "sa-copy-path");
        assert!(
            r[2] >= 24.0 && r[3] >= 24.0,
            "X-260: sa-copy-path hit target must be >= 24x24 pt, got {r:?}"
        );

        let audit: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("sa-copy-path"))
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                        | A11yAuditRule::SmallTarget
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            audit.is_empty(),
            "X-260: sa-copy-path a11y audit must be clean: {audit:#?}"
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "session-actions-panel",
            "X-260 copy path",
        );

        let mut reached = false;
        for _ in 0..60 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            for _ in 0..2 {
                clock += 0.25;
                rt.frame(clock);
            }
            if rt.presented_focus_key() == Some("sa-copy-path") {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-260: Tab inside Shift+F10 row menu must reach sa-copy-path; focus = {:?}",
            rt.presented_focus_key()
        );

        // Return activates sa-copy-path, pushes notice, and closes the row menu.
        rt.state.app.notices.clear();
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.overlay, None,
            "X-260: Return on sa-copy-path must close SessionActions"
        );
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message == "Copied folder path"),
            "X-260: Return on sa-copy-path must copy folder path and show notice"
        );

        // Reopen with Shift+F10 (focus returned to row), Tab to sa-copy-path, activate with Space.
        rt.state.app.notices.clear();
        rt.key(KeyEvent {
            key: Key::Function(10),
            mods: Mods::SHIFT,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions {
                session_id: sess_id
            }),
            "X-260: reopening row menu via Shift+F10 after close must succeed"
        );
        let mut reached_space = false;
        for _ in 0..60 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            for _ in 0..2 {
                clock += 0.25;
                rt.frame(clock);
            }
            if rt.presented_focus_key() == Some("sa-copy-path") {
                reached_space = true;
                break;
            }
        }
        assert!(reached_space, "X-260: Tab must reach sa-copy-path before Space");
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.overlay, None,
            "X-260: Space on sa-copy-path must close SessionActions"
        );
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message == "Copied folder path"),
            "X-260: Space on sa-copy-path must copy folder path and show notice"
        );
    }

    #[test]
    fn t118_x260_copy_path_reachable_by_tab() {
        t118_check_copy_path_reachable_by_tab();
    }
}
