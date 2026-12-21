use pp_protocol::types::ConversationId;
use rune::{El, SurfaceFit, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

use super::super::util::folder_basename;

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Separator the server appends between a user's written text and the attached-files list
/// (`web/ui.js` `ATTACHMENTS_HEADING`).
pub(crate) const ATTACHMENTS_HEADING: &str = "\n\nAttached files (saved on the server):\n";
const ATTACHMENTS_HEADING_BARE: &str = "Attached files (saved on the server):\n";
const LINKED_SESSION_END: &str = "\n</linked-session-message>";

/// Attached MIME types the server can pass to a vision-capable model (`web/ui.js` `MODEL_IMAGE_TYPES`).
const MODEL_IMAGE_MIMES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/heic",
    "image/heif",
    "image/heic-sequence",
];
/// Photos browsers/desktop decoders do not show directly: the server stores a converted JPEG on the entry.
const HEIC_MIMES: &[&str] = &["image/heic", "image/heif", "image/heic-sequence"];
const MAX_MODEL_IMAGE: u64 = 5 * 1024 * 1024;
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "heic", "heif"];

/// One parsed line from the server's `Attached files (saved on the server):` block
/// (`web/transcript-messages.js` `parseAttachments`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedAttachment {
    pub path: Option<String>,
    pub name: String,
    pub mime: String,
    pub size: Option<u64>,
    pub noted: bool,
}

/// Where an attached picture thumbnail loads from (`web/ui.js` `attachedPictureSrc`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AttachedPictureSource {
    File(String),
    Entry(usize),
}

/// Splits a user prompt into `(written_text, attachments_block)` (`web/ui.js` `splitAttachments`).
///
/// Only the last heading counts, and never one inside a `</linked-session-message>` fence.
/// Pre-0.14.0 messages of files alone begin directly with `"Attached files (saved on the server):\n"`.
pub(crate) fn split_attachments(text: &str) -> (&str, Option<&str>) {
    let fence_end = text.rfind(LINKED_SESSION_END);

    if let Some(at) = text.rfind(ATTACHMENTS_HEADING) {
        if fence_end.is_some_and(|fence| at < fence) {
            return (text, None);
        }
        return (&text[..at], Some(&text[at + ATTACHMENTS_HEADING.len()..]));
    }

    if let Some(rest) = text.strip_prefix(ATTACHMENTS_HEADING_BARE) {
        if fence_end.is_some() {
            return (text, None);
        }
        return ("", Some(rest));
    }

    (text, None)
}

/// Parses one line matching `web/transcript-messages.js` `ATTACHED`:
/// `/^- (.*) \(([^,]*), ([^,]*), (\d+) bytes\)( \[Image: .*)?$/`.
fn parse_attachment_line(line: &str) -> ParsedAttachment {
    if let Some(rest) = line.strip_prefix("- ") {
        // Greedy `(.*)` for path means the rightmost valid ` (name, mime, N bytes)` wins.
        for (open_idx, _) in rest.rmatch_indices(" (") {
            let path = &rest[..open_idx];
            let after_open = &rest[open_idx + 2..];
            let Some((name, after_name)) = after_open.split_once(", ") else {
                continue;
            };
            if name.contains(',') {
                continue;
            }
            let Some((mime, after_mime)) = after_name.split_once(", ") else {
                continue;
            };
            if mime.contains(',') {
                continue;
            }
            let digits_len = after_mime
                .bytes()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if digits_len == 0 {
                continue;
            }
            let Some(tail) = after_mime[digits_len..].strip_prefix(" bytes)") else {
                continue;
            };
            if !tail.is_empty() && !tail.starts_with(" [Image: ") {
                continue;
            }
            let Ok(size) = after_mime[..digits_len].parse::<u64>() else {
                continue;
            };
            return ParsedAttachment {
                path: Some(path.to_string()),
                name: name.to_string(),
                mime: mime.to_string(),
                size: Some(size),
                noted: !tail.is_empty(),
            };
        }
    }

    ParsedAttachment {
        path: None,
        name: line.strip_prefix("- ").unwrap_or(line).to_string(),
        mime: String::new(),
        size: None,
        noted: false,
    }
}

