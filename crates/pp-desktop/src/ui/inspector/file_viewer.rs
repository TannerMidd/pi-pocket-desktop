use pp_protocol::types::{ConversationId, FileViewResponse};
use pp_state::AppAction;
use rune::{
    Cursor, El, FileDialogOptions, Icon, ScrollSpec, SurfaceFit, Tx, col, el, rich, row, text,
};
use rune_kit::syntax::{Highlight, Highlighter, SyntaxTheme, lang_for_path};
use rune_kit::{Kit, ScrollBar, headless};

use crate::app_state::{DesktopState, Overlay};
use crate::file_dialogs;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, scroll_bar_style};
use crate::ui::icons;
use crate::ui::markdown::{PocketMd, md_ctx};
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};
use crate::worker::{BackendCommand, default_downloads_dir};

use super::files::{insert_at_path_into_composer, is_image_path};
use super::widgets::{badge_pill, format_bytes, icon_primary_button};

pub(super) const FILE_PREVIEW_MAX_LINES: usize = 350;
pub(super) const FILE_PREVIEW_MAX_BYTES: usize = 24 * 1024;
const FILE_PREVIEW_JUMP_MAX_LINES: usize = 3000;
const FILE_PREVIEW_JUMP_MAX_BYTES: usize = 256 * 1024;

static ICON_DOWNLOAD: Icon = Icon {
    name: "download",
    view: 24.0,
    body: r#"<path d="M21 15v4a2 2 0 01-2 2H5a2 2 0 01-2-2v-4M7 10l5 5 5-5M12 15V3" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

impl DesktopState {
    /// Bumps the generation cell tracked by `render_file_viewer` so enclosing memos
    /// (`inspector-window` and `file-viewer-pane`) rebuild on the next frame.
    pub(crate) fn bump_file_viewer_ui(&self) {
        self.file_viewer_ui_gen
            .set(self.file_viewer_ui_gen.get().wrapping_add(1));
    }
}

/// Downloads `remote_path` into the Downloads folder under a free name, with no dialog (SI-02).
fn save_to_downloads(st: &mut DesktopState, conv_id: ConversationId, remote_path: String, name: &str) {
    let dest = file_dialogs::free_download_path(&file_dialogs::downloads_dir(), name);
    st.send_command(BackendCommand::DownloadSessionFile {
        conv_id,
        path: remote_path,
        dest,
    });
}

fn is_markdown_path(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("");
    ext.eq_ignore_ascii_case("md")
        || ext.eq_ignore_ascii_case("markdown")
        || ext.eq_ignore_ascii_case("mdx")
}

fn is_downloadable_view(view: &FileViewResponse) -> bool {
    view.entries.is_none() && view.kind != "folder" && view.kind != "other"
}

fn suggested_download_name(display_path: &str, fallback_path: &str) -> String {
    for candidate in [display_path, fallback_path] {
        let trimmed = candidate.trim().trim_end_matches(['/', '\\']);
        if let Some(name) = trimmed.rsplit(['/', '\\']).next()
            && !name.is_empty()
            && name != "."
            && name != ".."
        {
            return name.to_string();
        }
    }
    "file".to_string()
}

fn truncate_preview_code_with_limits(
    code: &str,
    max_lines: usize,
    max_bytes: usize,
) -> (&str, bool) {
    let mut byte_end = code.len();
    let mut truncated = false;

    if code.len() > max_bytes {
        let mut cut = max_bytes;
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
            if line_count >= max_lines {
                if idx + 1 < code.len() {
                    return (&code[..idx], true);
                }
                break;
            }
        }
    }

    (slice, truncated)
}

pub(super) fn truncate_preview_code(code: &str) -> (&str, bool) {
    truncate_preview_code_with_limits(code, FILE_PREVIEW_MAX_LINES, FILE_PREVIEW_MAX_BYTES)
}

fn truncate_preview_code_for_line(code: &str, target_line: Option<u32>) -> (&str, bool, usize) {
    let want_lines = target_line
        .map(|l| (l as usize).saturating_add(50))
        .unwrap_or(FILE_PREVIEW_MAX_LINES);
    if want_lines <= FILE_PREVIEW_MAX_LINES {
        let (slice, trunc) = truncate_preview_code(code);
        return (slice, trunc, FILE_PREVIEW_MAX_LINES);
    }
    let max_lines = want_lines.min(FILE_PREVIEW_JUMP_MAX_LINES);
    let (slice, trunc) =
        truncate_preview_code_with_limits(code, max_lines, FILE_PREVIEW_JUMP_MAX_BYTES);
    (slice, trunc, max_lines)
}

