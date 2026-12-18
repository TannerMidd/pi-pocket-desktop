use pp_protocol::types::ConversationId;
use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

use super::super::widgets::{
    modal_header_with_icon, path_basename, push_modal, secondary_button,
};
use super::super::KEY_NEW_FOLDER;

/// Opens the folder picker in "change working directory" mode for `conv_id` (P-025).
pub(crate) fn open_change_folder(st: &mut DesktopState, conv_id: ConversationId) {
    let initial = st
        .app
        .rooms
        .get(&conv_id)
        .map(|r| {
            if !r.agent.cwd.is_empty() {
                r.agent.cwd.as_str()
            } else {
                r.header.cwd.as_str()
            }
        })
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| st.app.server_meta.default_cwd.clone())
        .or_else(|| st.app.server_meta.home.clone())
        .unwrap_or_else(|| "~".to_string());

    st.change_folder_session = Some(conv_id);
    st.app.new_session_cwd = initial.clone();
    st.new_session_cwd_edit.replace_text(&initial);
    st.surface_text_edits.remove(KEY_NEW_FOLDER);
    st.dispatch(AppAction::BrowseFs {
        path: Some(initial),
        hidden: false,
    });
}

/// Closes the change-folder picker overlay and clears its transient state.
pub(crate) fn close_change_folder(st: &mut DesktopState) {
    st.change_folder_session = None;
    st.surface_text_edits.remove(KEY_NEW_FOLDER);
    crate::ui::overlays_parity::close_parity_overlay(st);
}

/// Renders the folder picker modal in "change" mode, dispatching `Configure { cwd }` on confirm.
pub(crate) fn push_change_folder_modal(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    conv_id: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) {
    let header = modal_header_with_icon(
        &icons::FOLDER,
        "Change working directory",
        Some("Move this session to another folder."),
        k,
        t,
        close_change_folder,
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
        .key("change-folder-star-cwd")
        .role("button")
        .label(if current_is_fav {
            "Unstar folder"
        } else {
            "Star folder"
        })
        .focusable(true)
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

    let browse_btn = row()
        .key("change-folder-browse")
        .role("button")
        .label("Browse")
        .focusable(true)
        .px(11.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            let p = st.new_session_cwd_edit.text.trim().to_string();
            st.dispatch(AppAction::BrowseFs {
                path: (!p.is_empty()).then_some(p),
                hidden: false,
            });
        })
        .child(text("Browse").font(k.ty.small_medium).color(t.text));

    let cwd_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Working directory")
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

    let mut form_body = col().w_full().padding(16.0).gap(12.0).child(cwd_field);
    form_body = append_folder_picker_sections(form_body, s, &current_cwd, k, t);

    let session_cwd = s
        .app
        .rooms
        .get(&conv_id)
        .map(|r| {
            if !r.agent.cwd.is_empty() {
                r.agent.cwd.as_str()
            } else {
                r.header.cwd.as_str()
            }
        })
        .unwrap_or("");
    let chosen = if current_cwd.is_empty() {
        s.app.new_session_cwd.trim()
    } else {
        current_cwd.as_str()
    };
    let already_here = !chosen.is_empty() && !session_cwd.is_empty() && chosen == session_cwd;
    let can_apply = !chosen.is_empty() && !already_here;

    let cancel_btn = row()
        .key("change-folder-cancel")
        .role("button")
        .label("Cancel")
        .focusable(true)
        .px(11.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(close_change_folder)
        .child(text("Cancel").font(k.ty.small_medium).color(t.text));

    let mut submit_btn = row()
        .key("change-folder-submit")
        .role("button")
        .label("Change folder")
        .px(12.0)
        .py(6.0)
        .radius(t.r_control)
        .hit();
    if can_apply {
        submit_btn = submit_btn
            .focusable(true)
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                let raw = st.new_session_cwd_edit.text.trim().to_string();
                let path = if raw.is_empty() {
                    st.app.new_session_cwd.trim().to_string()
                } else {
                    raw
                };
                if path.is_empty() {
                    return;
                }
                st.dispatch(AppAction::Configure {
                    id: conv_id,
                    model: None,
                    thinking_level: None,
                    cwd: Some(path),
                });
                close_change_folder(st);
            })
            .child(
                text("Change folder")
                    .font(k.ty.small_medium)
                    .color(t.brand_fill_ink),
            );
    } else {
        submit_btn = submit_btn
            .disabled(true)
            .fill(t.well)
            .border(1.0, t.hair)
            .cursor(Cursor::Default)
            .child(text("Change folder").font(k.ty.small_medium).color(t.faint));
    }

    let mut footer = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
    if already_here {
        footer = footer.child(
            text("Already in this folder")
                .key("change-folder-already-here")
                .font(k.ty.small)
                .color(t.muted)
                .grow(1.0)
                .flow(),
        );
    }
    footer = footer.child(cancel_btn).child(submit_btn);

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("change-folder-scroll")
                .w_full()
                .h(400.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(form_body)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "change-folder",
        580.0,
        620.0,
        false,
        t,
        card,
        close_change_folder,
    );
}

