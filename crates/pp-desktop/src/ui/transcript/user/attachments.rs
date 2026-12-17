
use pp_protocol::types::ConversationId;
use rune::{Cursor, El, SurfaceFit, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::util::folder_basename;

/// Parses `- <path> (<name>, image/..., ...)` attachment lines embedded in user prompts.
pub(crate) fn parse_attached_image_lines(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("- ") else {
            continue;
        };
        let Some((path_part, meta_part)) = rest.split_once(" (") else {
            continue;
        };
        if !meta_part.contains("image/") {
            continue;
        }
        let path = path_part.trim();
        let name = meta_part
            .split(',')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| folder_basename(path));
        if !path.is_empty() {
            out.push((path.to_string(), name.to_string()));
        }
    }
    out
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
    let attached_imgs = if images_count == 0 && !body_for_attached.is_empty() {
        parse_attached_image_lines(body_for_attached)
    } else {
        Vec::new()
    };

    if images_count == 0 && attached_imgs.is_empty() {
        return None;
    }

    let mut strip = row()
        .key(format!("{pane_key}-eimgs-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .flex_wrap();

    if images_count > 0 {
        for idx in 0..(images_count as usize) {
            let key = format!("entry:{conv_id}:{entry_id}:{idx}");
            let label = format!("Image #{}", idx + 1);
            if let Some(img) = s.decoded_images.get(&key) {
                let key_press = key.clone();
                let title_press = format!("Entry #{entry_id} · {label}");
                strip = strip.child(
                    el().key(format!("{pane_key}-eimg-{entry_id}-{idx}"))
                        .w(180.0)
                        .h(120.0)
                        .radius(8.0)
                        .clip_rounded(8.0)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .cursor(Cursor::Pointer)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit)
                        .on_press(move |st: &mut DesktopState| {
                            st.lightbox_image_key = Some(key_press.clone());
                            st.lightbox_title = title_press.clone();
                            st.open_overlay(Overlay::ImageLightbox);
                        }),
                );
            } else {
                let inflight = s.image_requests_inflight.contains(&key);
                let btn_label = if inflight {
                    format!("Loading image #{}…", idx + 1)
                } else {
                    format!("Load image #{}", idx + 1)
                };
                strip = strip.child(
                    row()
                        .key(format!("{pane_key}-eimg-ph-{entry_id}-{idx}"))
                        .px(12.0)
                        .py(9.0)
                        .gap(6.0)
                        .items_center()
                        .radius(8.0)
                        .fill(t.well)
                        .hover_fill(k.c.hover)
                        .border(1.0, t.hair_strong)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut DesktopState| {
                            st.ensure_entry_image(conv_id, entry_id, idx);
                        })
                        .child(icons::svg(&icons::EYE, 13.0, t.muted))
                        .child(text(btn_label).font(k.ty.small_medium).color(t.muted)),
                );
            }
        }
    } else {
        for (idx, (path, name)) in attached_imgs.into_iter().enumerate() {
            let key = format!("file:{conv_id}:{path}");
            if let Some(img) = s.decoded_images.get(&key) {
                let key_press = key.clone();
                let title_press = name.clone();
                strip = strip.child(
                    el().key(format!("{pane_key}-fimg-{entry_id}-{idx}"))
                        .w(180.0)
                        .h(120.0)
                        .radius(8.0)
                        .clip_rounded(8.0)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .cursor(Cursor::Pointer)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit)
                        .on_press(move |st: &mut DesktopState| {
                            st.lightbox_image_key = Some(key_press.clone());
                            st.lightbox_title = title_press.clone();
                            st.open_overlay(Overlay::ImageLightbox);
                        }),
                );
            } else {
                let inflight = s.image_requests_inflight.contains(&key);
                let btn_label = if inflight {
                    format!("Loading {name}…")
                } else {
                    format!("Load {name}")
                };
                let path_press = path.clone();
                strip = strip.child(
                    row()
                        .key(format!("{pane_key}-fimg-ph-{entry_id}-{idx}"))
                        .px(12.0)
                        .py(9.0)
                        .gap(6.0)
                        .items_center()
                        .radius(8.0)
                        .fill(t.well)
                        .hover_fill(k.c.hover)
                        .border(1.0, t.hair_strong)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut DesktopState| {
                            st.ensure_file_image(conv_id, &path_press);
                        })
                        .child(icons::svg(&icons::EYE, 13.0, t.muted))
                        .child(text(btn_label).font(k.ty.small_medium).color(t.muted)),
                );
            }
        }
    }

    Some(strip)
}

pub(crate) fn build_attachment_strip(
    images: u32,
    files: Option<&[Value]>,
    pane_key: &str,
    entry_id: u64,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let file_names: Vec<String> = files
        .unwrap_or(&[])
        .iter()
        .filter_map(|v| {
            v.get("name")
                .and_then(Value::as_str)
                .or_else(|| v.get("path").and_then(Value::as_str))
                .or_else(|| v.as_str())
                .map(|s| folder_basename(s).to_string())
        })
        .collect();

    if images == 0 && file_names.is_empty() {
        return None;
    }

    let mut strip = row()
        .key(format!("{pane_key}-user-{entry_id}-att"))
        .items_center()
        .gap(6.0)
        .flex_wrap();

    if images > 0 {
        let label = if images == 1 {
            "1 image".to_string()
        } else {
            format!("{images} images")
        };
        strip = strip.child(
            row()
                .key(format!("{pane_key}-user-{entry_id}-imgs"))
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::EYE, 11.5, t.muted))
                .child(text(label).font(k.ty.small).color(t.muted)),
        );
    }

    for (idx, fname) in file_names.iter().enumerate() {
        strip = strip.child(
            row()
                .key(format!("{pane_key}-user-{entry_id}-file-{idx}"))
                .fluid()
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::FILE, 11.5, t.muted))
                .child(text(fname.as_str()).font(k.ty.small).color(t.muted).truncate()),
        );
    }

    Some(strip)
}

