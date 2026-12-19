use pp_protocol::types::ConversationId;
use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

use super::super::widgets::{
    checkbox_box, modal_header_with_icon, path_basename, push_modal, secondary_button,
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
        hidden: st.show_hidden_folders,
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
                    hidden: st.show_hidden_folders,
                });
            }
        })
        .build(k);

    // X-265: named keyboard buttons with kit focus ring, Return/Space, and >=24x24 pt hit targets.
    let star_label = if current_cwd.is_empty() {
        if current_is_fav {
            "Unstar folder".to_string()
        } else {
            "Star folder".to_string()
        }
    } else {
        let short = path_basename(&current_cwd);
        if current_is_fav {
            format!("Unstar {short}")
        } else {
            format!("Star {short}")
        }
    };
    let star_cwd_btn = sheet_toggle(
        row()
            .key("change-folder-star-cwd")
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
            .help(star_label.clone())
            .child(
                icons::svg(
                    &icons::STAR,
                    14.0,
                    if current_is_fav { t.warn } else { t.muted },
                )
                .a11y_hidden(),
            ),
        star_label,
        None,
        current_is_fav,
        k,
        move |st: &mut DesktopState| {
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
        },
    );

    let browse_btn = sheet_button(
        row()
            .key("change-folder-browse")
            .min_h(24.0)
            .items_center()
            .px(11.0)
            .py(6.0)
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("Browse").font(k.ty.small_medium).color(t.text)),
        "Browse",
        false,
        k,
        |st: &mut DesktopState| {
            let p = st.new_session_cwd_edit.text.trim().to_string();
            st.dispatch(AppAction::BrowseFs {
                path: (!p.is_empty()).then_some(p),
                hidden: st.show_hidden_folders,
            });
        },
    );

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

    let cancel_btn = sheet_button(
        row()
            .key("change-folder-cancel")
            .min_h(24.0)
            .items_center()
            .px(11.0)
            .py(6.0)
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("Cancel").font(k.ty.small_medium).color(t.text)),
        "Cancel",
        false,
        k,
        close_change_folder,
    );

    let submit_body = row()
        .key("change-folder-submit")
        .min_h(24.0)
        .items_center()
        .px(12.0)
        .py(6.0)
        .radius(t.r_control);
    let submit_body = if can_apply {
        submit_body
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .child(
                text("Change folder")
                    .font(k.ty.small_medium)
                    .color(t.brand_fill_ink),
            )
    } else {
        submit_body
            .fill(t.well)
            .border(1.0, t.hair)
            .cursor(Cursor::Default)
            .child(text("Change folder").font(k.ty.small_medium).color(t.faint))
    };
    let submit_btn = sheet_button(
        submit_body,
        "Change folder",
        !can_apply,
        k,
        move |st: &mut DesktopState| {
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
        },
    );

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
                .pocket_scroll_bar(k),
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
    let home = s.app.server_meta.home.as_deref().unwrap_or("");
    let mut workspace_place: Option<El> = None;
    let default_workspace = s
        .app
        .server_meta
        .default_cwd
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != home && *p != "/")
        .map(str::to_string);
    if let Some(default_path) = default_workspace {
        let browse_path = s.app.fs_browse.as_ref().map(|b| b.path.as_str());
        let here = browse_path == Some(default_path.as_str());
        let always = s.always_default_folder;
        let plugin_label = if always {
            "Always open new sessions here"
        } else {
            "Open new sessions here by default"
        };
        let open_path = default_path.clone();
        let place_btn = sheet_button(
            row()
                .key("folder-default-workspace")
                .grow(1.0)
                .min_w(0.0)
                .min_h(24.0)
                .items_center()
                .gap(6.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_row)
                .fill(if here { t.brand_soft } else { t.card })
                .hover_fill(k.c.hover)
                .help(&default_path)
                .child(icons::svg(&icons::FOLDER, 12.5, t.muted).a11y_hidden())
                .child(
                    text("Default workspace")
                        .font(k.ty.small_medium)
                        .color(if here { t.brand } else { t.text })
                        .truncate()
                        .a11y_hidden(),
                ),
            "Default workspace",
            false,
            k,
            move |st: &mut DesktopState| {
                st.app.new_session_cwd = open_path.clone();
                st.new_session_cwd_edit.replace_text(&open_path);
                st.dispatch(AppAction::BrowseFs {
                    path: Some(open_path.clone()),
                    hidden: st.show_hidden_folders,
                });
                maybe_reload_worktree_preview(st, &open_path);
            },
        );
        let pin_visual = row()
            .key("folder-default-workspace-pin")
            .size(24.0, 24.0)
            .center()
            .radius(t.r_control)
            .fill(if always { t.brand_soft } else { t.card })
            .hover_fill(k.c.hover)
            .help(plugin_label)
            .child(icons::svg(
                &icons::PIN,
                12.5,
                if always { t.brand } else { t.muted },
            )
            .a11y_hidden());
        let pin_btn = sheet_toggle(
            pin_visual,
            plugin_label,
            None,
            always,
            k,
            |st: &mut DesktopState| {
                st.always_default_folder = !st.always_default_folder;
                st.save_prefs();
            },
        );
        workspace_place = Some(
            row()
                .w_full()
                .gap(4.0)
                .items_center()
                .child(place_btn)
                .child(pin_btn),
        );
    }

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
                    .pl(8.0)
                    .pr(4.0)
                    .py(2.0)
                    .gap(4.0)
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
                                .min_w(24.0)
                                .min_h(24.0)
                                .px(2.0)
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
                                    hidden: st.show_hidden_folders,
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
                                .size(24.0, 24.0)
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
        let mut favorites_col = col()
            .w_full()
            .gap(5.0)
            .child(text("Favorites").font(k.ty.small_medium).color(t.muted));
        if let Some(place) = workspace_place.take() {
            favorites_col = favorites_col.child(place);
        }
        form_body = form_body.child(favorites_col.child(fav_pills));
    }
    if let Some(place) = workspace_place {
        form_body = form_body.child(place);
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
            // X-265: named keyboard button with kit focus ring for navigating up one folder.
            dir_rows = dir_rows.child(sheet_button(
                row()
                    .key("fs-parent-row")
                    .w_full()
                    .min_h(24.0)
                    .px(8.0)
                    .py(5.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .help(format!("Up one folder ({parent})"))
                    .child(icons::svg(&icons::ARROW_LEFT, 12.0, t.link).a11y_hidden())
                    .child(text("..").font(k.ty.mono).color(t.link).a11y_hidden())
                    .child(
                        text(parent)
                            .font(k.ty.small)
                            .color(t.faint)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                            .a11y_hidden(),
                    ),
                "Up one folder",
                false,
                k,
                move |st: &mut DesktopState| {
                    st.app.new_session_cwd = parent_path.clone();
                    st.new_session_cwd_edit.replace_text(&parent_path);
                    st.dispatch(AppAction::BrowseFs {
                        path: Some(parent_path.clone()),
                        hidden: st.show_hidden_folders,
                    });
                    maybe_reload_worktree_preview(st, &parent_path);
                },
            ));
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
                let dir_label = if dir.name.trim().is_empty() {
                    path_basename(&dir.path)
                } else {
                    dir.name.as_str()
                };
                let open_label = format!("Open {dir_label}");
                let star_label = if is_fav {
                    format!("Unstar {dir_label}")
                } else {
                    format!("Star {dir_label}")
                };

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
                            // X-265: named keyboard button with kit focus ring for opening a folder.
                            sheet_button(
                                row()
                                    .key(format!("fs-dir-open-{}", dir.path))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .min_h(24.0)
                                    .px(6.0)
                                    .py(4.0)
                                    .gap(6.0)
                                    .items_center()
                                    .radius(t.r_row)
                                    .hover_fill(k.c.hover)
                                    .help(open_label.clone())
                                    .child(icons::svg(&icons::FOLDER, 12.5, t.muted).a11y_hidden())
                                    .child(
                                        text(&dir.name)
                                            .font(k.ty.ui_compact)
                                            .color(t.text)
                                            .truncate()
                                            .a11y_hidden(),
                                    ),
                                open_label,
                                false,
                                k,
                                move |st: &mut DesktopState| {
                                    st.app.new_session_cwd = target_path.clone();
                                    st.new_session_cwd_edit.replace_text(&target_path);
                                    st.dispatch(AppAction::BrowseFs {
                                        path: Some(target_path.clone()),
                                        hidden: st.show_hidden_folders,
                                    });
                                    maybe_reload_worktree_preview(st, &target_path);
                                },
                            ),
                        )
                        .child(
                            // SK-03: named, focusable keyboard button with kit focus ring for folder star.
                            sheet_toggle(
                                row()
                                    .key(format!("fs-dir-star-{}", dir.path))
                                    .size(24.0, 24.0)
                                    .center()
                                    .radius(t.r_row)
                                    .hover_fill(k.c.hover)
                                    .help(star_label.clone())
                                    .child(
                                        icons::svg(
                                            &icons::STAR,
                                            12.5,
                                            if is_fav { t.warn } else { t.faint },
                                        )
                                        .a11y_hidden(),
                                    ),
                                star_label,
                                None,
                                is_fav,
                                k,
                                move |st: &mut DesktopState| {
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
                                },
                            ),
                        ),
                );
            }
        }

        let hidden_now = s.show_hidden_folders;
        let hidden_visual = row()
            .key("folder-show-hidden")
            .min_h(24.0)
            .items_center()
            .gap(7.0)
            .px(4.0)
            .py(2.0)
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .help("Show hidden folders")
            .child(checkbox_box(hidden_now, k, t).a11y_hidden())
            .child(
                text("Show hidden")
                    .font(k.ty.small)
                    .color(t.text)
                    .a11y_hidden(),
            );
        let base_reload = base_dir.clone();
        let show_hidden_toggle = sheet_toggle(
            hidden_visual,
            "Show hidden",
            None,
            hidden_now,
            k,
            move |st: &mut DesktopState| {
                st.show_hidden_folders = !st.show_hidden_folders;
                let hidden = st.show_hidden_folders;
                st.save_prefs();
                let path = st
                    .app
                    .fs_browse
                    .as_ref()
                    .map(|b| b.path.clone())
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| base_reload.clone());
                st.dispatch(AppAction::BrowseFs {
                    path: Some(path),
                    hidden,
                });
            },
        );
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
                        .child(
                            row()
                                .items_center()
                                .gap(6.0)
                                .child(text("Directories").font(k.ty.small_medium).color(t.muted))
                                .child(show_hidden_toggle),
                        )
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
                        .pocket_scroll_bar(k),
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
    fn p021_default_workspace_pin_sets_initial_folder() {
        let (mut st, _rx) = modal_state(false);
        st.app.server_meta.default_cwd = Some("/srv/default".into());
        st.app.server_meta.home = Some("/home/dev".into());
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let pin = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("folder-default-workspace-pin"))
            .expect("default workspace pin");
        assert_eq!(pin.label.as_deref(), Some("Open new sessions here by default"));
        rt.click("folder-default-workspace-pin");
        rt.frame(2.5);
        assert!(rt.state.always_default_folder);
        let pin = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("folder-default-workspace-pin"))
            .expect("default workspace pin");
        assert_eq!(pin.label.as_deref(), Some("Always open new sessions here"));

        // With a session open on another folder, the pinned default wins for New Session.
        rt.update(|st, _| {
            st.app.rooms.entry(101).or_default().agent.cwd = "/home/dev/other".into();
            st.app.active_session = Some(101);
        });
        rt.update(|st, _| st.run_named_action("new-session"));
        assert_eq!(rt.state.app.new_session_cwd, "/srv/default");
        rt.update(|st, _| {
            st.always_default_folder = false;
            st.run_named_action("new-session");
        });
        assert_eq!(rt.state.app.new_session_cwd, "/home/dev/other");
    }

    #[test]
    fn p020_show_hidden_toggle_reloads_with_hidden() {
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
        while rx.try_recv().is_ok() {}
        rt.click("folder-show-hidden");
        rt.frame(2.5);
        assert!(rt.state.show_hidden_folders);
        let mut saw_hidden = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(AppAction::BrowseFs { hidden, path }) = cmd {
                assert_eq!(path.as_deref(), Some("/home/dev/shop-web"));
                assert!(hidden, "toggle must request hidden folders");
                saw_hidden = true;
            }
        }
        assert!(saw_hidden, "toggle must reload the folder listing");
        rt.click("folder-show-hidden");
        rt.frame(3.0);
        assert!(!rt.state.show_hidden_folders);
        let mut saw_shown = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(AppAction::BrowseFs { hidden, .. }) = cmd {
                assert!(!hidden, "toggle off must hide hidden folders again");
                saw_shown = true;
            }
        }
        assert!(saw_shown, "toggle off must reload the folder listing");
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

    #[inline(never)]
    fn t115_new_session_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::new_with_demo(None, None, false);
        let (tx, rx) = mpsc::unbounded_channel();
        st.cmd_tx = Some(tx);
        st.app.active_modal = Some(ActiveModal::NewSession);
        st.app.new_session_cwd = "/home/dev/shop-web".into();
        st.new_session_cwd_edit.replace_text("/home/dev/shop-web");
        st.app.new_session_worktree = false;
        st.app.folder_favorites = vec![
            "/home/dev/shop-web".into(),
            "/home/dev/shop-web/test".into(),
        ];
        st.app.fs_browse = Some(FsBrowseResponse {
            path: "/home/dev/shop-web".into(),
            parent: Some("/home/dev".into()),
            home: "/home/dev".into(),
            dirs: vec![
                FsDir {
                    name: "src".into(),
                    path: "/home/dev/shop-web/src".into(),
                },
                FsDir {
                    name: "test".into(),
                    path: "/home/dev/shop-web/test".into(),
                },
            ],
            recent: Vec::new(),
        });
        (st, rx)
    }

    #[inline(never)]
    fn t115_change_folder_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let (tx, rx) = mpsc::unbounded_channel();
        st.cmd_tx = Some(tx);
        let cid = st.app.active_session.expect("demo active session");
        if let Some(room) = st.app.rooms.get_mut(&cid) {
            room.header.cwd = "/home/dev/current-proj".into();
            room.agent.cwd = "/home/dev/current-proj".into();
        }
        st.overlay = Some(crate::app_state::Overlay::Worktree);
        st.change_folder_session = Some(cid);
        st.app.new_session_cwd = "/home/dev/shop-web".into();
        st.new_session_cwd_edit.replace_text("/home/dev/shop-web");
        st.app.folder_favorites = vec!["/home/dev/shop-web/test".into()];
        st.app.fs_browse = Some(FsBrowseResponse {
            path: "/home/dev/shop-web".into(),
            parent: Some("/home/dev".into()),
            home: "/home/dev".into(),
            dirs: vec![
                FsDir {
                    name: "src".into(),
                    path: "/home/dev/shop-web/src".into(),
                },
                FsDir {
                    name: "test".into(),
                    path: "/home/dev/shop-web/test".into(),
                },
            ],
            recent: Vec::new(),
        });
        (st, rx)
    }

    fn t115_tab_to(rt: &mut Runtime<DesktopState>, target_key: &str, clock: &mut f64) -> bool {
        for _ in 0..80 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.25;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    fn t115_find_live(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("T-115: expected live element `{key}`"))
    }

    #[test]
    fn t115_sk03_folder_stars_named_and_focusable() {
        let (st, mut rx) = t115_new_session_state();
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
        while rx.try_recv().is_ok() {}

        let issues = rt.a11y_audit();
        let unnamed: Vec<String> = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::UnnamedControl)
            .map(|i| format!("{i:?}"))
            .collect();
        let star_bad: Vec<String> = issues
            .iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("fs-dir-star-")))
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::SmallTarget
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        eprintln!(
            "T115-A11Y [new-session]: total={} unnamed={} star_bad={}",
            issues.len(),
            unnamed.len(),
            star_bad.len()
        );
        assert!(
            unnamed.is_empty(),
            "SK-03: New Session must have 0 unnamed controls, got {}: {unnamed:#?}",
            unnamed.len()
        );
        assert!(
            star_bad.is_empty(),
            "SK-03: fs-dir-star-* must have 0 a11y issues: {star_bad:#?}"
        );

        let src_key = "fs-dir-star-/home/dev/shop-web/src";
        let test_key = "fs-dir-star-/home/dev/shop-web/test";
        for (key, expected_name) in [(src_key, "Star src"), (test_key, "Unstar test")] {
            let el = t115_find_live(&rt, key);
            assert_eq!(el.role, "button", "SK-03: `{key}` must expose role button");
            assert!(el.focusable, "SK-03: `{key}` must be focusable");
            assert!(
                el.rect[2] >= 24.0 && el.rect[3] >= 24.0,
                "SK-03: `{key}` must be at least 24x24 pt, got {:?}",
                el.rect
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert_eq!(
                name, expected_name,
                "SK-03: `{key}` accessible name mismatch"
            );
        }

        // Tab to unstarred `src`, verify focus ring, Return stars it, Space unstars it.
        assert!(
            t115_tab_to(&mut rt, src_key, &mut clock),
            "SK-03: Tab must reach `{src_key}`; focus = {:?}",
            rt.presented_focus_key()
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "SK-03: focused `{src_key}` must paint the kit focus ring"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            rt.state
                .app
                .folder_favorites
                .iter()
                .any(|f| f == "/home/dev/shop-web/src"),
            "SK-03: Return on `{src_key}` must star `/home/dev/shop-web/src`"
        );
        let starred_el = t115_find_live(&rt, src_key);
        assert_eq!(
            starred_el.accessible_name.or(starred_el.label).as_deref(),
            Some("Unstar src"),
            "SK-03: starring `{src_key}` must update accessible name to `Unstar src`"
        );
        let mut saw_star_cmd = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::SetFolderFavorite { ref path, starred: true }
                    if path == "/home/dev/shop-web/src"
            ) {
                saw_star_cmd = true;
            }
        }
        assert!(
            saw_star_cmd,
            "SK-03: Return on `{src_key}` must send SetFolderFavorite(starred: true)"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            !rt.state
                .app
                .folder_favorites
                .iter()
                .any(|f| f == "/home/dev/shop-web/src"),
            "SK-03: Space on `{src_key}` must unstar `/home/dev/shop-web/src`"
        );
        let unstarred_el = t115_find_live(&rt, src_key);
        assert_eq!(
            unstarred_el.accessible_name.or(unstarred_el.label).as_deref(),
            Some("Star src"),
            "SK-03: unstarring `{src_key}` must update accessible name back to `Star src`"
        );
    }

    #[inline(never)]
    fn t115_assert_fs_rows_are_tab_stops() {
        let (st, mut rx) = t115_new_session_state();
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
        while rx.try_recv().is_ok() {}

        assert!(
            rt.duplicate_keys().is_empty(),
            "X-265: New Session must have no duplicate keys"
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "new-session",
            "T-115 New Session 1280x800",
        );

        let issues = rt.a11y_audit();
        let fs_bad: Vec<String> = issues
            .iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k == "fs-parent-row" || k.starts_with("fs-dir-"))
            })
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::SmallTarget
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            fs_bad.is_empty(),
            "X-265: fs-* rows must have zero a11y audit issues: {fs_bad:#?}"
        );

        let src_open = "fs-dir-open-/home/dev/shop-web/src";
        let test_open = "fs-dir-open-/home/dev/shop-web/test";
        for (key, expected_name) in [
            ("fs-parent-row", "Up one folder"),
            (src_open, "Open src"),
            (test_open, "Open test"),
        ] {
            let el = t115_find_live(&rt, key);
            assert_eq!(el.role, "button", "X-265: `{key}` must expose role button");
            assert!(el.focusable, "X-265: `{key}` must be a Tab stop");
            assert!(
                el.rect[2] >= 24.0 && el.rect[3] >= 24.0,
                "X-265: `{key}` must be at least 24x24 pt, got {:?}",
                el.rect
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert_eq!(
                name, expected_name,
                "X-265: `{key}` accessible name mismatch"
            );
        }

        // Tab to `fs-dir-open-*/src` -> focus ring -> Return opens it.
        assert!(
            t115_tab_to(&mut rt, src_open, &mut clock),
            "X-265: Tab must reach `{src_open}`; focus = {:?}",
            rt.presented_focus_key()
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-265: focused `{src_open}` must paint the kit focus ring"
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
            rt.state.app.new_session_cwd, "/home/dev/shop-web/src",
            "X-265: Return on `{src_open}` must navigate to `/home/dev/shop-web/src`"
        );
        assert_eq!(
            rt.state.new_session_cwd_edit.text, "/home/dev/shop-web/src",
            "X-265: Return on `{src_open}` must update cwd input"
        );

        // Tab to `fs-parent-row` -> focus ring -> Space navigates up one folder.
        assert!(
            t115_tab_to(&mut rt, "fs-parent-row", &mut clock),
            "X-265: Tab must reach `fs-parent-row`; focus = {:?}",
            rt.presented_focus_key()
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-265: focused `fs-parent-row` must paint the kit focus ring"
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
            rt.state.app.new_session_cwd, "/home/dev",
            "X-265: Space on `fs-parent-row` must navigate to parent `/home/dev`"
        );
    }

    #[inline(never)]
    fn t115_assert_change_folder_controls_keyboard() {
        let (st, mut rx) = t115_change_folder_state();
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
        while rx.try_recv().is_ok() {}

        assert!(
            rt.duplicate_keys().is_empty(),
            "X-265: Change folder modal must have no duplicate keys"
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "change-folder",
            "T-115 Change folder 1280x800",
        );

        let issues = rt.a11y_audit();
        let cf_bad: Vec<String> = issues
            .iter()
            .filter(|i| {
                i.key.as_deref().is_some_and(|k| {
                    k.starts_with("change-folder-")
                        || k == "fs-parent-row"
                        || k.starts_with("fs-dir-")
                })
            })
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::SmallTarget
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            cf_bad.is_empty(),
            "X-265: change-folder-* and fs-* must have zero a11y issues: {cf_bad:#?}"
        );

        for (key, expected_name) in [
            ("change-folder-star-cwd", "Star shop-web"),
            ("change-folder-browse", "Browse"),
            ("change-folder-cancel", "Cancel"),
            ("change-folder-submit", "Change folder"),
        ] {
            let el = t115_find_live(&rt, key);
            assert_eq!(el.role, "button", "X-265: `{key}` must expose role button");
            assert!(el.focusable, "X-265: `{key}` must be focusable");
            assert!(
                el.rect[2] >= 24.0 && el.rect[3] >= 24.0,
                "X-265: `{key}` must be at least 24x24 pt, got {:?}",
                el.rect
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert_eq!(
                name, expected_name,
                "X-265: `{key}` accessible name mismatch"
            );
        }

        // 1) `change-folder-star-cwd`: Tab -> focus ring -> Return stars, Space unstars.
        assert!(
            t115_tab_to(&mut rt, "change-folder-star-cwd", &mut clock),
            "X-265: Tab must reach `change-folder-star-cwd`"
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-265: focused `change-folder-star-cwd` must paint kit focus ring"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            rt.state
                .app
                .folder_favorites
                .iter()
                .any(|f| f == "/home/dev/shop-web"),
            "X-265: Return on `change-folder-star-cwd` must star `/home/dev/shop-web`"
        );
        assert_eq!(
            t115_find_live(&rt, "change-folder-star-cwd")
                .accessible_name
                .as_deref(),
            Some("Unstar shop-web"),
            "X-265: starred `change-folder-star-cwd` must update name to `Unstar shop-web`"
        );

        // 2) `change-folder-browse`: Tab -> focus ring -> Return dispatches BrowseFs.
        while rx.try_recv().is_ok() {}
        assert!(
            t115_tab_to(&mut rt, "change-folder-browse", &mut clock),
            "X-265: Tab must reach `change-folder-browse`"
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-265: focused `change-folder-browse` must paint kit focus ring"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        let mut saw_browse = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::BrowseFs { path: Some(ref p), .. })
                    if p == "/home/dev/shop-web"
            ) {
                saw_browse = true;
            }
        }
        assert!(
            saw_browse,
            "X-265: Return on `change-folder-browse` must dispatch BrowseFs"
        );

        // 3) `change-folder-submit`: Tab -> focus ring -> Return dispatches Configure and closes.
        assert!(
            t115_tab_to(&mut rt, "change-folder-submit", &mut clock),
            "X-265: Tab must reach `change-folder-submit`"
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-265: focused `change-folder-submit` must paint kit focus ring"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        let mut saw_configure = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::Configure { cwd: Some(ref p), .. })
                    if p == "/home/dev/shop-web"
            ) {
                saw_configure = true;
            }
        }
        assert!(
            saw_configure,
            "X-265: Return on `change-folder-submit` must dispatch Configure(cwd)"
        );
        assert_eq!(
            rt.state.change_folder_session, None,
            "X-265: Return on `change-folder-submit` must close change-folder modal"
        );
    }

    #[inline(never)]
    fn t115_assert_change_folder_cancel_keyboard() {
        let (st, _rx) = t115_change_folder_state();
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

        assert!(
            t115_tab_to(&mut rt, "change-folder-cancel", &mut clock),
            "X-265: Tab must reach `change-folder-cancel`"
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-265: focused `change-folder-cancel` must paint kit focus ring"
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
            rt.state.change_folder_session, None,
            "X-265: Space on `change-folder-cancel` must close change-folder modal"
        );
    }

    #[test]
    fn t115_x265_folder_browser_rows_are_tab_stops() {
        t115_assert_fs_rows_are_tab_stops();
        t115_assert_change_folder_controls_keyboard();
        t115_assert_change_folder_cancel_keyboard();
    }
}