pub(super) fn append_folder_picker_sections(
    mut form_body: El,
    s: &DesktopState,
    current_cwd: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // Favorite folders quick pills with unstar button
    if !s.app.folder_favorites.is_empty() {
        let mut fav_pills = row().w_full().gap(6.0).flex_wrap().items_center();
        for fav in &s.app.folder_favorites {
            let fav_path = fav.clone();
            let fav_unstar = fav.clone();
            let active = s.new_session_cwd_edit.text.trim() == fav.as_str();
            let short = path_basename(fav);
            fav_pills = fav_pills.child(
                row()
                    .key(format!("fav-dir-{fav}"))
                    .fluid()
                    .px(8.0)
                    .py(4.0)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(if active { t.brand_soft } else { t.card })
                    .border(
                        1.0,
                        if active {
                            t.brand.alpha(0.45)
                        } else {
                            t.hair
                        },
                    )
                    .child({
                        // X-243: named keyboard button with kit focus ring for picking a favorite.
                        let pick_label = if short.trim().is_empty() {
                            fav.as_str()
                        } else {
                            short
                        };
                        sheet_toggle(
                            row()
                                .key(format!("fav-dir-pick-{fav}"))
                                .fluid()
                                .gap(4.0)
                                .items_center()
                                .radius(4.0)
                                .help(fav.clone())
                                .child(icons::svg(&icons::STAR, 11.5, t.warn).a11y_hidden())
                                .child(
                                    text(short)
                                        .font(k.ty.small_medium)
                                        .color(if active { t.brand } else { t.text })
                                        .truncate(),
                                ),
                            pick_label,
                            None,
                            active,
                            k,
                            move |st: &mut DesktopState| {
                                st.app.new_session_cwd = fav_path.clone();
                                st.new_session_cwd_edit.replace_text(&fav_path);
                                st.dispatch(AppAction::BrowseFs {
                                    path: Some(fav_path.clone()),
                                    hidden: false,
                                });
                                maybe_reload_worktree_preview(st, &fav_path);
                            },
                        )
                    })
                    .child({
                        // X-201: named keyboard button with kit focus ring for removing a favorite.
                        let rm_label = format!("Remove {short} from favorites");
                        sheet_button(
                            row()
                                .key(format!("fav-dir-rm-{fav}"))
                                .size(16.0, 16.0)
                                .center()
                                .radius(4.0)
                                .hover_fill(k.c.hover)
                                .help(rm_label.clone())
                                .child(icons::svg(&icons::CLOSE, 11.0, t.faint).a11y_hidden()),
                            rm_label,
                            false,
                            k,
                            move |st: &mut DesktopState| {
                                st.app.folder_favorites.retain(|f| f != &fav_unstar);
                                st.send_command(BackendCommand::SetFolderFavorite {
                                    path: fav_unstar.clone(),
                                    starred: false,
                                });
                            },
                        )
                    }),
            );
        }
        form_body = form_body.child(
            col()
                .w_full()
                .gap(5.0)
                .child(text("Favorites").font(k.ty.small_medium).color(t.muted))
                .child(fav_pills),
        );
    }

    // Inline + Folder creator row
    let fallback_new_folder = TextEdit::default();
    let new_folder_ref = s
        .surface_text_edits
        .get(KEY_NEW_FOLDER)
        .unwrap_or(&fallback_new_folder);
    let base_dir = s
        .app
        .fs_browse
        .as_ref()
        .map(|b| b.path.clone())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| current_cwd.to_string());
    let base_dir_sub = base_dir.clone();
    let base_dir_btn = base_dir.clone();

    let new_folder_input = TextInput::new(new_folder_ref)
        .placeholder("New folder name (inside current directory)…")
        .width(None)
        .on_edit(|st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_NEW_FOLDER.to_string())
                .or_default()
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_create_folder(st, &base_dir_sub);
        })
        .build(k);

    form_body = form_body.child(
        row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(el().grow(1.0).min_w(0.0).child(new_folder_input))
            .child(secondary_button("+ Folder", k, t, move |st| {
                submit_create_folder(st, &base_dir_btn);
            })),
    );

    // Browsable directory list from `s.app.fs_browse`
    if let Some(browse) = s.app.fs_browse.as_ref() {
        let mut dir_rows = col().w_full().padding(6.0).gap(2.0);
        if let Some(parent) = browse.parent.as_ref() {
            let parent_path = parent.clone();
            dir_rows = dir_rows.child(
                row()
                    .key("fs-parent-row")
                    .w_full()
                    .px(8.0)
                    .py(5.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.app.new_session_cwd = parent_path.clone();
                        st.new_session_cwd_edit.replace_text(&parent_path);
                        st.dispatch(AppAction::BrowseFs {
                            path: Some(parent_path.clone()),
                            hidden: false,
                        });
                        maybe_reload_worktree_preview(st, &parent_path);
                    })
                    .child(icons::svg(&icons::ARROW_LEFT, 12.0, t.link))
                    .child(text("..").font(k.ty.mono).color(t.link))
                    .child(
                        text(parent)
                            .font(k.ty.small)
                            .color(t.faint)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    ),
            );
        }
        if browse.dirs.is_empty() {
            dir_rows = dir_rows.child(
                text("No subdirectories")
                    .font(k.ty.small)
                    .color(t.faint)
                    .px(8.0)
                    .py(6.0),
            );
        } else {
            for dir in &browse.dirs {
                let target_path = dir.path.clone();
                let fav_path = dir.path.clone();
                let is_fav = s.app.folder_favorites.iter().any(|f| f == &dir.path);

                dir_rows = dir_rows.child(
                    row()
                        .key(format!("fs-dir-{}", dir.path))
                        .w_full()
                        .px(4.0)
                        .py(2.0)
                        .gap(4.0)
                        .items_center()
                        .radius(t.r_row)
                        .child(
                            row()
                                .key(format!("fs-dir-open-{}", dir.path))
                                .grow(1.0)
                                .min_w(0.0)
                                .px(6.0)
                                .py(4.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_row)
                                .hover_fill(k.c.hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.app.new_session_cwd = target_path.clone();
                                    st.new_session_cwd_edit.replace_text(&target_path);
                                    st.dispatch(AppAction::BrowseFs {
                                        path: Some(target_path.clone()),
                                        hidden: false,
                                    });
                                    maybe_reload_worktree_preview(st, &target_path);
                                })
                                .child(icons::svg(&icons::FOLDER, 12.5, t.muted))
                                .child(
                                    text(&dir.name)
                                        .font(k.ty.ui_compact)
                                        .color(t.text)
                                        .truncate(),
                                ),
                        )
                        .child(
                            row()
                                .key(format!("fs-dir-star-{}", dir.path))
                                .size(24.0, 24.0)
                                .center()
                                .radius(t.r_row)
                                .hover_fill(k.c.hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    let starred =
                                        !st.app.folder_favorites.iter().any(|f| f == &fav_path);
                                    if starred {
                                        st.app.folder_favorites.push(fav_path.clone());
                                    } else {
                                        st.app.folder_favorites.retain(|f| f != &fav_path);
                                    }
                                    st.send_command(BackendCommand::SetFolderFavorite {
                                        path: fav_path.clone(),
                                        starred,
                                    });
                                })
                                .child(icons::svg(
                                    &icons::STAR,
                                    12.5,
                                    if is_fav { t.warn } else { t.faint },
                                )),
                        ),
                );
            }
        }

        form_body = form_body.child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(text("Directories").font(k.ty.small_medium).color(t.muted))
                        .child(
                            text(&browse.path)
                                .font(k.ty.mono)
                                .color(t.faint)
                                .fluid()
                                .truncate(),
                        ),
                )
                .child(
                    col()
                        .key("new-session-fs-scroll")
                        .w_full()
                        .h(160.0)
                        .min_h(0.0)
                        .radius(t.r_card)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .scroll(ScrollSpec::default())
                        .child(dir_rows)
                        .scroll_bar(k),
                ),
        );
    }

    form_body
}

