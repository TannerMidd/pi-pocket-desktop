use pp_protocol::types::{
    ConversationId, FileViewResponse,
};
use pp_state::AppAction;
use rune::{
    Cursor, El, SurfaceFit, Tx, col, el, rich, row, text,
};
use rune_kit::syntax::{Highlighter, SyntaxTheme, lang_for_path};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{badge_pill, icon_small_button, icon_primary_button, format_bytes};
use super::files::{insert_at_path_into_composer, is_image_path};

pub(super) const FILE_PREVIEW_MAX_LINES: usize = 350;
pub(super) const FILE_PREVIEW_MAX_BYTES: usize = 24 * 1024;

pub(super) fn truncate_preview_code(code: &str) -> (&str, bool) {
    let mut byte_end = code.len();
    let mut truncated = false;

    if code.len() > FILE_PREVIEW_MAX_BYTES {
        let mut cut = FILE_PREVIEW_MAX_BYTES;
        while cut > 0 && !code.is_char_boundary(cut) {
            cut -= 1;
        }
        if let Some(nl) = code[..cut].rfind('\n') {
            byte_end = nl;
        } else {
            byte_end = cut;
        }
        truncated = true;
    }

    let slice = &code[..byte_end];
    let mut line_count = 0usize;
    for (idx, b) in slice.bytes().enumerate() {
        if b == b'\n' {
            line_count += 1;
            if line_count >= FILE_PREVIEW_MAX_LINES {
                if idx + 1 < code.len() {
                    return (&code[..idx], true);
                }
                break;
            }
        }
    }

    (slice, truncated)
}


