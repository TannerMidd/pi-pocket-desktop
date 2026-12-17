use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::super::widgets::{secondary_button, path_basename};
use super::super::KEY_NEW_FOLDER;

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
                    .child(
                        row()
                            .key(format!("fav-dir-pick-{fav}"))
                            .fluid()
                            .gap(4.0)
                            .items_center()
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState| {
                                st.app.new_session_cwd = fav_path.clone();
                                st.new_session_cwd_edit.replace_text(&fav_path);
                                st.dispatch(AppAction::BrowseFs {
                                    path: Some(fav_path.clone()),
                                    hidden: false,
                                });
                            })
                            .child(icons::svg(&icons::STAR, 11.5, t.warn))
                            .child(
                                text(short)
                                    .font(k.ty.small_medium)
                                    .color(if active { t.brand } else { t.text })
                                    .truncate(),
                            ),
                    )
                    .child(
                        row()
                            .key(format!("fav-dir-rm-{fav}"))
                            .size(16.0, 16.0)
                            .center()
                            .radius(4.0)
                            .hover_fill(k.c.hover)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState| {
                                st.app.folder_favorites.retain(|f| f != &fav_unstar);
                                st.send_command(BackendCommand::SetFolderFavorite {
                                    path: fav_unstar.clone(),
                                    starred: false,
                                });
                            })
                            .child(icons::svg(&icons::CLOSE, 11.0, t.faint)),
                    ),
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
    st.send_command(BackendCommand::CreateFolder { path: full_path });
}