fn maybe_reload_worktree_preview(st: &mut DesktopState, path: &str) {
    if st.change_folder_session.is_none() && st.app.new_session_worktree {
        super::worktree::request_worktree_preview(st, path);
    }
}

fn submit_create_folder(st: &mut DesktopState, base_dir: &str) {
    let raw = st
        .surface_text_edits
        .get(KEY_NEW_FOLDER)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if raw.is_empty() {
        return;
    }
    let full_path = if raw.starts_with('/') || base_dir.is_empty() {
        raw
    } else {
        format!("{}/{}", base_dir.trim_end_matches('/'), raw)
    };
    if let Some(ed) = st.surface_text_edits.get_mut(KEY_NEW_FOLDER) {
        ed.clear();
    }
    st.app.new_session_cwd = full_path.clone();
    st.new_session_cwd_edit.replace_text(&full_path);
    st.send_command(BackendCommand::CreateFolder {
        path: full_path.clone(),
    });
    maybe_reload_worktree_preview(st, &full_path);
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{FsBrowseResponse, FsDir};
    use pp_state::ActiveModal;
    use rune::{Env, Runtime};
    use tokio::sync::mpsc;

    use super::*;

    fn modal_state(
        worktree_on: bool,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::new_with_demo(None, None, false);
        let (tx, rx) = mpsc::unbounded_channel();
        st.cmd_tx = Some(tx);
        st.app.active_modal = Some(ActiveModal::NewSession);
        st.app.new_session_cwd = "/home/dev/shop-web".into();
        st.new_session_cwd_edit.replace_text("/home/dev/shop-web");
        st.app.new_session_worktree = worktree_on;
        st.app.folder_favorites = vec![
            "/home/dev/shop-web".into(),
            "/home/dev/rune-canvas".into(),
        ];
        st.app.fs_browse = Some(FsBrowseResponse {
            path: "/home/dev/shop-web".into(),
            parent: Some("/home/dev".into()),
            home: "/home/dev".into(),
            dirs: vec![FsDir {
                name: "src".into(),
                path: "/home/dev/shop-web/src".into(),
            }],
            recent: Vec::new(),
        });
        (st, rx)
    }

    fn drain_previews(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<Option<String>> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::LoadWorktreePreview { conv_id, cwd } = cmd {
                assert_eq!(conv_id, None, "new-session preview must use conv_id: None");
                out.push(cwd);
            }
        }
        out
    }

    #[test]
    fn t59_x139_folder_picks_reload_worktree_preview_when_enabled() {
        let (st, mut rx) = modal_state(true);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let _ = drain_previews(&mut rx);

        // 1) Favorite pill click -> reloads preview for the picked favorite.
        rt.click("fav-dir-pick-/home/dev/rune-canvas");
        rt.frame(2.5);
        assert_eq!(
            drain_previews(&mut rx),
            vec![Some("/home/dev/rune-canvas".to_string())],
            "picking a favorite pill must request a worktree preview when worktree is on"
        );

        // 2) Parent row click -> reloads preview for the parent directory.
        rt.click("fs-parent-row");
        rt.frame(3.0);
        assert_eq!(
            drain_previews(&mut rx),
            vec![Some("/home/dev".to_string())],
            "picking the parent row must request a worktree preview when worktree is on"
        );

        // 3) Subdirectory row click -> reloads preview for the subdirectory.
        rt.click("fs-dir-open-/home/dev/shop-web/src");
        rt.frame(3.5);
        assert_eq!(
            drain_previews(&mut rx),
            vec![Some("/home/dev/shop-web/src".to_string())],
            "picking a subdirectory must request a worktree preview when worktree is on"
        );

        // 4) Creating a new folder -> reloads preview for the new folder.
        rt.update(|st, _| {
            st.surface_text_edits
                .entry(KEY_NEW_FOLDER.to_string())
                .or_default()
                .replace_text("fresh-dir");
            submit_create_folder(st, "/home/dev/shop-web");
        });
        assert_eq!(
            drain_previews(&mut rx),
            vec![Some("/home/dev/shop-web/fresh-dir".to_string())],
            "creating a folder must request a worktree preview when worktree is on"
        );
    }

    #[test]
    fn t59_x139_folder_picks_skip_preview_when_off_or_changing_folder() {
        // Worktree switch off -> no preview sent.
        let (st, mut rx) = modal_state(false);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let _ = drain_previews(&mut rx);

        rt.click("fav-dir-pick-/home/dev/rune-canvas");
        rt.click("fs-parent-row");
        rt.click("fs-dir-open-/home/dev/shop-web/src");
        rt.update(|st, _| {
            st.surface_text_edits
                .entry(KEY_NEW_FOLDER.to_string())
                .or_default()
                .replace_text("fresh-dir");
            submit_create_folder(st, "/home/dev/shop-web");
        });
        assert!(
            drain_previews(&mut rx).is_empty(),
            "no preview should be requested while worktree switch is off"
        );

        // Change working directory mode (even if new_session_worktree is true) -> no preview sent.
        rt.update(|st, _| {
            st.app.new_session_worktree = true;
            st.change_folder_session = Some(42);
            st.surface_text_edits
                .entry(KEY_NEW_FOLDER.to_string())
                .or_default()
                .replace_text("another-dir");
            submit_create_folder(st, "/home/dev/shop-web");
        });
        assert!(
            drain_previews(&mut rx).is_empty(),
            "change-folder mode must not request new-session worktree previews"
        );
    }

    fn t105_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn t105_has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && t105_color_close(*color, ring_color)
            )
        })
    }

    #[test]
    fn t105_x243_fav_pick_tab_stop() {
        let (st, _rx) = modal_state(false);
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let issues = rt.a11y_audit();
        let unnamed = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::UnnamedControl)
            .count();
        let focus_role = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::FocusRoleMismatch)
            .count();
        let label_in_name = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::LabelInNameMismatch)
            .count();
        let small_target = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::SmallTarget)
            .count();
        eprintln!(
            "T105-A11Y [new-session]: total_audit={} unnamed={} focus_role={} label_in_name={} small_target={}",
            issues.len(),
            unnamed,
            focus_role,
            label_in_name,
            small_target,
        );
        for i in &issues {
            if matches!(
                i.rule,
                rune::A11yAuditRule::UnnamedControl
                    | rune::A11yAuditRule::FocusRoleMismatch
                    | rune::A11yAuditRule::LabelInNameMismatch
            ) {
                eprintln!("  T105-A11Y-ISSUE [new-session]: {i:?}");
            }
        }

        for (key, short) in [
            ("fav-dir-pick-/home/dev/shop-web", "shop-web"),
            ("fav-dir-pick-/home/dev/rune-canvas", "rune-canvas"),
        ] {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("X-243: `{key}` must render in New Session"));
            assert_eq!(el.role, "button", "X-243: `{key}` must expose role button");
            assert!(el.focusable, "X-243: `{key}` must be a Tab stop");
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                !name.trim().is_empty() && name.starts_with(short),
                "X-243: `{key}` accessible name must start with {short:?}, got {name:?}"
            );
        }

        let bad: Vec<String> = issues
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("fav-dir-pick-")))
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::LabelInNameMismatch
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-243: fav-dir-pick-* must have zero a11y audit issues: {bad:#?}"
        );

        let target_key = "fav-dir-pick-/home/dev/rune-canvas";
        let mut reached = false;
        for _ in 0..40 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if rt.presented_focus_key() == Some(target_key) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-243: Tab must reach `{target_key}`; focus = {:?}",
            rt.presented_focus_key()
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-243: focused `{target_key}` must paint the kit focus ring"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.app.new_session_cwd, "/home/dev/rune-canvas",
            "X-243: Return on `{target_key}` must pick that favorite directory"
        );
        assert_eq!(
            rt.state.new_session_cwd_edit.text, "/home/dev/rune-canvas",
            "X-243: Return on `{target_key}` must update the cwd input"
        );

        // Space on the other favorite button switches back.
        let other_key = "fav-dir-pick-/home/dev/shop-web";
        let mut reached_other = false;
        for _ in 0..40 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if rt.presented_focus_key() == Some(other_key) {
                reached_other = true;
                break;
            }
        }
        assert!(
            reached_other,
            "X-243: Tab must reach `{other_key}`; focus = {:?}",
            rt.presented_focus_key()
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.app.new_session_cwd, "/home/dev/shop-web",
            "X-243: Space on `{other_key}` must pick that favorite directory"
        );
    }
}

