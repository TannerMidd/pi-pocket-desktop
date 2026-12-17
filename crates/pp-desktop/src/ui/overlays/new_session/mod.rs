mod folder_picker;
mod worktree;

use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::KEY_NEW_FOLDER;
use super::widgets::{push_modal, modal_header_with_icon, close_active_modal, primary_button, secondary_button};
use self::folder_picker::append_folder_picker_sections;
use self::worktree::append_worktree_section;

// ---------------------------------------------------------------------------
// New Session Modal
// ---------------------------------------------------------------------------

pub(crate) fn push_new_session(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = modal_header_with_icon(
        &icons::FOLDER,
        "New Session",
        Some("Choose a workspace folder or isolate work in a git worktree."),
        k,
        t,
        close_active_modal,
    );

    let title_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Title (optional)")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            TextInput::new(&s.new_session_title_edit)
                .placeholder("e.g. Refactor diff renderer…")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.new_session_title_edit)
                .build(k),
        );

    let current_cwd = s.new_session_cwd_edit.text.trim().to_string();
    let current_is_fav = !current_cwd.is_empty()
        && s.app
            .folder_favorites
            .iter()
            .any(|f| f == &current_cwd);
    let cwd_for_star = current_cwd.clone();

    let cwd_input = TextInput::new(&s.new_session_cwd_edit)
        .placeholder("/path/to/workspace")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.new_session_cwd_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.new_session_cwd = st.new_session_cwd_edit.text.clone();
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            let p = st.new_session_cwd_edit.text.trim().to_string();
            if !p.is_empty() {
                st.dispatch(AppAction::BrowseFs {
                    path: Some(p),
                    hidden: false,
                });
            }
        })
        .build(k);

    let star_cwd_btn = row()
        .key("new-session-star-cwd")
        .size(30.0, 30.0)
        .center()
        .radius(t.r_control)
        .fill(t.card)
        .border(
            1.0,
            if current_is_fav {
                t.warn.alpha(0.55)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            let p = if cwd_for_star.is_empty() {
                st.new_session_cwd_edit.text.trim().to_string()
            } else {
                cwd_for_star.clone()
            };
            if p.is_empty() {
                return;
            }
            let starred = !st.app.folder_favorites.iter().any(|f| f == &p);
            if starred {
                st.app.folder_favorites.push(p.clone());
            } else {
                st.app.folder_favorites.retain(|f| f != &p);
            }
            st.send_command(BackendCommand::SetFolderFavorite { path: p, starred });
        })
        .child(icons::svg(
            &icons::STAR,
            14.0,
            if current_is_fav { t.warn } else { t.muted },
        ));

    let browse_btn = secondary_button("Browse", k, t, |st: &mut DesktopState| {
        let p = st.new_session_cwd_edit.text.trim().to_string();
        st.dispatch(AppAction::BrowseFs {
            path: (!p.is_empty()).then_some(p),
            hidden: false,
        });
    });

    let cwd_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Workspace path")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(el().grow(1.0).min_w(0.0).child(cwd_input))
                .child(star_cwd_btn)
                .child(browse_btn),
        );

    let mut form_body = col()
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .child(title_field)
        .child(cwd_field);

    form_body = append_folder_picker_sections(form_body, s, &current_cwd, k, t);
    form_body = append_worktree_section(form_body, s, &current_cwd, k, t);

    let footer = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Cancel", k, t, close_active_modal))
        .child(primary_button(
            "Create Session",
            k,
            t,
            |st: &mut DesktopState| {
                let raw_cwd = st.new_session_cwd_edit.text.trim().to_string();
                let cwd = if raw_cwd.is_empty() {
                    st.app.new_session_cwd.clone()
                } else {
                    raw_cwd
                };
                if cwd.is_empty() {
                    st.app
                        .push_notice("warning", "Choose a workspace directory first");
                    return;
                }
                let raw_title = st.new_session_title_edit.text.trim().to_string();
                let title = (!raw_title.is_empty()).then_some(raw_title);
                let worktree = st.app.new_session_worktree;
                st.dispatch(AppAction::CreateSession {
                    cwd,
                    title,
                    worktree,
                });
                st.app.active_modal = None;
                st.surface_text_edits.remove(KEY_NEW_FOLDER);
            },
        ));

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("new-session-scroll")
                .w_full()
                .h(450.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(form_body)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "new-session",
        580.0,
        650.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