#[allow(clippy::too_many_arguments)]
fn viewer_action_btn_tx(
    key: &str,
    icon: &'static Icon,
    label_text: &str,
    a11y_label: &str,
    tooltip: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let body = kit_focus_ring(
        row()
            .key(key)
            .min_w(24.0)
            .min_h(24.0)
            .px(8.5)
            .py(4.0)
            .gap(4.5)
            .items_center()
            .justify_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .hit()
            .help(tooltip)
            .child(icons::svg(icon, 12.5, t.muted).a11y_hidden())
            .child(text(label_text).font(k.ty.small_medium).color(t.text)),
        k,
    );
    headless::Button::new(body)
        .label(a11y_label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

fn viewer_action_btn(
    key: &str,
    icon: &'static Icon,
    label_text: &str,
    tooltip: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .px(8.5)
        .py(4.0)
        .gap(4.5)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .help(tooltip)
        .child(icons::svg(icon, 12.5, t.muted).a11y_hidden())
        .child(text(label_text).font(k.ty.small_medium).color(t.text));
    sheet_button(body, label_text, false, k, on_press)
}

/// Splits `code` into `(1-based line number, byte_start, byte_end)` tuples excluding `\n` and
/// trailing `\r`. Strips a single trailing newline so `"a\nb\n"` produces 2 lines (matching web).
fn code_line_ranges(code: &str) -> Vec<(u32, usize, usize)> {
    let trimmed = code.strip_suffix('\n').unwrap_or(code);
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut line_no = 1u32;
    for (idx, b) in trimmed.bytes().enumerate() {
        if b == b'\n' {
            let end = if idx > start && trimmed.as_bytes()[idx - 1] == b'\r' {
                idx - 1
            } else {
                idx
            };
            out.push((line_no, start, end));
            line_no = line_no.saturating_add(1);
            start = idx + 1;
        }
    }
    let end = if trimmed.len() > start && trimmed.as_bytes()[trimmed.len() - 1] == b'\r' {
        trimmed.len() - 1
    } else {
        trimmed.len()
    };
    out.push((line_no, start, end));
    out
}

#[allow(clippy::too_many_arguments)]
fn render_source_lines(
    cid: ConversationId,
    view_path: &str,
    preview_code: &str,
    highlights: &[Highlight],
    syn_theme: &SyntaxTheme,
    wrap_on: bool,
    target_line: Option<u32>,
    jump_gen: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let lines = code_line_ranges(preview_code);
    let max_line_no = lines.last().map(|(n, _, _)| *n).unwrap_or(1);
    let digits = max_line_no.to_string().len();
    let gutter_w = (digits as f32 * 8.0 + 10.0).max(26.0);

    let mut code_col = if wrap_on {
        col().key("file-viewer-code").w_full().min_w(0.0).gap(1.0)
    } else {
        col().key("file-viewer-code").items_start().gap(1.0)
    };

    let mut hi_cursor = 0usize;
    let mut line_hl: Vec<Highlight> = Vec::new();

    for (line_no, start, end) in lines {
        while hi_cursor < highlights.len() && highlights[hi_cursor].0.end <= start {
            hi_cursor += 1;
        }
        line_hl.clear();
        let mut scan = hi_cursor;
        while scan < highlights.len() {
            let (ref r, paint) = highlights[scan];
            if r.start >= end {
                break;
            }
            let s_off = r.start.max(start) - start;
            let e_off = r.end.min(end) - start;
            if e_off > s_off {
                line_hl.push((s_off..e_off, paint));
            }
            scan += 1;
        }

        let raw_line = &preview_code[start..end];
        let is_target = target_line == Some(line_no);
        let spans = if raw_line.is_empty() {
            Vec::new()
        } else {
            syn_theme.spans(&line_hl, 0)
        };
        let display_line = if raw_line.is_empty() { " " } else { raw_line };

        let line_text = if wrap_on {
            rich(display_line, spans)
                .font(k.ty.mono)
                .color(t.body)
                .grow(1.0)
                .flow()
                .selectable(true)
        } else {
            rich(display_line, spans)
                .font(k.ty.mono)
                .color(t.body)
                .nowrap()
                .selectable(true)
        };

        let mut gutter = row()
            .w(gutter_w)
            .justify_end()
            .child(
                text(line_no.to_string())
                    .font(k.ty.mono)
                    .color(if is_target { t.brand } else { t.faint })
                    .selectable(false),
            );

        let mut line_row = row()
            .key(format!("file-viewer-line-{line_no}"))
            .gap(10.0)
            .items_start()
            .px(4.0)
            .py(0.5)
            .radius(3.0);
        if wrap_on {
            line_row = line_row.w_full().min_w(0.0);
        }
        if is_target {
            let target_key = format!("file-viewer-line-{line_no}");
            let anchor_key = format!(
                "file-viewer-target-{cid}-{view_path}-{line_no}-{jump_gen}"
            );
            // Keep the 0x0 mount anchor inside the gap-free gutter so it does not add a
            // flex gap before the line number, and keep horizontal scroll at column 0 when
            // Wrap is off so `scroll_center_in_instant` only scrolls vertically (X-223).
            gutter = gutter.child(el().key(anchor_key).size(0.0, 0.0).on_mount(
                move |_st: &mut DesktopState, tx: &mut Tx| {
                    tx.scroll_center_in_instant("file-viewer-scroll", target_key.clone());
                    if !wrap_on {
                        tx.scroll_to_x("file-viewer-scroll", 0.0);
                    }
                },
            ));
            line_row = line_row
                .fill(t.brand_soft)
                .border_sides([0.0, 0.0, 0.0, 2.0], t.brand);
        }
        line_row = line_row.child(gutter).child(line_text);
        code_col = code_col.child(line_row);
    }

    code_col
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
    let is_markdown = is_text && is_markdown_path(&view.path);
    let is_downloadable = is_downloadable_view(view);
    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
    let wrap_on = s.file_viewer_wrap.get(&cid).copied().unwrap_or(false);
    let target_line = s
        .app
        .rooms
        .get(&cid)
        .and_then(|r| {
            let matches_path = r
                .selected_file_path
                .as_deref()
                .is_none_or(|p| p == view.path || p == view.display);
            matches_path.then_some(r.selected_file_line).flatten()
        })
        .filter(|&l| l > 0);
    let preview_on = if is_markdown {
        s.file_viewer_preview
            .get(&cid)
            .filter(|(p, _)| p == &view.path)
            .map(|(_, on)| *on)
            .unwrap_or(target_line.is_none())
    } else {
        false
    };
    let jump_gen = s.file_viewer_jump_gen;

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
    let md_copied = preview_on
        .then(|| {
            s.code_copied
                .as_ref()
                .filter(|(_, until)| s.now_secs < *until)
                .map(|(id, _)| id.as_str())
        })
        .flatten();
    let md_expanded_len = if preview_on {
        s.code_expanded.len()
    } else {
        0
    };
    let viewer_ver = (
        (
            cid,
            view.path.as_str(),
            view.display.as_str(),
            view.kind.as_str(),
            view.size,
            view.truncated,
            view.text.as_ref().map(String::len),
            view.entries.as_ref().map(Vec::len),
        ),
        (
            wrap_on,
            preview_on,
            target_line,
            jump_gen,
            is_owner,
            md_copied,
            md_expanded_len,
            (img_state.0.as_deref(), img_state.1, img_state.2),
            s.theme_memo_key(),
        ),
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
        let path_for_dl = view.path.clone();
        let path_for_reveal = view.path.clone();
        let path_for_preview = view.path.clone();
        let download_name = suggested_download_name(display_path, &view.path);

        let mut viewer_header = row()
            .key("file-viewer-header")
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(6.0)
            .items_center()
            .fill(t.card)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(
                icons::svg(&icons::FILE, 13.5, t.muted)
                    .key("file-viewer-icon")
                    .a11y_hidden(),
            )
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

        if is_text && !preview_on {
            let wrap_visual = row()
                .key("file-viewer-wrap-toggle")
                .min_w(24.0)
                .min_h(24.0)
                .px(7.0)
                .py(2.5)
                .items_center()
                .justify_center()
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
                .help(if wrap_on {
                    "Disable soft line wrap"
                } else {
                    "Wrap long lines"
                })
                .child(
                    text("Wrap")
                        .font(k.ty.small_medium)
                        .color(if wrap_on { t.brand } else { t.text }),
                );
            let wrap_toggle = sheet_toggle(
                wrap_visual,
                "Wrap long lines",
                None,
                wrap_on,
                k,
                move |st: &mut DesktopState| {
                    let entry = st.file_viewer_wrap.entry(cid).or_insert(false);
                    *entry = !*entry;
                    st.bump_file_viewer_ui();
                },
            );
            viewer_header = viewer_header.child(wrap_toggle);
        }

        viewer_header = viewer_header.child(sheet_button(
            row()
                .key("file-viewer-close")
                .size(24.0, 24.0)
                .center()
                .radius(t.r_row)
                .hover_fill(k.c.hover)
                .help("Close file preview")
                .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden()),
            "Close file preview",
            false,
            k,
            move |st: &mut DesktopState| {
                if let Some(r) = st.app.rooms.get_mut(&cid) {
                    r.selected_file_view = None;
                    r.selected_file_line = None;
                }
            },
        ));

        let mut action_bar = row()
            .key("file-viewer-actions")
            .w_full()
            .px(10.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .flex_wrap()
            .fill(t.panel)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

        if is_markdown {
            let preview_visual = row()
                .key("file-viewer-preview-toggle")
                .min_w(24.0)
                .min_h(24.0)
                .px(8.5)
                .py(4.0)
                .gap(4.5)
                .items_center()
                .justify_center()
                .radius(t.r_control)
                .fill(if preview_on { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if preview_on {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair_strong
                    },
                )
                .hover_fill(if preview_on {
                    t.brand.alpha(0.22)
                } else {
                    t.card_raised
                })
                .help(if preview_on {
                    "Switch to raw Markdown source"
                } else {
                    "Preview rendered Markdown"
                })
                .child(
                    icons::svg(
                        if preview_on { &icons::FILE } else { &icons::EYE },
                        12.5,
                        if preview_on { t.brand } else { t.muted },
                    )
                    .a11y_hidden(),
                )
                .child(
                    text(if preview_on { "Source" } else { "Preview" })
                        .font(k.ty.small_medium)
                        .color(if preview_on { t.brand } else { t.text }),
                );
            action_bar = action_bar.child(sheet_toggle(
                preview_visual,
                if preview_on {
                    "Source (raw Markdown)"
                } else {
                    "Preview Markdown"
                },
                None,
                preview_on,
                k,
                move |st: &mut DesktopState| {
                    st.file_viewer_preview
                        .insert(cid, (path_for_preview.clone(), !preview_on));
                    st.bump_file_viewer_ui();
                },
            ));
        }

        if let Some(full_text) = view.text.as_ref().filter(|_| is_text) {
            let text_for_copy = full_text.clone();
            action_bar = action_bar.child(viewer_action_btn_tx(
                "file-viewer-copy",
                &icons::COPY,
                "Copy",
                "Copy file text",
                "Copy file text",
                k,
                t,
                move |st: &mut DesktopState, tx: &mut Tx| {
                    tx.copy(text_for_copy.clone());
                    st.app.push_notice("info", "Copied.");
                },
            ));
        }

        action_bar = action_bar.child(viewer_action_btn_tx(
            "file-viewer-copy-path",
            &icons::COPY,
            "Copy path",
            "Copy path",
            "Copy file path",
            k,
            t,
            move |st: &mut DesktopState, tx: &mut Tx| {
                tx.copy(path_for_copy.clone());
                st.app
                    .push_notice("info", format!("Copied path: {path_for_copy}"));
            },
        ));

        if is_downloadable {
            action_bar = action_bar.child(viewer_action_btn_tx(
                "file-viewer-download",
                &ICON_DOWNLOAD,
                "Download",
                "Download file",
                "Save a copy of this file",
                k,
                t,
                move |st: &mut DesktopState, tx: &mut Tx| {
                    let remote_path = path_for_dl.clone();
                    // SI-02: with no file chooser, save straight to Downloads.
                    if file_dialogs::chooser_available() == Some(false) {
                        save_to_downloads(st, cid, remote_path, &download_name);
                        return;
                    }
                    let fallback_name = download_name.clone();
                    let options = FileDialogOptions {
                        title: "Save file".into(),
                        directory: Some(default_downloads_dir()),
                        file_name: Some(download_name.clone()),
                        ..Default::default()
                    };
                    tx.save_file(options, move |st: &mut DesktopState, res, _| match res {
                        Ok(Some(dest)) => {
                            st.send_command(BackendCommand::DownloadSessionFile {
                                conv_id: cid,
                                path: remote_path,
                                dest,
                            });
                        }
                        Ok(None) => {}
                        Err(err) => {
                            let raw = err.to_string();
                            if file_dialogs::is_no_chooser_error(&raw) {
                                save_to_downloads(st, cid, remote_path, &fallback_name);
                                return;
                            }
                            st.app.push_notice(
                                "error",
                                file_dialogs::refusal_notice("Cannot open the save dialog", &raw),
                            );
                        }
                    });
                },
            ));
        }

        action_bar = action_bar.child(viewer_action_btn(
            "file-viewer-attach",
            &icons::CLIP,
            "Attach to composer",
            "Mention this file in the composer",
            k,
            t,
            move |st: &mut DesktopState| {
                insert_at_path_into_composer(st, &path_for_attach);
            },
        ));

        if is_owner {
            action_bar = action_bar.child(viewer_action_btn(
                "file-viewer-reveal",
                &icons::FOLDER,
                "Show in file manager",
                "Show in file manager",
                k,
                t,
                move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::RevealSessionPath {
                        conv_id: cid,
                        path: path_for_reveal.clone(),
                    });
                },
            ));
        }

        let allow_x_scroll = is_text && !preview_on && !wrap_on;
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
                let img_btn = sheet_button(
                    el().key(format!("file-img-preview-{decoded_key}"))
                        .w_full()
                        .h(260.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .clip_rounded(t.r_card)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit)
                        .help("Open in lightbox"),
                    format!("Open {display_path} in lightbox"),
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        st.lightbox_image_key = Some(lb_key.clone());
                        st.lightbox_title = title_for_lb.clone();
                        st.open_overlay(Overlay::ImageLightbox);
                    },
                );
                content_col = content_col
                    .child(img_btn)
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
                                .child(icons::svg(&icons::ALERT, 13.5, t.muted).a11y_hidden())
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
            if preview_on {
                let base_dir = view.path.rsplit_once('/').map(|(dir, _)| {
                    if dir.is_empty() {
                        "/".to_string()
                    } else {
                        format!("{dir}/")
                    }
                });
                let mut ctx = md_ctx(s, Some(cid), k);
                if let Some(base) = base_dir {
                    ctx = ctx.base(base);
                }
                let md_el = PocketMd::new(code, ctx)
                    .key(format!("file-viewer-md-{cid}"))
                    .selectable(true)
                    .build(k);
                content_col = content_col.child(md_el);
            } else {
                let (preview_code, preview_truncated, max_lines_used) =
                    truncate_preview_code_for_line(code, target_line);
                let highlights = Highlighter::builtin().highlight(lang, preview_code);
                let syn_theme = SyntaxTheme::from_kit(k);
                let code_el = render_source_lines(
                    cid,
                    &view.path,
                    preview_code,
                    &highlights,
                    &syn_theme,
                    wrap_on,
                    target_line,
                    jump_gen,
                    k,
                    t,
                );
                content_col = content_col.child(code_el);
                if preview_truncated {
                    content_col = content_col.child(
                        badge_pill(
                            &format!(
                                "File truncated at {max_lines_used} lines for instant preview"
                            ),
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
            }
        } else if let Some(entries) = view.entries.as_ref() {
            for entry in entries {
                let next_path = if view.path.is_empty() || view.path == "." {
                    entry.name.clone()
                } else {
                    format!("{}/{}", view.path.trim_end_matches('/'), entry.name)
                };
                let entry_key = format!("file-viewer-entry-{next_path}");
                let entry_label = if entry.dir {
                    format!("{}, folder", entry.name)
                } else {
                    entry.name.clone()
                };
                let entry_row = row()
                    .key(entry_key)
                    .w_full()
                    .min_h(24.0)
                    .px(7.0)
                    .py(4.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .child(
                        icons::svg(
                            if entry.dir {
                                &icons::FOLDER
                            } else {
                                &icons::FILE
                            },
                            13.5,
                            if entry.dir { t.link } else { t.muted },
                        )
                        .a11y_hidden(),
                    )
                    .child(
                        text(&entry.name)
                            .font(k.ty.mono)
                            .color(if entry.dir { t.link } else { t.body })
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    );
                content_col = content_col.child(sheet_button(
                    entry_row,
                    entry_label,
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        if let Some(r) = st.app.rooms.get_mut(&cid) {
                            r.selected_file_line = None;
                        }
                        st.dispatch(AppAction::ViewFile {
                            id: cid,
                            path: next_path.clone(),
                        });
                    },
                ));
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
    /// SEC-FIX-1 (finding 4): a `\\` is a separator too, so the name never carries a path.
    #[test]
    fn sec4_download_name_splits_on_both_separators() {
        assert_eq!(super::suggested_download_name("..\\..\\evil.exe", ""), "evil.exe");
        assert_eq!(super::suggested_download_name("C:\\x\\a.txt", ""), "a.txt");
        assert_eq!(super::suggested_download_name("dir/sub\\b.md", ""), "b.md");
        assert_eq!(super::suggested_download_name("dir\\..\\", "x/.."), "file");
    }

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

    #[test]
    fn b335b_p202_markdown_file_has_preview_switch() {
        let md = "# Release Notes\n\nA short paragraph with **bold** text.\n";
        let view = FileViewResponse {
            path: "/workspace/README.md".into(),
            display: "README.md".into(),
            kind: "text".into(),
            size: md.len() as u64,
            text: Some(md.into()),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(view, (1280.0, 800.0));

        assert!(
            has_key(&rt, "file-viewer-preview-toggle"),
            "Markdown file must show a Preview / Source switch"
        );
        assert!(
            rt.elements().iter().any(|e| {
                !e.exiting
                    && e.role == "heading"
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("Release Notes"))
            }),
            "Markdown Preview must render a heading element for `# Release Notes`"
        );

        // Switching to Source shows raw markdown syntax and hides the heading element.
        rt.click("file-viewer-preview-toggle");
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_text(&rt, "# Release Notes"),
            "Source view must show raw Markdown text `# Release Notes`"
        );
        assert!(
            !rt.elements().iter().any(|e| {
                !e.exiting
                    && e.role == "heading"
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("Release Notes"))
            }),
            "Source view must not render the Markdown heading element"
        );

        // Switching back to Preview restores the rendered heading element.
        rt.click("file-viewer-preview-toggle");
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            rt.elements().iter().any(|e| {
                !e.exiting
                    && e.role == "heading"
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("Release Notes"))
            }),
            "toggling back to Preview must render the heading element again"
        );

        // HTML files remain Source-only per B2-16e (X-141).
        let html_src = "<h1>Hello</h1>\n";
        let html_view = FileViewResponse {
            path: "/workspace/index.html".into(),
            display: "index.html".into(),
            kind: "text".into(),
            size: html_src.len() as u64,
            text: Some(html_src.into()),
            truncated: Some(false),
            entries: None,
        };
        let (rt_html, _rx2) = files_viewer_runtime(html_view, (1280.0, 800.0));
        assert!(
            !has_key(&rt_html, "file-viewer-preview-toggle"),
            "HTML files must stay Source-only (B2-16e X-141 decision)"
        );
        assert_no_horizontal_overflow(&rt, "", "B3-35b P-202 markdown preview at 1280x800");
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn b335b_p203_copy_puts_file_text_on_clipboard() {
        let code = "fn answer() -> u32 {\n    42\n}\n";
        let view = FileViewResponse {
            path: "/workspace/src/answer.rs".into(),
            display: "src/answer.rs".into(),
            kind: "text".into(),
            size: code.len() as u64,
            text: Some(code.into()),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        assert!(
            has_key(&rt, "file-viewer-copy"),
            "text file viewer must show a Copy button"
        );
        assert!(
            has_key(&rt, "file-viewer-copy-path"),
            "text file viewer must keep Copy path as a second item"
        );

        rt.click("file-viewer-copy");
        rt.frame(2.5);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some(code),
            "Copy must put the file's text on the clipboard, not its path"
        );

        rt.click("file-viewer-copy-path");
        rt.frame(3.0);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("/workspace/src/answer.rs"),
            "Copy path must still copy the file path"
        );
    }

    #[test]
    fn b335b_p204_download_requests_save_dialog() {
        let code = "hello download\n";
        let view = FileViewResponse {
            path: "/workspace/src/hello.txt".into(),
            display: "src/hello.txt".into(),
            kind: "text".into(),
            size: code.len() as u64,
            text: Some(code.into()),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, mut rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let cid = rt.state.app.active_session.expect("active session");
        assert!(
            has_key(&rt, "file-viewer-download"),
            "regular file viewer must show a Download button"
        );
        rt.click("file-viewer-download");
        rt.frame(2.5);
        let (kind, opts) = rt
            .file_dialog()
            .expect("clicking Download must open a Save file dialog");
        assert_eq!(kind, rune::FileDialogKind::Save);
        assert_eq!(opts.file_name.as_deref(), Some("hello.txt"));

        // Resolving the save dialog dispatches DownloadSessionFile to the worker.
        let dest = std::path::PathBuf::from("/tmp/b335b-saved-hello.txt");
        rt.resolve_file_dialog(Some(dest.clone()))
            .expect("resolve save dialog");
        rt.frame(3.0);
        let mut downloaded = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::DownloadSessionFile {
                conv_id,
                path,
                dest,
            } = cmd
            {
                downloaded.push((conv_id, path, dest));
            }
        }
        assert_eq!(
            downloaded,
            vec![(cid, "/workspace/src/hello.txt".to_string(), dest)],
            "resolving save dialog must dispatch DownloadSessionFile"
        );

        // Refusing the save dialog pushes a readable error notice.
        rt.state.app.notices.clear();
        rt.click("file-viewer-download");
        rt.frame(3.5);
        rt.refuse_file_dialog("portal unavailable");
        rt.frame(4.0);
        rt.frame(4.5);
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.level == "error" && n.message.contains("portal unavailable")),
            "refusing save dialog must push an error notice: {:?}",
            rt.state.app.notices
        );
    }

    #[test]
    fn b335b_p205_reveal_only_for_owner() {
        let view = FileViewResponse {
            path: "/workspace/src/lib.rs".into(),
            display: "src/lib.rs".into(),
            kind: "text".into(),
            size: 16,
            text: Some("pub fn ok() {}\n".into()),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, mut rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let cid = rt.state.app.active_session.expect("active session");

        // Owner sees "Show in file manager" and clicking dispatches RevealSessionPath.
        rt.update(|st, _| st.app.user.role = "owner".into());
        for step in 4..6 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_key(&rt, "file-viewer-reveal"),
            "owner must see the Show in file manager button"
        );
        rt.click("file-viewer-reveal");
        rt.frame(3.5);
        let mut revealed = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::RevealSessionPath { conv_id, path } = cmd {
                revealed.push((conv_id, path));
            }
        }
        assert_eq!(
            revealed,
            vec![(cid, "/workspace/src/lib.rs".to_string())],
            "clicking Show in file manager must dispatch RevealSessionPath"
        );

        // Non-owner does not see "Show in file manager".
        rt.update(|st, _| st.app.user.role = "member".into());
        for step in 8..10 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            !has_key(&rt, "file-viewer-reveal"),
            "non-owner must not see the Show in file manager button"
        );
    }

    #[test]
    fn b335b_x58_link_with_line_scrolls_to_line() {
        let mut lines = String::new();
        for n in 1..=120 {
            lines.push_str(&format!("let line_{n} = {n};\n"));
        }
        let view = FileViewResponse {
            path: "/workspace/src/long.rs".into(),
            display: "src/long.rs".into(),
            kind: "text".into(),
            size: lines.len() as u64,
            text: Some(lines),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let cid = rt.state.app.active_session.expect("active session");

        // Open with line 90 (as a `src/long.rs:90` link does).
        rt.update(|st, _| {
            st.open_file_in_viewer(cid, "src/long.rs", Some(90));
        });
        for step in 4..10 {
            rt.frame(step as f64 * 0.5);
        }

        let scroll_rect = rect_of(&rt, "file-viewer-scroll");
        let line_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("file-viewer-line-90"))
            .expect("line 90 must have a keyed row element");
        let line_mid_y = line_el.rect[1] + line_el.rect[3] * 0.5;
        assert!(
            line_mid_y >= scroll_rect[1] && line_mid_y <= scroll_rect[1] + scroll_rect[3],
            "line 90 ({:?}) must be scrolled into file-viewer-scroll viewport ({scroll_rect:?})",
            line_el.rect
        );
        // Line 90 must be visually marked differently from an unmarked line.
        let other_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("file-viewer-line-89"))
            .expect("line 89 row element");
        assert_ne!(
            line_el.effective_fill.unwrap_or(line_el.fill),
            other_el.effective_fill.unwrap_or(other_el.fill),
            "target line 90 must have a distinct highlight fill"
        );

        // Opening a Markdown file with a line link opens in Source mode at that line.
        let mut md_lines = String::from("# Heading\n");
        for n in 2..=60 {
            md_lines.push_str(&format!("Paragraph line {n}\n"));
        }
        rt.update(|st, _| {
            st.open_file_in_viewer(cid, "README.md", Some(45));
            if let Some(room) = st.app.rooms.get_mut(&cid) {
                room.selected_file_view = Some(FileViewResponse {
                    path: "/workspace/README.md".into(),
                    display: "README.md".into(),
                    kind: "text".into(),
                    size: md_lines.len() as u64,
                    text: Some(md_lines.clone()),
                    truncated: Some(false),
                    entries: None,
                });
            }
        });
        for step in 10..16 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_key(&rt, "file-viewer-line-45"),
            "opening README.md:45 must open in Source mode and render line 45"
        );
    }

    #[test]
    fn b335b_x157_svg_lightbox_shows_viewbox_size() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 120" width="240" height="120"><rect width="240" height="120" fill="#1e293b"/><text x="20" y="66" fill="#f8fafc" font-family="sans-serif" font-size="18">Diagram</text></svg>"##;
        let (tx, _rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        let key = "svg:test-240x120".to_string();
        st.preview_svg(key.clone(), svg);
        st.lightbox_image_key = Some(key.clone());
        st.lightbox_title = "SVG Preview".into();
        st.open_overlay(crate::app_state::Overlay::ImageLightbox);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut polls = 0;
        while !rt.state.svg_raster_drawn(&key) {
            polls += 1;
            assert!(polls < 2000, "SVG text job must finish");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.update(|st, _| {
                st.finish_svg_rasters();
            });
        }
        if let Some(img) = rt.state.decoded_images.get(&key) {
            let _ = img.wait();
        }
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(
            has_text(&rt, "240 x 120 px"),
            "SVG lightbox header must show the viewBox size `240 x 120 px`, not the 2x raster size"
        );
        assert!(
            !has_text(&rt, "480 x 240 px"),
            "SVG lightbox header must not show the 2x raster size `480 x 240 px`"
        );

        // ViewBox-only SVG (no width/height attributes) also reports viewBox dimensions.
        let vb_only = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180"><rect width="320" height="180" fill="#0f172a"/></svg>"##;
        let vb_key = "svg:test-vb-only".to_string();
        rt.update(|st, _| {
            st.preview_svg(vb_key.clone(), vb_only);
            st.lightbox_image_key = Some(vb_key.clone());
        });
        let mut polls = 0;
        while !rt.state.svg_raster_drawn(&vb_key) {
            polls += 1;
            assert!(polls < 2000, "viewBox-only SVG text job must finish");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.update(|st, _| {
                st.finish_svg_rasters();
            });
        }
        if let Some(img) = rt.state.decoded_images.get(&vb_key) {
            let _ = img.wait();
        }
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_text(&rt, "320 x 180 px"),
            "viewBox-only SVG lightbox header must show `320 x 180 px`"
        );

        // Raster PNG continues to report its pixel dimensions.
        let png_key = "file:101:tiny.png".to_string();
        rt.update(|st, _| {
            st.cache_image_bytes(png_key.clone(), PNG_1X1.to_vec());
            st.lightbox_image_key = Some(png_key.clone());
        });
        if let Some(img) = rt.state.decoded_images.get(&png_key) {
            let _ = img.wait();
        }
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_text(&rt, "1 x 1 px"),
            "raster PNG lightbox header must show `1 x 1 px`"
        );
    }

    fn wide_lines_view() -> FileViewResponse {
        let mut lines = String::new();
        for n in 1..=100 {
            lines.push_str(&format!(
                "export const line_{n} = \"Line {n} marker for X-223 line jump check with wide horizontal content\";\n"
            ));
        }
        FileViewResponse {
            path: "/workspace/src/long-lines.ts".into(),
            display: "src/long-lines.ts".into(),
            kind: "text".into(),
            size: lines.len() as u64,
            text: Some(lines),
            truncated: Some(false),
            entries: None,
        }
    }

    fn descendant_text_rect(
        rt: &Runtime<DesktopState>,
        ancestor_key: &str,
        predicate: impl Fn(&str) -> bool,
    ) -> [f32; 4] {
        let all = rt.elements();
        let anc_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(ancestor_key))
            .unwrap_or_else(|| panic!("missing ancestor element `{ancestor_key}`"));
        let is_desc = |idx: usize| {
            let mut cur = all[idx].parent;
            while let Some(p) = cur {
                if p == anc_idx {
                    return true;
                }
                cur = all[p].parent;
            }
            false
        };
        all.iter()
            .enumerate()
            .find(|(idx, e)| {
                !e.exiting
                    && is_desc(*idx)
                    && e.text.as_deref().is_some_and(&predicate)
            })
            .unwrap_or_else(|| panic!("missing matching text descendant under `{ancestor_key}`"))
            .1
            .rect
    }

    #[test]
    fn t98_x223_line_jump_keeps_gutter_visible() {
        let (mut rt, _rx) = files_viewer_runtime(wide_lines_view(), (1280.0, 800.0));
        let cid = rt.state.app.active_session.expect("active session");

        // Jump to line 42 in a file with 100 wide lines (Wrap off by default).
        rt.update(|st, _| {
            st.open_file_in_viewer(cid, "src/long-lines.ts", Some(42));
        });
        for step in 4..10 {
            rt.frame(step as f64 * 0.5);
        }

        let scroll_rect = rect_of(&rt, "file-viewer-scroll");
        let line_rect = rect_of(&rt, "file-viewer-line-42");
        let gutter_rect = descendant_text_rect(&rt, "file-viewer-line-42", |t| t == "42");
        let code_rect =
            descendant_text_rect(&rt, "file-viewer-line-42", |t| t.starts_with("export const line_42"));
        let prev_code_rect =
            descendant_text_rect(&rt, "file-viewer-line-41", |t| t.starts_with("export const line_41"));

        assert!(
            scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "unwrapped wide file must keep horizontal scrolling enabled"
        );
        assert!(
            line_rect[2] > scroll_rect[2],
            "wide line 42 ({line_rect:?}) must exceed scroll viewport width ({scroll_rect:?}) so the test exercises X-223"
        );
        let line_mid_y = line_rect[1] + line_rect[3] * 0.5;
        assert!(
            line_mid_y >= scroll_rect[1] && line_mid_y <= scroll_rect[1] + scroll_rect[3],
            "line 42 ({line_rect:?}) must be scrolled vertically into file-viewer-scroll ({scroll_rect:?})"
        );
        assert!(
            line_rect[0] >= scroll_rect[0] && line_rect[0] <= scroll_rect[0] + 20.0,
            "line 42 ({line_rect:?}) must start at the left of file-viewer-scroll ({scroll_rect:?}), not scrolled right"
        );
        assert!(
            gutter_rect[0] >= scroll_rect[0]
                && gutter_rect[0] + gutter_rect[2] <= scroll_rect[0] + scroll_rect[2],
            "line 42 gutter ({gutter_rect:?}) must stay inside file-viewer-scroll ({scroll_rect:?})"
        );
        assert!(
            code_rect[0] >= scroll_rect[0],
            "column 1 of line 42 ({code_rect:?}) must stay inside file-viewer-scroll ({scroll_rect:?})"
        );
        assert!(
            (code_rect[0] - prev_code_rect[0]).abs() <= 2.5,
            "target line 42 code start ({code_rect:?}) must stay aligned with line 41 ({prev_code_rect:?})"
        );

        // Jumping after scrolling horizontally keeps the new target line's gutter and column 1 in view.
        rt.update(|_, tx| tx.scroll_to_instant("file-viewer-scroll", 200.0, 0.0));
        for step in 10..12 {
            rt.frame(step as f64 * 0.5);
        }
        rt.update(|st, _| {
            st.open_file_in_viewer(cid, "src/long-lines.ts", Some(70));
        });
        for step in 12..18 {
            rt.frame(step as f64 * 0.5);
        }

        let line70_rect = rect_of(&rt, "file-viewer-line-70");
        let gutter70_rect = descendant_text_rect(&rt, "file-viewer-line-70", |t| t == "70");
        let line70_mid_y = line70_rect[1] + line70_rect[3] * 0.5;
        assert!(
            line70_mid_y >= scroll_rect[1] && line70_mid_y <= scroll_rect[1] + scroll_rect[3],
            "line 70 ({line70_rect:?}) must be scrolled vertically into file-viewer-scroll ({scroll_rect:?})"
        );
        assert!(
            line70_rect[0] >= scroll_rect[0] && line70_rect[0] <= scroll_rect[0] + 20.0,
            "line 70 ({line70_rect:?}) must start at the left of file-viewer-scroll ({scroll_rect:?})"
        );
        assert!(
            gutter70_rect[0] >= scroll_rect[0],
            "line 70 gutter ({gutter70_rect:?}) must stay inside file-viewer-scroll ({scroll_rect:?})"
        );
        assert_no_horizontal_overflow(&rt, "", "T-98 X-223 unwrapped line jump at 1280x800");
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn t98_x223_line_jump_with_wrap_on_unchanged() {
        let (mut rt, _rx) = files_viewer_runtime(wide_lines_view(), (1280.0, 800.0));
        let cid = rt.state.app.active_session.expect("active session");

        // Turn Wrap on before jumping to line 42.
        rt.click("file-viewer-wrap-toggle");
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            !scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "Wrap on must disable horizontal scrolling"
        );

        rt.update(|st, _| {
            st.open_file_in_viewer(cid, "src/long-lines.ts", Some(42));
        });
        for step in 8..14 {
            rt.frame(step as f64 * 0.5);
        }

        let scroll_rect = rect_of(&rt, "file-viewer-scroll");
        let line_rect = rect_of(&rt, "file-viewer-line-42");
        let gutter_rect = descendant_text_rect(&rt, "file-viewer-line-42", |t| t == "42");
        let line_mid_y = line_rect[1] + line_rect[3] * 0.5;
        assert!(
            !scroll_axes_of(&rt, "file-viewer-scroll")[0],
            "jumping with Wrap on must keep horizontal scrolling disabled"
        );
        assert!(
            line_mid_y >= scroll_rect[1] && line_mid_y <= scroll_rect[1] + scroll_rect[3],
            "wrapped line 42 ({line_rect:?}) must be scrolled vertically into file-viewer-scroll ({scroll_rect:?})"
        );
        assert!(
            line_rect[0] >= scroll_rect[0]
                && line_rect[0] + line_rect[2] <= scroll_rect[0] + scroll_rect[2] + 1.0,
            "wrapped line 42 ({line_rect:?}) must fit inside file-viewer-scroll ({scroll_rect:?})"
        );
        assert!(
            gutter_rect[0] >= scroll_rect[0],
            "wrapped line 42 gutter ({gutter_rect:?}) must stay inside file-viewer-scroll ({scroll_rect:?})"
        );
        assert_no_horizontal_overflow(&rt, "", "T-98 X-223 wrapped line jump at 1280x800");
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    fn a11y8_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y8_has_kit_focus_ring(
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
                    && a11y8_color_close(*color, ring_color)
            )
        })
    }

    fn a11y8_tab_to(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        ring_color: rune::Color,
    ) -> usize {
        let mut seen = Vec::new();
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if let Some(k) = rt.presented_focus_key().map(str::to_string) {
                if k == target_key {
                    *clock += 0.05;
                    assert!(
                        a11y8_has_kit_focus_ring(rt, *clock, ring_color),
                        "A11Y-8: focused `{target_key}` must paint the kit focus ring"
                    );
                    eprintln!("A11Y-8 tab_to `{target_key}` reached in {step} presses");
                    return step;
                }
                seen.push(k);
            }
        }
        panic!(
            "A11Y-8: Tab did not reach `{target_key}` within 400 presses; visited {} keys: {:?}",
            seen.len(),
            seen
        );
    }

    #[inline(never)]
    fn a11y8_check_text_file_viewer() {
        let counts = crate::ui::a11y_budget_tests::measure_prefixes(
            crate::ui::a11y_budget_tests::View::InspectorFiles,
            (1280.0, 800.0),
            &["file-viewer-"],
        );
        assert_eq!(
            counts,
            crate::ui::a11y_budget_tests::Counts::default(),
            "A11Y-8: InspectorFiles must have zero file-viewer-* a11y issues"
        );

        let view = FileViewResponse {
            path: "/workspace/src/main.rs".into(),
            display: "src/main.rs".into(),
            kind: "text".into(),
            size: 24,
            text: Some("fn main() { println!(); }\n".into()),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(view, (1280.0, 800.0));
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&rt.state)
            .c
            .border_focus;

        let audit_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("file-viewer-")))
            .collect();
        assert!(
            audit_issues.is_empty(),
            "A11Y-8: file-viewer-* must have zero a11y_audit issues, got {audit_issues:#?}"
        );

        let all = rt.elements();
        for key in [
            "file-viewer-wrap-toggle",
            "file-viewer-close",
            "file-viewer-copy",
            "file-viewer-copy-path",
            "file-viewer-download",
            "file-viewer-attach",
            "file-viewer-reveal",
        ] {
            let el = all
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("A11Y-8: missing `{key}`"));
            assert_eq!(el.role, "button", "A11Y-8: `{key}` must have role button");
            assert!(el.focusable, "A11Y-8: `{key}` must be a Tab stop");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "A11Y-8: `{key}` must be >= 24x24 pt, got {:.1}x{:.1}",
                el.target[2],
                el.target[3]
            );
        }

        // Keyboard activate Wrap toggle with Space and Close with Return.
        let mut clock = 3.0;
        let cid = rt.state.app.active_session.expect("active session");
        a11y8_tab_to(&mut rt, "file-viewer-wrap-toggle", &mut clock, ring_color);
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.file_viewer_wrap.get(&cid).copied(),
            Some(true),
            "A11Y-8: Space on file-viewer-wrap-toggle must enable wrap"
        );

        a11y8_tab_to(&mut rt, "file-viewer-close", &mut clock, ring_color);
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            rt.state
                .app
                .rooms
                .get(&cid)
                .and_then(|r| r.selected_file_view.as_ref())
                .is_none(),
            "A11Y-8: Return on file-viewer-close must close the file preview"
        );
    }

    #[inline(never)]
    fn a11y8_check_markdown_image_and_dir_viewer() {
        // Markdown Preview/Source toggle: >= 24pt and label-in-name match in both states.
        let md_view = FileViewResponse {
            path: "/workspace/README.md".into(),
            display: "README.md".into(),
            kind: "text".into(),
            size: 16,
            text: Some("# Hello\n\nWorld\n".into()),
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(md_view, (1280.0, 800.0));
        let md_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("file-viewer-preview-toggle"))
            .collect();
        assert!(
            md_issues.is_empty(),
            "A11Y-8: Markdown preview toggle must have zero a11y issues in preview mode, got {md_issues:#?}"
        );
        rt.click("file-viewer-preview-toggle");
        rt.frame(2.5);
        let md_issues_src: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("file-viewer-preview-toggle"))
            .collect();
        assert!(
            md_issues_src.is_empty(),
            "A11Y-8: Markdown preview toggle must have zero a11y issues in source mode, got {md_issues_src:#?}"
        );

        // Directory listing entries in the file viewer are 24pt keyboard buttons.
        let dir_view = FileViewResponse {
            path: "/workspace/src".into(),
            display: "src".into(),
            kind: "folder".into(),
            size: 0,
            text: None,
            truncated: None,
            entries: Some(vec![pp_protocol::types::FolderEntry {
                name: "lib.rs".into(),
                dir: false,
            }]),
        };
        let (rt_dir, _rx_dir) = files_viewer_runtime(dir_view, (1280.0, 800.0));
        let entry_el = rt_dir
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("file-viewer-entry-/workspace/src/lib.rs"))
            .expect("A11Y-8: expected file-viewer-entry-* element");
        assert_eq!(entry_el.role, "button");
        assert!(entry_el.focusable, "A11Y-8: file-viewer-entry-* must be a Tab stop");
        assert!(
            entry_el.target[2] >= 24.0 && entry_el.target[3] >= 24.0,
            "A11Y-8: file-viewer-entry-* must be >= 24x24 pt"
        );
    }

    #[inline(never)]
    fn a11y8_check_image_preview_viewer() {
        let img_view = FileViewResponse {
            path: "/workspace/assets/logo.png".into(),
            display: "assets/logo.png".into(),
            kind: "image".into(),
            size: PNG_1X1.len() as u64,
            text: None,
            truncated: Some(false),
            entries: None,
        };
        let (mut rt, _rx) = files_viewer_runtime(img_view, (1280.0, 800.0));
        let cid = rt.state.app.active_session.expect("active session");
        let img_key = format!("file:{cid}:/workspace/assets/logo.png");
        rt.update(|st, _| {
            st.cache_image_bytes(img_key.clone(), PNG_1X1.to_vec());
            st.bump_file_viewer_ui();
        });
        if let Some(img) = rt.state.decoded_images.get(&img_key) {
            let _ = img.wait();
        }
        for step in 4..7 {
            rt.frame(step as f64 * 0.5);
        }
        let preview_key = format!("file-img-preview-{img_key}");
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(preview_key.as_str()))
            .unwrap_or_else(|| panic!("A11Y-8: missing `{preview_key}`"));
        assert_eq!(el.role, "button", "A11Y-8: `{preview_key}` must expose role button");
        assert!(el.focusable, "A11Y-8: `{preview_key}` must be a Tab stop");
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            !name.is_empty(),
            "A11Y-8: `{preview_key}` must have an accessible name"
        );
    }

    #[test]
    fn a11y8_file_viewer_icon_named_or_hidden() {
        a11y8_check_text_file_viewer();
        a11y8_check_markdown_image_and_dir_viewer();
        a11y8_check_image_preview_viewer();
    }
}