pub(super) fn render_file_viewer(
    s: &DesktopState,
    cid: ConversationId,
    view: &FileViewResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_image = is_image_path(&view.path);
    let img_state = if is_image {
        let img_key = format!("file:{cid}:{}", view.path);
        (
            s.decoded_images.contains_key(&img_key),
            s.image_requests_inflight.contains(&img_key),
        )
    } else {
        (false, false)
    };
    let viewer_ver = (
        cid,
        view.path.as_str(),
        view.display.as_str(),
        view.size,
        view.truncated,
        view.text.as_ref().map(String::len),
        view.entries.as_ref().map(Vec::len),
        img_state,
        s.theme_memo_key(),
    );

    rune::memo("file-viewer-memo", viewer_ver, || {
        let display_path = if view.display.is_empty() {
            &view.path
        } else {
            &view.display
        };
        let lang = lang_for_path(&view.path);
        let path_for_attach = view.path.clone();
        let path_for_copy = view.path.clone();

        let mut viewer_header = row()
            .key("file-viewer-header")
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(6.0)
            .items_center()
            .fill(t.card)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(icons::svg(&icons::FILE, 13.5, t.muted))
            .child(
                text(display_path)
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            );

        if let Some(lang_name) = lang {
            viewer_header =
                viewer_header.child(badge_pill(lang_name, t.link, t.card_raised, k, t));
        }

        viewer_header = viewer_header
            .child(
                text(format_bytes(view.size))
                    .font(k.ty.small)
                    .color(t.muted),
            )
            .child(
                row()
                    .key("file-viewer-close")
                    .size(22.0, 22.0)
                    .center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .help("Close file preview")
                    .on_press(move |st: &mut DesktopState| {
                        if let Some(r) = st.app.rooms.get_mut(&cid) {
                            r.selected_file_view = None;
                        }
                    })
                    .child(icons::svg(&icons::CLOSE, 13.0, t.muted)),
            );

        let action_bar = row()
            .key("file-viewer-actions")
            .w_full()
            .px(10.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .fill(t.panel)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(icon_small_button(
                &icons::CLIP,
                "Attach to composer",
                k,
                t,
                move |st: &mut DesktopState| {
                    insert_at_path_into_composer(st, &path_for_attach);
                },
            ))
            .child(
                row()
                    .key("file-viewer-copy-path")
                    .px(9.0)
                    .py(4.0)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                        tx.copy(path_for_copy.clone());
                        st.app
                            .push_notice("info", format!("Copied path: {path_for_copy}"));
                    })
                    .child(icons::svg(&icons::COPY, 12.5, t.muted))
                    .child(text("Copy path").font(k.ty.small_medium).color(t.text)),
            );

        let mut content_col = col().w_full().padding(12.0).gap(8.0);

        if is_image {
            let img_key = format!("file:{cid}:{}", view.path);
            let path_for_load = view.path.clone();
            let title_for_lb = display_path.to_string();

            if let Some(img) = s.decoded_images.get(&img_key) {
                let lb_key = img_key.clone();
                content_col = content_col
                    .child(
                        el().key(format!("file-img-preview-{img_key}"))
                            .w_full()
                            .h(260.0)
                            .radius(t.r_card)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .clip_rounded(t.r_card)
                            .pixels_fit(img.pixels(), SurfaceFit::Fit)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .help("Click to open in lightbox")
                            .on_press(move |st: &mut DesktopState| {
                                st.lightbox_image_key = Some(lb_key.clone());
                                st.lightbox_title = title_for_lb.clone();
                                st.open_overlay(Overlay::ImageLightbox);
                            }),
                    )
                    .child(
                        text("Click preview to open full-size lightbox")
                            .font(k.ty.small)
                            .color(t.faint),
                    );
            } else {
                let loading = s.image_requests_inflight.contains(&img_key);
                content_col = content_col.child(
                    col()
                        .key("file-img-placeholder")
                        .w_full()
                        .padding(18.0)
                        .gap(10.0)
                        .items_center()
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text(if loading {
                                "Loading image preview…"
                            } else {
                                "Image file ready for preview"
                            })
                            .font(k.ty.small)
                            .color(t.muted),
                        )
                        .child(icon_primary_button(
                            &icons::EYE,
                            "Load preview",
                            k,
                            t,
                            move |st: &mut DesktopState| {
                                st.ensure_file_image(cid, &path_for_load);
                            },
                        )),
                );
            }
        } else if let Some(code) = view.text.as_deref() {
            let (preview_code, preview_truncated) = truncate_preview_code(code);
            let highlights = Highlighter::builtin().highlight(lang, preview_code);
            let syn_theme = SyntaxTheme::from_kit(k);
            let spans = syn_theme.spans(&highlights, 0);
            let code_el = rich(preview_code, spans)
                .font(k.ty.mono)
                .color(t.body)
                .nowrap()
                .selectable(true);
            content_col = content_col.child(code_el);
            if preview_truncated {
                content_col = content_col.child(badge_pill(
                    "File truncated at 350 lines for instant preview",
                    t.warn,
                    t.warn_soft,
                    k,
                    t,
                ));
            } else if view.truncated.unwrap_or(false) {
                content_col = content_col.child(badge_pill(
                    "Output truncated",
                    t.warn,
                    t.warn_soft,
                    k,
                    t,
                ));
            }
        } else if let Some(entries) = view.entries.as_ref() {
            for entry in entries {
                let next_path = if view.path.is_empty() || view.path == "." {
                    entry.name.clone()
                } else {
                    format!("{}/{}", view.path.trim_end_matches('/'), entry.name)
                };
                content_col = content_col.child(
                    row()
                        .w_full()
                        .px(7.0)
                        .py(4.0)
                        .gap(6.0)
                        .items_center()
                        .radius(t.r_row)
                        .hover_fill(k.c.hover)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            st.dispatch(AppAction::ViewFile {
                                id: cid,
                                path: next_path.clone(),
                            });
                        })
                        .child(icons::svg(
                            if entry.dir {
                                &icons::FOLDER
                            } else {
                                &icons::FILE
                            },
                            13.5,
                            if entry.dir { t.link } else { t.muted },
                        ))
                        .child(
                            text(&entry.name)
                                .font(k.ty.mono)
                                .color(if entry.dir { t.link } else { t.body })
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        ),
                );
            }
        } else {
            content_col = content_col.child(
                text("Binary or non-text file cannot be previewed.")
                    .font(k.ty.small)
                    .color(t.muted),
            );
        }

        col()
            .key("file-viewer-pane")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(viewer_header)
            .child(action_bar)
            .child(
                col()
                    .key("file-viewer-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .fill(t.well)
                    .scroll_xy()
                    .child(content_col)
                    .scroll_bars_xy(k),
            )
    })
}

