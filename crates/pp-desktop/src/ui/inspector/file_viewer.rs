use pp_protocol::types::{
    ConversationId, FileViewResponse,
};
use pp_state::AppAction;
use rune::{
    Cursor, El, ScrollSpec, SurfaceFit, Tx, col, el, rich, row, text,
};
use rune_kit::syntax::{Highlighter, SyntaxTheme, lang_for_path};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, scroll_bar_style};
use crate::ui::icons;

use super::widgets::{badge_pill, icon_small_button, icon_primary_button, format_bytes};
use super::files::{insert_at_path_into_composer, is_image_path};

pub(super) const FILE_PREVIEW_MAX_LINES: usize = 350;
pub(super) const FILE_PREVIEW_MAX_BYTES: usize = 24 * 1024;

impl DesktopState {
    /// Bumps the generation cell tracked by `render_file_viewer` so enclosing memos
    /// (`inspector-window` and `file-viewer-pane`) rebuild on the next frame.
    pub(crate) fn bump_file_viewer_ui(&self) {
        self.file_viewer_ui_gen
            .set(self.file_viewer_ui_gen.get().wrapping_add(1));
    }
}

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
    rune::memo::track_generation(&s.file_viewer_ui_gen);

    let is_image = view.kind == "image" || is_image_path(&view.path);
    let is_text = !is_image && view.text.is_some();
    let wrap_on = s.file_viewer_wrap.get(&cid).copied().unwrap_or(false);

    let canonical_img_key = is_image.then(|| format!("file:{cid}:{}", view.path));
    let display_img_key = (is_image && !view.display.is_empty() && view.display != view.path)
        .then(|| format!("file:{cid}:{}", view.display));
    let img_state = if let Some(ref canonical) = canonical_img_key {
        let decoded_key = if s.decoded_images.contains_key(canonical) {
            Some(canonical.clone())
        } else {
            display_img_key
                .as_ref()
                .filter(|dk| s.decoded_images.contains_key(*dk))
                .cloned()
        };
        let decoded = decoded_key.is_some();
        let display_inflight = display_img_key
            .as_ref()
            .is_some_and(|dk| s.image_requests_inflight.contains(dk));
        let failed = !decoded
            && (s.image_fetch_failed.contains(canonical)
                || (!s.image_requests_inflight.contains(canonical)
                    && display_img_key
                        .as_ref()
                        .is_some_and(|dk| s.image_fetch_failed.contains(dk))));
        if !decoded && !failed && !display_inflight {
            s.request_file_image(cid, &view.path);
        }
        let inflight = display_inflight
            || s.image_requests_inflight.contains(canonical)
            || s.image_auto_requested
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(canonical);
        (decoded_key, inflight, failed)
    } else {
        (None, false, false)
    };
    let viewer_ver = (
        cid,
        view.path.as_str(),
        view.display.as_str(),
        view.kind.as_str(),
        view.size,
        view.truncated,
        view.text.as_ref().map(String::len),
        view.entries.as_ref().map(Vec::len),
        wrap_on,
        (img_state.0.as_deref(), img_state.1, img_state.2),
        s.theme_memo_key(),
    );

    rune::memo("file-viewer-pane", viewer_ver, || {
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
            .child(icons::svg(&icons::FILE, 13.5, t.muted).key("file-viewer-icon"))
            .child(
                text(display_path)
                    .key("file-viewer-path")
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            );

        if let Some(lang_name) = lang {
            viewer_header = viewer_header.child(
                badge_pill(lang_name, t.link, t.card_raised, k, t).key("file-viewer-lang"),
            );
        }

        viewer_header = viewer_header.child(
            text(format_bytes(view.size))
                .key("file-viewer-size")
                .font(k.ty.small)
                .color(t.muted),
        );

        if is_text {
            let wrap_toggle = row()
                .key("file-viewer-wrap-toggle")
                .px(7.0)
                .py(2.5)
                .items_center()
                .radius(t.r_control)
                .fill(if wrap_on { t.brand_soft } else { t.card_raised })
                .border(
                    1.0,
                    if wrap_on {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair_strong
                    },
                )
                .hover_fill(if wrap_on {
                    t.brand.alpha(0.22)
                } else {
                    k.c.hover
                })
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .focusable(true)
                .press_on_return()
                .label("Wrap long lines")
                .help(if wrap_on {
                    "Disable soft line wrap"
                } else {
                    "Wrap long lines"
                })
                .on_press(move |st: &mut DesktopState| {
                    let entry = st.file_viewer_wrap.entry(cid).or_insert(false);
                    *entry = !*entry;
                    st.bump_file_viewer_ui();
                })
                .child(
                    text("Wrap")
                        .font(k.ty.small_medium)
                        .color(if wrap_on { t.brand } else { t.text }),
                );
            viewer_header = viewer_header.child(wrap_toggle);
        }

        viewer_header = viewer_header.child(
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
            .child(
                icon_small_button(
                    &icons::CLIP,
                    "Attach to composer",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        insert_at_path_into_composer(st, &path_for_attach);
                    },
                )
                .key("file-viewer-attach"),
            )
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

        let allow_x_scroll = is_text && !wrap_on;
        let mut content_col = if allow_x_scroll {
            col()
                .key("file-viewer-content")
                .items_start()
                .padding(12.0)
                .gap(8.0)
        } else {
            col()
                .key("file-viewer-content")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
        };

        if is_image {
            let path_for_load = view.path.clone();
            let title_for_lb = display_path.to_string();

            if let Some(ref decoded_key) = img_state.0
                && let Some(img) = s.decoded_images.get(decoded_key)
            {
                let lb_key = decoded_key.clone();
                content_col = content_col
                    .child(
                        el().key(format!("file-img-preview-{decoded_key}"))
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
                            .key("file-img-lightbox-hint")
                            .font(k.ty.small)
                            .color(t.faint)
                            .flow(),
                    );
            } else if img_state.2 {
                let canonical_retry = canonical_img_key.clone();
                let display_retry = display_img_key.clone();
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
                            row()
                                .key("file-img-error-msg")
                                .gap(6.0)
                                .items_center()
                                .child(icons::svg(&icons::ALERT, 13.5, t.muted))
                                .child(
                                    text("Couldn't load image preview")
                                        .font(k.ty.small)
                                        .color(t.muted)
                                        .flow(),
                                ),
                        )
                        .child(
                            icon_primary_button(
                                &icons::RELOAD,
                                "Retry",
                                k,
                                t,
                                move |st: &mut DesktopState| {
                                    if let Some(ref key) = canonical_retry {
                                        st.image_fetch_failed.remove(key);
                                    }
                                    if let Some(ref key) = display_retry {
                                        st.image_fetch_failed.remove(key);
                                    }
                                    st.ensure_file_image(cid, &path_for_load);
                                    st.bump_file_viewer_ui();
                                },
                            )
                            .key("file-img-retry")
                            .role("button")
                            .focusable(true)
                            .press_on_return()
                            .label("Retry loading image preview"),
                        ),
                );
            } else {
                content_col = content_col.child(
                    col()
                        .key("file-img-placeholder")
                        .w_full()
                        .padding(18.0)
                        .gap(8.0)
                        .items_center()
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text("Loading image preview…")
                                .key("file-img-loading-text")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        ),
                );
            }
        } else if let Some(code) = view.text.as_deref() {
            let (preview_code, preview_truncated) = truncate_preview_code(code);
            let highlights = Highlighter::builtin().highlight(lang, preview_code);
            let syn_theme = SyntaxTheme::from_kit(k);
            let spans = syn_theme.spans(&highlights, 0);
            let code_el = if wrap_on {
                rich(preview_code, spans)
                    .key("file-viewer-code")
                    .font(k.ty.mono)
                    .color(t.body)
                    .flow()
                    .selectable(true)
            } else {
                rich(preview_code, spans)
                    .key("file-viewer-code")
                    .font(k.ty.mono)
                    .color(t.body)
                    .nowrap()
                    .selectable(true)
            };
            content_col = content_col.child(code_el);
            if preview_truncated {
                content_col = content_col.child(
                    badge_pill(
                        "File truncated at 350 lines for instant preview",
                        t.warn,
                        t.warn_soft,
                        k,
                        t,
                    )
                    .key("file-viewer-truncated"),
                );
            } else if view.truncated.unwrap_or(false) {
                content_col = content_col.child(
                    badge_pill("Output truncated", t.warn, t.warn_soft, k, t)
                        .key("file-viewer-truncated"),
                );
            }
        } else if let Some(entries) = view.entries.as_ref() {
            for entry in entries {
                let next_path = if view.path.is_empty() || view.path == "." {
                    entry.name.clone()
                } else {
                    format!("{}/{}", view.path.trim_end_matches('/'), entry.name)
                };
                let entry_key = format!("file-viewer-entry-{next_path}");
                content_col = content_col.child(
                    row()
                        .key(entry_key)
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
                    .key("file-viewer-binary")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }

        let scroll_view = if allow_x_scroll {
            let bar_style = scroll_bar_style(k);
            col()
                .key("file-viewer-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .fill(t.well)
                .scroll_xy()
                .child(content_col)
                .scroll_bars_xy_styled(bar_style, bar_style)
        } else {
            col()
                .key("file-viewer-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .fill(t.well)
                .scroll(ScrollSpec::default())
                .child(content_col)
                .pocket_scroll_bar(k)
        };

        col()
            .key("file-viewer-pane")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(viewer_header)
            .child(action_bar)
            .child(scroll_view)
    })
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ConversationId, FileViewResponse};
    use pp_state::InspectorTab;
    use rune::{Env, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::PocketTokens;
    use crate::worker::{BackendCommand, BackendEvent};

    const PNG_1X1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
        0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
        0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
        0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
        0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    fn long_line_text() -> String {
        format!(
            "const LONG_CONFIG = \"{}\";\nconst SHORT = 1;\n",
            "segment_0123456789_".repeat(16)
        )
    }

    fn files_viewer_runtime(
        view: FileViewResponse,
        viewport: (f32, f32),
    ) -> (
        Runtime<DesktopState>,
        tokio_mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::Files;
        let cid: ConversationId = st.app.active_session.expect("active demo session");
        let room = st.app.rooms.get_mut(&cid).expect("active demo room");
        room.selected_file_path = Some(view.display.clone());
        room.selected_file_view = Some(view);

        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        (rt, rx)
    }

    fn code_element_rect(rt: &Runtime<DesktopState>, needle: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && (e.key.as_deref() == Some("file-viewer-code")
                        || e.text.as_deref().is_some_and(|t| t.contains(needle)))
            })
            .unwrap_or_else(|| panic!("missing code element containing `{needle}`"))
            .rect
    }

    fn scroll_axes_of(rt: &Runtime<DesktopState>, key: &str) -> [bool; 2] {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element `{key}`"))
            .scroll_axes
    }

    fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn drain_image_fetches(
        rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<(ConversationId, String)> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::FetchFileImage { conv_id, path } = cmd {
                out.push((conv_id, path));
            }
        }
        out
    }

    #[test]
    fn t52_sc04_long_line_is_wider_than_scroll_viewport_without_outer_overflow() {
        let code = long_line_text();
        assert!(code.lines().next().unwrap().len() >= 300);
        let view = FileViewResponse {
            path: "/workspace/src/config.ts".into(),
            display: "src/config.ts".into(),
            kind: "text".into(),
            size: code.len() as u64,
            text: Some(code),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let scroll_rect = rect_of(&rt, "file-viewer-scroll");
        let code_rect = code_element_rect(&rt, "const LONG_CONFIG");

        assert!(
            scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "unwrapped code viewer must enable horizontal scrolling"
        );
        assert!(
            code_rect[2] > scroll_rect[2] + 100.0,
            "300-char unwrapped code element ({code_rect:?}) must be wider than file-viewer-scroll viewport ({scroll_rect:?})"
        );
        assert_no_horizontal_overflow(&rt, "", "T-52 SC-04 unwrapped file viewer at 1280x800");
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );

        // Verify the content column itself expands to fit the wide code (no w_full cap)
        // and that a visible horizontal scrollbar thumb is shown at rest.
        let all = rt.elements();
        let scroll_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("file-viewer-scroll"))
            .expect("file-viewer-scroll element");
        let content_rect = all
            .iter()
            .find(|e| !e.exiting && e.parent == Some(scroll_idx))
            .expect("content column inside file-viewer-scroll")
            .rect;
        assert!(
            content_rect[2] > scroll_rect[2] + 100.0 && content_rect[2] >= code_rect[2] + 20.0,
            "content column ({content_rect:?}) must expand around wide code ({code_rect:?}) without w_full cap (viewport={scroll_rect:?})"
        );

        let pane_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("file-viewer-pane"))
            .expect("file-viewer-pane element");
        let k = crate::ui::build_kit_cached_for_state(&rt.state);
        let t = *k.ext::<PocketTokens>();
        let is_desc = |idx: usize, anc: usize| {
            let mut cur = all[idx].parent;
            while let Some(p) = cur {
                if p == anc {
                    return true;
                }
                cur = all[p].parent;
            }
            false
        };
        let visible_x_thumbs = all
            .iter()
            .enumerate()
            .filter(|(idx, e)| {
                !e.exiting
                    && is_desc(*idx, pane_idx)
                    && e.rect[2] > e.rect[3]
                    && e.rect[2] > 0.0
                    && e.rect[3] > 0.0
                    && e.opacity > 0.0
                    && e.layer_opacity > 0.0
                    && e.effective_fill.unwrap_or(e.fill) == t.hair_strong
            })
            .count();
        assert!(
            visible_x_thumbs >= 1,
            "unwrapped 300-char file must show a visible horizontal scrollbar thumb at rest"
        );

        // Verify the scroll viewport actually scrolls horizontally.
        let x_before = code_rect[0];
        rt.update(|_, tx| tx.scroll_to_instant("file-viewer-scroll", 400.0, 0.0));
        for step in 4..6 {
            rt.frame(step as f64 * 0.5);
        }
        let code_rect_after = code_element_rect(&rt, "const LONG_CONFIG");
        assert!(
            code_rect_after[0] < x_before - 100.0,
            "file-viewer-scroll must actually scroll sideways (before={code_rect:?}, after={code_rect_after:?}, viewport={scroll_rect:?})"
        );
    }

    #[test]
    fn t52_sc04_wrap_toggle_wraps_long_line_and_grows_height() {
        let code = long_line_text();
        let view = FileViewResponse {
            path: "/workspace/src/config.ts".into(),
            display: "src/config.ts".into(),
            kind: "text".into(),
            size: code.len() as u64,
            text: Some(code),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let scroll_rect = rect_of(&rt, "file-viewer-scroll");
        let unwrapped_rect = code_element_rect(&rt, "const LONG_CONFIG");

        if let Err(err) = rt.try_click("file-viewer-wrap-toggle") {
            panic!("Wrap toggle must be rendered and clickable: {err}");
        }
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }

        let wrapped_rect = code_element_rect(&rt, "const LONG_CONFIG");
        assert!(
            !scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "wrapped file viewer must disable horizontal scroll"
        );
        assert!(
            wrapped_rect[3] > unwrapped_rect[3] * 2.0,
            "wrapping a 300-char line must grow content height: unwrapped={unwrapped_rect:?}, wrapped={wrapped_rect:?}"
        );
        assert!(
            wrapped_rect[2] <= scroll_rect[2] + 1.0,
            "wrapped code element ({wrapped_rect:?}) must fit inside viewport ({scroll_rect:?})"
        );
        assert_no_horizontal_overflow(&rt, "", "T-52 SC-04 wrapped file viewer at 1280x800");

        // Toggle back off and verify wide horizontal scroll returns.
        rt.click("file-viewer-wrap-toggle");
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }
        let restored_rect = code_element_rect(&rt, "const LONG_CONFIG");
        assert!(
            scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "toggling Wrap off must restore horizontal scrolling"
        );
        assert!(
            restored_rect[2] > scroll_rect[2] + 100.0,
            "toggling Wrap off must restore full line width: {restored_rect:?} vs {scroll_rect:?}"
        );
    }

    #[test]
    fn t52_sc05_opening_image_auto_loads_once_and_retry_only_after_failure() {
        let view = FileViewResponse {
            path: "/workspace/mockup.png".into(),
            display: "mockup.png".into(),
            kind: "image".into(),
            size: 1740,
            text: None,
            truncated: None,
            entries: None,
        };
        let (mut rt, mut rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let cid = rt.state.app.active_session.expect("active session");

        let fetches = drain_image_fetches(&mut rx);
        assert_eq!(
            fetches,
            vec![(cid, "/workspace/mockup.png".to_string())],
            "opening mockup.png must auto-dispatch FetchFileImage once with no press"
        );
        assert!(
            has_text(&rt, "Loading image preview"),
            "image viewer must show loading text until bytes arrive"
        );
        assert!(
            !has_text(&rt, "Load preview"),
            "image viewer must not gate preview behind a Load preview button"
        );
        assert!(
            !has_key(&rt, "file-img-retry"),
            "retry button must stay hidden while loading"
        );

        // Additional frames must not re-dispatch.
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            drain_image_fetches(&mut rx).is_empty(),
            "image auto-load must fire once per path, not on every frame"
        );

        // On fetch failure, show retry button and do not loop fetches.
        let key = format!("file:{cid}:/workspace/mockup.png");
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::ImageFetchFailed { key: key.clone() });
        });
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_key(&rt, "file-img-retry"),
            "failed image load must show the retry button"
        );
        assert!(
            drain_image_fetches(&mut rx).is_empty(),
            "failed image must not auto-refetch in a loop"
        );

        // Pressing retry dispatches one fresh fetch and returns to loading state.
        rt.click("file-img-retry");
        for step in 12..16 {
            rt.frame(step as f64 * 0.5);
        }
        assert_eq!(
            drain_image_fetches(&mut rx),
            vec![(cid, "/workspace/mockup.png".to_string())],
            "clicking retry must dispatch one fresh FetchFileImage"
        );
        assert!(
            has_text(&rt, "Loading image preview"),
            "after pressing retry, viewer must return to loading state"
        );
        assert!(
            !has_key(&rt, "file-img-retry"),
            "retry button must hide while retry is in flight"
        );

        // Delivering bytes displays the image preview.
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::ImageBytesReady {
                key: key.clone(),
                bytes: PNG_1X1.to_vec(),
            });
        });
        for step in 16..20 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_key(&rt, &format!("file-img-preview-{key}")),
            "decoded image bytes must render the image preview"
        );
        assert_no_horizontal_overflow(&rt, "", "T-52 SC-05 image preview at 1280x800");
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn t52_sc04_wrap_state_is_kept_per_session_tab() {
        let code = long_line_text();
        let make_view = || FileViewResponse {
            path: "/workspace/src/config.ts".into(),
            display: "src/config.ts".into(),
            kind: "text".into(),
            size: code.len() as u64,
            text: Some(code.clone()),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(make_view(), (1280.0, 800.0));
        let cid_a = rt.state.app.active_session.expect("first session");
        let cid_b = rt
            .state
            .app
            .rooms
            .keys()
            .copied()
            .find(|&id| id != cid_a)
            .expect("second demo room");
        if let Some(room_b) = rt.state.app.rooms.get_mut(&cid_b) {
            room_b.selected_file_path = Some("src/config.ts".into());
            room_b.selected_file_view = Some(make_view());
        }

        // Turn Wrap on for session A.
        rt.click("file-viewer-wrap-toggle");
        for step in 4..6 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            !scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "session A must have Wrap on"
        );

        // Switch to session B: Wrap starts off.
        rt.update(|st, _| {
            st.app.active_session = Some(cid_b);
        });
        for step in 6..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "session B must keep its own Wrap=off state"
        );

        // Switch back to session A: Wrap is still on.
        rt.update(|st, _| {
            st.app.active_session = Some(cid_a);
        });
        for step in 8..10 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            !scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "returning to session A must keep Wrap=on"
        );
    }

    #[test]
    fn t52_sc05_image_prefetched_by_display_path_renders_without_second_fetch() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::Files;
        let cid = st.app.active_session.expect("active demo session");

        // Simulate files.rs clicking mockup.png (dispatches FetchFileImage for relative display path)
        // before FileViewed arrives with the server's resolved absolute path.
        st.ensure_file_image(cid, "mockup.png");
        let initial = drain_image_fetches(&mut rx);
        assert_eq!(initial, vec![(cid, "mockup.png".to_string())]);

        let room = st.app.rooms.get_mut(&cid).expect("active demo room");
        room.selected_file_path = Some("mockup.png".into());
        room.selected_file_view = Some(FileViewResponse {
            path: "/workspace/mockup.png".into(),
            display: "mockup.png".into(),
            kind: "image".into(),
            size: 1740,
            text: None,
            truncated: None,
            entries: None,
        });

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(
            drain_image_fetches(&mut rx).is_empty(),
            "viewer must not duplicate FetchFileImage while display-path fetch is already in flight"
        );
        assert!(
            has_text(&rt, "Loading image preview"),
            "viewer must show loading text while display-path fetch is in flight"
        );

        let display_key = format!("file:{cid}:mockup.png");
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::ImageBytesReady {
                key: display_key.clone(),
                bytes: PNG_1X1.to_vec(),
            });
        });
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_key(&rt, &format!("file-img-preview-{display_key}")),
            "image fetched under display key must display immediately once decoded"
        );
    }
}