/// Parses the server's attachment block into structured rows (`web/transcript-messages.js` `parseAttachments`).
pub(crate) fn parse_attachments(block: &str) -> Vec<ParsedAttachment> {
    block
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(parse_attachment_line)
        .collect()
}

fn is_heic_mime(mime: &str) -> bool {
    HEIC_MIMES.iter().any(|m| m.eq_ignore_ascii_case(mime))
}

fn is_model_image_mime(mime: &str) -> bool {
    MODEL_IMAGE_MIMES
        .iter()
        .any(|m| m.eq_ignore_ascii_case(mime))
}

/// Mirrors `web/ui.js` `MENTIONED_IMAGE`:
/// `/(?:^|[\s([{])@(?:"[^"\n]*|[^\s"]*)\.(?:png|jpe?g|gif|webp|heic|heif)\b/i`.
fn has_mentioned_image(text: &str) -> bool {
    for (idx, _) in text.match_indices('@') {
        if idx > 0 {
            let prev = text[..idx].chars().next_back().unwrap_or(' ');
            if !(prev.is_whitespace() || matches!(prev, '(' | '[' | '{')) {
                continue;
            }
        }
        let after = &text[idx + 1..];
        let token = if let Some(quoted) = after.strip_prefix('"') {
            let end = quoted.find(['"', '\n']).unwrap_or(quoted.len());
            &quoted[..end]
        } else {
            let end = after
                .find(|c: char| c.is_whitespace() || c == '"')
                .unwrap_or(after.len());
            &after[..end]
        };
        let lower = token.to_ascii_lowercase();
        for ext in IMAGE_EXTS {
            let needle = format!(".{ext}");
            if let Some(pos) = lower.find(&needle) {
                let after_ext = &lower[pos + needle.len()..];
                let boundary = after_ext
                    .chars()
                    .next()
                    .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
                if boundary {
                    return true;
                }
            }
        }
    }
    false
}

/// Resolves whether `file` renders as a thumbnail (and from where) or as a file chip
/// (`web/ui.js` `attachedPictureSrc`).
fn attached_picture_source(
    file_idx: usize,
    files: &[ParsedAttachment],
    full_text: &str,
    images_count: u32,
) -> Option<AttachedPictureSource> {
    let file = files.get(file_idx)?;
    let path = file.path.as_deref().filter(|p| !p.is_empty())?;
    if !file.mime.starts_with("image/") {
        return None;
    }

    if !is_heic_mime(&file.mime) {
        return Some(AttachedPictureSource::File(path.to_string()));
    }

    let sent_indices: Vec<usize> = files
        .iter()
        .enumerate()
        .filter_map(|(i, each)| {
            (is_model_image_mime(&each.mime)
                && each.size.is_some_and(|sz| sz <= MAX_MODEL_IMAGE))
            .then_some(i)
        })
        .collect();
    if !file.noted
        || has_mentioned_image(full_text)
        || (images_count as usize) != sent_indices.len()
    {
        return None;
    }
    let pos = sent_indices.iter().position(|&i| i == file_idx)?;
    Some(AttachedPictureSource::Entry(pos))
}

fn display_attachment_name(att: &ParsedAttachment) -> String {
    let trimmed = att.name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if let Some(ref p) = att.path {
        let base = folder_basename(p);
        if !base.is_empty() {
            return base.to_string();
        }
    }
    "attachment".to_string()
}

/// Splits parsed attachments into `(pictures, other_files)` matching `web/transcript-messages.js`
/// `MessageExtras`.
pub(crate) fn classify_attachments<'a>(
    files: &'a [ParsedAttachment],
    full_text: &str,
    images_count: u32,
) -> (Vec<(AttachedPictureSource, String)>, Vec<&'a ParsedAttachment>) {
    let mut pictures = Vec::new();
    let mut others = Vec::new();

    for (idx, file) in files.iter().enumerate() {
        if let Some(src) = attached_picture_source(idx, files, full_text, images_count) {
            pictures.push((src, display_attachment_name(file)));
        } else {
            others.push(file);
        }
    }

    (pictures, others)
}

