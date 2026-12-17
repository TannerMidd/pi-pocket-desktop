use pp_state::{AppAction, RoomState};
use rune::{
    Color, Cursor, El, ScrollSpec, Span, col, el, rich, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{empty_state, badge_pill, icon_small_button, split_path_parts};
use super::file_viewer::render_file_viewer;
use super::header::open_session_artifact_viewer;

pub(super) fn is_image_path(path: &str) -> bool {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif"
    )
}

pub(super) fn insert_at_path_into_composer(st: &mut DesktopState, path: &str) {
    let mention = format!("@{path}");
    let cur = st.composer_edit.text.clone();
    let updated = if cur.is_empty() {
        format!("{mention} ")
    } else if cur.ends_with(char::is_whitespace) {
        format!("{cur}{mention} ")
    } else {
        format!("{cur} {mention} ")
    };
    st.composer_edit.replace_text(&updated);
    st.app
        .push_notice("info", format!("Attached {mention} to composer"));
}

// ---------------------------------------------------------------------------
// Files Tab
// ---------------------------------------------------------------------------

const MAX_SHOWN_FILES: usize = 50;

pub(super) fn render_files_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(room) = room else {
        return empty_state(
            "No active session",
            "Select a session to browse workspace files.",
            k,
            t,
        );
    };
    let cid = room.header.id;
    let theme_key = s.theme_memo_key();

    let filter_input = TextInput::new(&s.file_filter_edit)
        .placeholder("Filter files…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.file_filter_edit)
        .build(k);

    let refresh_btn =
        icon_small_button(&icons::RELOAD, "Refresh", k, t, move |st: &mut DesktopState| {
            st.dispatch(AppAction::LoadFiles(cid));
        });

    let toolbar = row()
        .key("files-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(el().grow(1.0).min_w(0.0).child(filter_input))
        .child(refresh_btn);

    let needle = s.file_filter_edit.text.trim().to_ascii_lowercase();
    let has_preview = room.selected_file_view.is_some();

    let list_inner = rune::memo(
        "files-list-memo",
        (
            cid,
            room.files.len(),
            room.files.first().map(String::as_str),
            room.files.last().map(String::as_str),
            room.selected_file_path.as_deref(),
            needle.as_str(),
            room.artifacts.len(),
            theme_key,
        ),
        || {
            let filtered: Vec<&String> = room
                .files
                .iter()
                .filter(|path| needle.is_empty() || path.to_ascii_lowercase().contains(&needle))
                .collect();

            let mut list_col = col().w_full().padding(6.0).gap(2.0);

            // Session Artifacts quick-open strip
            if !room.artifacts.is_empty() {
                let mut art_sec = col()
                    .key("files-session-artifacts")
                    .w_full()
                    .pb(6.0)
                    .gap(4.0)
                    .child(
                        row()
                            .w_full()
                            .px(6.0)
                            .py(2.0)
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .gap(5.0)
                                    .items_center()
                                    .child(icons::svg(&icons::ARTIFACT, 12.0, t.faint))
                                    .child(
                                        text(format!("SESSION ARTIFACTS ({})", room.artifacts.len()))
                                            .font(k.ty.small_medium)
                                            .color(t.faint),
                                    ),
                            )
                            .child(
                                row()
                                    .key("files-all-artifacts")
                                    .px(6.0)
                                    .py(2.0)
                                    .gap(3.0)
                                    .items_center()
                                    .radius(t.r_row)
                                    .hover_fill(k.c.hover)
                                    .cursor(Cursor::Pointer)
                                    .hit()
                                    .on_press(|st: &mut DesktopState| {
                                        st.run_named_action("artifacts");
                                    })
                                    .child(text("All").font(k.ty.small_medium).color(t.link))
                                    .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link)),
                            ),
                    );

                for (idx, art) in room.artifacts.iter().enumerate() {
                    let art_clone = art.clone();
                    let title = if art.title.trim().is_empty() {
                        art.id.as_str()
                    } else {
                        art.title.as_str()
                    };
                    let kind_str = if art.r#type.is_empty() {
                        "artifact"
                    } else {
                        art.r#type.as_str()
                    };
                    art_sec = art_sec.child(
                        row()
                            .key(format!("file-tab-art-{idx}-{}", art.id))
                            .w_full()
                            .px(8.0)
                            .py(5.0)
                            .gap(6.0)
                            .items_center()
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState| {
                                open_session_artifact_viewer(st, cid, &art_clone);
                            })
                            .child(badge_pill(kind_str, t.spark, t.card_raised, k, t))
                            .child(
                                text(title)
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(
                                text(format!("v{}", art.current.max(1)))
                                    .font(k.ty.mono)
                                    .color(t.faint),
                            ),
                    );
                }
                list_col = list_col
                    .child(art_sec)
                    .child(el().w_full().h(1.0).fill(t.hair));
            }

            if filtered.is_empty() {
                list_col = list_col.child(
                    col().w_full().py(20.0).center().child(
                        text(if room.files.is_empty() {
                            "No workspace files loaded"
                        } else {
                            "No matching files"
                        })
                        .font(k.ty.small)
                        .color(t.muted),
                    ),
                );
            } else {
                let total_files = filtered.len();
                for path in filtered.into_iter().take(MAX_SHOWN_FILES) {
                    let selected = room.selected_file_path.as_deref() == Some(path.as_str());
                    let (dir, name) = split_path_parts(path);
                    let path_click = path.clone();

                    // Single truncated text run per row (filename emphasized + subtle dir)
                    // avoids two-sibling flex truncation thrash during resize.
                    let label_el = if dir.is_empty() {
                        text(name)
                            .font(if selected {
                                k.ty.small_medium
                            } else {
                                k.ty.ui_compact
                            })
                            .color(if selected { t.brand } else { t.text })
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                    } else {
                        let combined = format!("{name}  {dir}");
                        let name_end = name.len();
                        let dir_start = name_end + 2;
                        let spans = vec![
                            Span::new(0, name_end)
                                .weight(if selected { 600.0 } else { 540.0 })
                                .color(if selected { t.brand } else { t.text }),
                            Span::new(dir_start, combined.len())
                                .size(k.ty.small.size)
                                .color(t.faint),
                        ];
                        rich(combined, spans)
                            .font(k.ty.ui_compact)
                            .color(t.text)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                    };

                    let row_el = row()
                        .key(format!("file-row-{path}"))
                        .w_full()
                        .px(8.0)
                        .py(5.0)
                        .gap(6.0)
                        .items_center()
                        .radius(t.r_row)
                        .fill(if selected {
                            t.brand_soft
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            if let Some(r) = st.app.rooms.get_mut(&cid) {
                                r.selected_file_path = Some(path_click.clone());
                            }
                            st.dispatch(AppAction::ViewFile {
                                id: cid,
                                path: path_click.clone(),
                            });
                            if is_image_path(&path_click) {
                                st.ensure_file_image(cid, &path_click);
                            }
                        })
                        .child(icons::svg(
                            &icons::FILE,
                            13.0,
                            if selected { t.brand } else { t.muted },
                        ))
                        .child(label_el);

                    list_col = list_col.child(row_el);
                }
                if total_files > MAX_SHOWN_FILES {
                    list_col = list_col.child(
                        el().w_full().py(6.0).center().child(
                            text(format!(
                                "Showing {MAX_SHOWN_FILES} of {total_files} files — type to filter"
                            ))
                            .font(k.ty.small)
                            .color(t.faint),
                        ),
                    );
                }
            }

            list_col
        },
    );

    let file_list = col()
        .key("files-list-scroll")
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner);

    let file_list = if has_preview {
        file_list
            .h(184.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .scroll_bar(k)
    } else {
        file_list.grow(1.0).scroll_bar(k)
    };

    let mut root = col()
        .key("files-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar)
        .child(file_list);

    if let Some(view) = room.selected_file_view.as_ref() {
        root = root.child(render_file_viewer(s, cid, view, k, t));
    }

    root
}