/// Extracts `(path, name)` pairs for file-backed image attachments in `body` (used by transcript
/// entry memo keys).
pub(crate) fn parse_attached_image_lines(body: &str) -> Vec<(String, String)> {
    let Some(block) = split_attachments(body).1 else {
        return Vec::new();
    };
    parse_attachments(block)
        .into_iter()
        .filter_map(|att| {
            let path = att.path.as_deref().filter(|p| !p.is_empty())?.to_string();
            if !att.mime.starts_with("image/") || is_heic_mime(&att.mime) {
                return None;
            }
            let name = display_attachment_name(&att);
            Some((path, name))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_entry_images(
    s: &DesktopState,
    conv_id: ConversationId,
    entry_id: u64,
    images_count: u32,
    body_for_attached: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let (_, attachments_block) = split_attachments(body_for_attached);
    let parsed = attachments_block.map(parse_attachments).unwrap_or_default();

    let (pictures, others): (Vec<(AttachedPictureSource, String)>, Vec<&ParsedAttachment>) =
        if attachments_block.is_some() {
            classify_attachments(&parsed, body_for_attached, images_count)
        } else if images_count > 0 {
            let pics = (0..(images_count as usize))
                .map(|idx| (AttachedPictureSource::Entry(idx), format!("Image #{}", idx + 1)))
                .collect();
            (pics, Vec::new())
        } else {
            (Vec::new(), Vec::new())
        };

    if pictures.is_empty() && others.is_empty() {
        return None;
    }

    let thumbs_el = if !pictures.is_empty() {
        let mut strip = row()
            .key(format!("{pane_key}-eimgs-{entry_id}"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(8.0)
            .flex_wrap();

        for (idx, (src, label)) in pictures.into_iter().enumerate() {
            let key = match &src {
                AttachedPictureSource::Entry(img_idx) => {
                    format!("entry:{conv_id}:{entry_id}:{img_idx}")
                }
                AttachedPictureSource::File(path) => format!("file:{conv_id}:{path}"),
            };

            let image = s.decoded_images.get(&key);
            let failure = match image {
                Some(img) if img.error().is_some() => Some("Couldn't display image"),
                None if s.image_fetch_failed.contains(&key) => Some("Couldn't load image"),
                _ => None,
            };
            if let Some(img) = image.filter(|_| failure.is_none()) {
                let key_press = key.clone();
                let title_press = match &src {
                    AttachedPictureSource::Entry(_) if attachments_block.is_none() => {
                        format!("Entry #{entry_id} · {label}")
                    }
                    _ => label.clone(),
                };
                let btn_label = format!("Open {label}");
                strip = strip.child(sheet_button(
                    el().key(format!("{pane_key}-eimg-{entry_id}-{idx}"))
                        .help(btn_label.clone())
                        .w(180.0)
                        .h(120.0)
                        .radius(t.r_card)
                        .clip_rounded(t.r_card)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit),
                    btn_label,
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        st.lightbox_image_key = Some(key_press.clone());
                        st.lightbox_title = title_press.clone();
                        st.open_overlay(Overlay::ImageLightbox);
                    },
                ));
            } else if failure.is_some()
                || (s.decoded_images.was_evicted(&key) && !s.image_requests_inflight.contains(&key))
            {
                let (suffix, action) = if failure.is_some() {
                    ("err", format!("Retry {label}"))
                } else {
                    ("reload", format!("Load {label}"))
                };
                let mut tile = col()
                    .key(format!("{pane_key}-eimg-{suffix}-{entry_id}-{idx}"))
                    .w(180.0)
                    .h(120.0)
                    .px(10.0)
                    .gap(5.0)
                    .center()
                    .radius(t.r_card)
                    .fill(t.well)
                    .hover_fill(k.c.hover);
                if let Some(reason) = failure {
                    tile = tile
                        .border(1.0, t.hair)
                        .child(icons::svg(&icons::ALERT, 12.5, t.muted).a11y_hidden())
                        .child(text(reason).font(k.ty.small).color(t.muted));
                }
                strip = strip.child(sheet_button(
                    tile.child(
                        text(action.clone())
                            .font(k.ty.small)
                            .color(t.text)
                            .max_w(160.0)
                            .truncate(),
                    ),
                    action,
                    false,
                    k,
                    move |st: &mut DesktopState| match &src {
                        AttachedPictureSource::Entry(idx) => {
                            st.ensure_entry_image(conv_id, entry_id, *idx)
                        }
                        AttachedPictureSource::File(path) => st.ensure_file_image(conv_id, path),
                    },
                ));
            } else {
                match &src {
                    AttachedPictureSource::Entry(img_idx) => {
                        s.request_entry_image(conv_id, entry_id, *img_idx);
                    }
                    AttachedPictureSource::File(path) => {
                        s.request_file_image(conv_id, path);
                    }
                }
                strip = strip.child(
                    row()
                        .key(format!("{pane_key}-eimg-ph-{entry_id}-{idx}"))
                        .w(180.0)
                        .h(120.0)
                        .px(10.0)
                        .center()
                        .gap(6.0)
                        .radius(t.r_card)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(icons::svg(&icons::EYE, 13.0, t.faint).a11y_hidden())
                        .child(
                            text(format!("Loading {label}…"))
                                .font(k.ty.small)
                                .color(t.faint)
                                .fluid()
                                .truncate(),
                        ),
                );
            }
        }

        Some(strip)
    } else {
        None
    };

    let others_el = if !others.is_empty() {
        let mut strip = row()
            .key(format!("{pane_key}-eatt-{entry_id}"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(6.0)
            .flex_wrap();

        for (idx, att) in others.into_iter().enumerate() {
            let name = display_attachment_name(att);
            let mut chip = row()
                .key(format!("{pane_key}-eatt-{entry_id}-{idx}"))
                .fluid()
                .items_center()
                .gap(5.0)
                .px(8.0)
                .py(3.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::CLIP, 11.5, t.muted).a11y_hidden())
                .child(
                    text(name)
                        .font(k.ty.small)
                        .color(t.text)
                        .fluid()
                        .truncate(),
                );
            if let Some(bytes) = att.size {
                chip = chip.child(
                    text(format_bytes(bytes))
                        .font(k.ty.small)
                        .color(t.faint),
                );
            }
            if let Some(ref p) = att.path
                && !p.is_empty()
            {
                chip = chip.help(p.clone());
            }
            strip = strip.child(chip);
        }

        Some(strip)
    } else {
        None
    };

    match (thumbs_el, others_el) {
        (Some(thumbs), Some(chips)) => Some(
            col()
                .key(format!("{pane_key}-eextras-{entry_id}"))
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(thumbs)
                .child(chips),
        ),
        (Some(thumbs), None) => Some(thumbs),
        (None, Some(chips)) => Some(chips),
        (None, None) => None,
    }
}

pub(crate) fn build_attachment_strip(
    images: u32,
    files: Option<&[Value]>,
    pane_key: &str,
    entry_id: u64,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let _ = images;

    let file_items: Vec<(String, Option<String>)> = files
        .unwrap_or(&[])
        .iter()
        .filter_map(|v| {
            let full_path = v
                .get("path")
                .and_then(Value::as_str)
                .or_else(|| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let display_name = v
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| folder_basename(s).to_string())
                .or_else(|| full_path.as_deref().map(|p| folder_basename(p).to_string()))?;
            Some((display_name, full_path))
        })
        .collect();

    if file_items.is_empty() {
        return None;
    }

    let mut strip = row()
        .key(format!("{pane_key}-user-{entry_id}-att"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .flex_wrap();

    for (idx, (fname, full_path)) in file_items.into_iter().enumerate() {
        let chip_body = row()
            .key(format!("{pane_key}-user-{entry_id}-file-{idx}"))
            .fluid()
            .min_h(24.0)
            .min_w(24.0)
            .items_center()
            .gap(4.0)
            .px(7.0)
            .py(2.0)
            .radius(t.r_pill)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::FILE, 11.5, t.muted).a11y_hidden())
            .child(
                text(fname.as_str())
                    .font(k.ty.small)
                    .color(t.muted)
                    .fluid()
                    .truncate(),
            );

        let chip = if let Some(open_path) = full_path {
            let file_label = format!("{fname}, open file");
            sheet_button(
                chip_body
                    .hover_fill(k.c.hover)
                    .help(format!("Sent with the message: {open_path}")),
                file_label,
                false,
                k,
                move |st: &mut DesktopState| {
                    if let Some(cid) = st.app.active_session {
                        st.open_file_in_viewer(cid, &open_path, None);
                    }
                },
            )
        } else {
            chip_body
        };

        strip = strip.child(chip);
    }

    Some(strip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_transcript_image_retry_by_keyboard() {
        use crate::worker::BackendCommand;
        use pp_protocol::types::ClientEntry;
        use rune::{Env, Key, KeyEvent, Mods, Runtime};

        for (body, key, name, activate) in [
            ("", "entry:7:9:0", "Retry Image #1", Key::Enter),
            (
                "Attached files (saved on the server):\n- /a.png (a.png, image/png, 3 bytes)",
                "file:7:/a.png",
                "Retry a.png",
                Key::Text(" ".into()),
            ),
        ] {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let mut st = DesktopState::new_with_demo(Some(tx), None, false);
            st.app.rooms.entry(7).or_default().entries.insert(
                9,
                ClientEntry::User {
                    id: 9,
                    text: body.into(),
                    images: 1,
                    from: None,
                    files: None,
                    at: None,
                    presentation: None,
                },
            );
            if body.is_empty() {
                st.mark_image_fetch_failed(key);
            } else {
                st.cache_image_bytes(key.into(), b"bad".to_vec());
                assert!(st.decoded_images[key].wait().is_err());
            }
            let rev = st.app.rooms[&7].entry_revs[&9];
            let mut rt = Runtime::new(
                st,
                |s, _| {
                    let ClientEntry::User { text: body, .. } = &s.app.rooms[&7].entries[&9] else {
                        unreachable!()
                    };
                    let k = crate::theme_kit::build_kit_cached_for_state(s);
                    let t = k.ext::<PocketTokens>();
                    render_entry_images(s, 7, 9, 1, body, "primary", &k, &t).unwrap()
                },
                (390.0, 240.0),
                Env::new(true, 1.0),
            );
            rt.frame(0.0);
            let tile = "primary-eimg-err-9-0";
            let button = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(tile))
                .unwrap();
            assert_eq!(button.role, "button");
            assert_eq!(
                button.accessible_name.or(button.label).as_deref(),
                Some(name)
            );
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            rt.frame(0.1);
            assert_eq!(rt.presented_focus_key(), Some(tile));
            assert!(rx.try_recv().is_err());
            rt.key(KeyEvent {
                key: activate,
                mods: Mods::NONE,
            });
            rt.frame(0.2);
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("primary-eimg-ph-9-0"))
            );
            assert!(rt.state.app.rooms[&7].entry_revs[&9] > rev);
            assert!(rt.state.image_requests_inflight.contains(key));
            assert!(!rt.state.image_fetch_failed.contains(key));
            assert!(!rt.state.decoded_images.contains_key(key));
            if body.is_empty() {
                assert!(matches!(
                    rx.try_recv(),
                    Ok(BackendCommand::FetchEntryImage {
                        conv_id: 7,
                        entry_id: 9,
                        index: 0
                    })
                ));
            } else {
                assert!(
                    matches!(rx.try_recv(), Ok(BackendCommand::FetchFileImage { conv_id: 7, path }) if path == "/a.png")
                );
            }
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn b118c_split_attachments_cases() {
        // No heading.
        assert_eq!(split_attachments("Hello world"), ("Hello world", None));

        // Heading at end.
        let with_heading = "Look at this\n\nAttached files (saved on the server):\n- /tmp/a.png (a.png, image/png, 42 bytes)";
        assert_eq!(
            split_attachments(with_heading),
            ("Look at this", Some("- /tmp/a.png (a.png, image/png, 42 bytes)"))
        );

        // Pre-0.14.0 files-alone message (no leading blank line).
        let bare = "Attached files (saved on the server):\n- /tmp/a.txt (a.txt, text/plain, 3 bytes)";
        assert_eq!(
            split_attachments(bare),
            ("", Some("- /tmp/a.txt (a.txt, text/plain, 3 bytes)"))
        );

        // Heading inside a linked-session fence stays part of the text.
        let fenced = "<linked-session-message>\nSee attached\n\nAttached files (saved on the server):\n- /tmp/a.txt (a.txt, text/plain, 3 bytes)\n</linked-session-message>";
        assert_eq!(split_attachments(fenced), (fenced, None));

        // Two headings: last one wins.
        let two = "Quoted:\n\nAttached files (saved on the server):\n- /old (old, text/plain, 1 bytes)\n\nAttached files (saved on the server):\n- /new (new, text/plain, 2 bytes)";
        assert_eq!(
            split_attachments(two),
            (
                "Quoted:\n\nAttached files (saved on the server):\n- /old (old, text/plain, 1 bytes)",
                Some("- /new (new, text/plain, 2 bytes)")
            )
        );

        // Heading inside fence followed by a real trailing heading after the fence.
        let fence_then_real = format!(
            "{fenced}\n\nAttached files (saved on the server):\n- /real/b.pdf (b.pdf, application/pdf, 99 bytes)"
        );
        assert_eq!(
            split_attachments(&fence_then_real),
            (
                fenced,
                Some("- /real/b.pdf (b.pdf, application/pdf, 99 bytes)")
            )
        );
    }

    #[test]
    fn b118c_parse_attachments_web_fixtures() {
        let block = "\n\
- /srv/uploads/shot.png (shot.png, image/png, 4096 bytes)\n\
- /srv/uploads/photo.heic (photo.heic, image/heic, 12345 bytes) [Image: shown to you as JPEG.]\n\
- /srv/dir (copy)/spec.pdf (spec.pdf, application/pdf, 98765 bytes)\n\
   \n\
- fallback note line\n";

        let parsed = parse_attachments(block);
        assert_eq!(
            parsed,
            vec![
                ParsedAttachment {
                    path: Some("/srv/uploads/shot.png".into()),
                    name: "shot.png".into(),
                    mime: "image/png".into(),
                    size: Some(4096),
                    noted: false,
                },
                ParsedAttachment {
                    path: Some("/srv/uploads/photo.heic".into()),
                    name: "photo.heic".into(),
                    mime: "image/heic".into(),
                    size: Some(12345),
                    noted: true,
                },
                ParsedAttachment {
                    path: Some("/srv/dir (copy)/spec.pdf".into()),
                    name: "spec.pdf".into(),
                    mime: "application/pdf".into(),
                    size: Some(98765),
                    noted: false,
                },
                ParsedAttachment {
                    path: None,
                    name: "fallback note line".into(),
                    mime: String::new(),
                    size: None,
                    noted: false,
                },
            ]
        );
    }

    #[test]
    fn b118c_classify_attachments_heic_and_images() {
        let files = parse_attachments(
            "- /srv/u/a.png (a.png, image/png, 4096 bytes)\n\
             - /srv/u/b.heic (b.heic, image/heic, 12345 bytes) [Image: shown to you as JPEG.]\n\
             - /srv/u/c.pdf (c.pdf, application/pdf, 98765 bytes)",
        );

        let (pics, others) = classify_attachments(&files, "look at these", 2);
        assert_eq!(
            pics,
            vec![
                (AttachedPictureSource::File("/srv/u/a.png".into()), "a.png".into()),
                (AttachedPictureSource::Entry(1), "b.heic".into()),
            ]
        );
        assert_eq!(others.len(), 1);
        assert_eq!(others[0].name, "c.pdf");

        // When an @mentioned image is present in the text, HEIC falls back to a chip (entry index unsure).
        let (pics_mentioned, others_mentioned) =
            classify_attachments(&files, "compare with @ref.png", 2);
        assert_eq!(
            pics_mentioned,
            vec![(AttachedPictureSource::File("/srv/u/a.png".into()), "a.png".into())]
        );
        assert_eq!(others_mentioned.len(), 2);
        assert_eq!(others_mentioned[0].name, "b.heic");
        assert_eq!(others_mentioned[1].name, "c.pdf");
    }
}
