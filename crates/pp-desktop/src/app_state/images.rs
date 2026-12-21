//! Image cache, entry and file image fetches.

mod cache;

use std::sync::Arc;

use pp_protocol::types::{ClientEntry, ConversationId};
use rune::{ImageCache, SvgRasterOptions, Waker};

pub use cache::DecodedImages;

use crate::worker::BackendCommand;

use super::{DesktopState, Image};

const ATTACHMENTS_HEADING: &str = "\n\nAttached files (saved on the server):\n";
const ATTACHMENTS_HEADING_BARE: &str = "Attached files (saved on the server):\n";

/// A rasterized SVG: width, height and straight-alpha sRGB RGBA8 pixels.
type SvgPixels = (u32, u32, Vec<u8>);

/// SVG previews that a background job draws again with the app fonts, so `<text>` shows (SG-02).
/// Rune's own SVG decode (`ImageCache::load`) has no fonts and drops every `<text>`.
#[derive(Default)]
pub struct SvgRasters {
    waker: Option<Waker>,
}

/// Parses an SVG length attribute (`"240"`, `"240px"`, `"180pt"`, etc.) into CSS pixels.
/// Rejects percentages and non-positive / non-finite values.
fn parse_svg_length_px(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if s.is_empty() || s.ends_with('%') {
        return None;
    }
    let (num_str, scale) = if let Some(v) = s.strip_suffix("px") {
        (v, 1.0_f32)
    } else if let Some(v) = s.strip_suffix("pt") {
        (v, 96.0 / 72.0)
    } else if let Some(v) = s.strip_suffix("pc") {
        (v, 16.0)
    } else if let Some(v) = s.strip_suffix("in") {
        (v, 96.0)
    } else if let Some(v) = s.strip_suffix("cm") {
        (v, 96.0 / 2.54)
    } else if let Some(v) = s.strip_suffix("mm") {
        (v, 96.0 / 25.4)
    } else {
        (s, 1.0)
    };
    let val: f32 = num_str.trim().parse().ok()?;
    let px = val * scale;
    (px.is_finite() && px > 0.0).then_some(px)
}

/// Parses an SVG `viewBox="minX minY width height"` attribute into `[width, height]`.
fn parse_svg_view_box(raw: &str) -> Option<[f32; 2]> {
    let mut nums = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<f32>().ok());
    let _min_x = nums.next()??;
    let _min_y = nums.next()??;
    let w = nums.next()??;
    let h = nums.next()??;
    (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some([w, h])
}

/// Extracts the root `<svg>` tag's intrinsic `[width, height]` in CSS pixels from its
/// `width`, `height`, and `viewBox` attributes (X-157).
pub(crate) fn svg_intrinsic_size_from_source(source: &str) -> Option<[f32; 2]> {
    let lower = source.to_ascii_lowercase();
    let mut search = 0usize;
    let tag = loop {
        let rel = lower[search..].find("<svg")?;
        let start = search + rel;
        let next = source.as_bytes().get(start + 4).copied();
        if matches!(next, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            let end_rel = source[start..].find('>')?;
            break &source[start + 4..start + end_rel];
        }
        search = start + 4;
    };

    let mut width: Option<f32> = None;
    let mut height: Option<f32> = None;
    let mut view_box: Option<[f32; 2]> = None;

    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = &tag[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let s = &tag[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            s
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &tag[val_start..i]
        };

        if name.eq_ignore_ascii_case("width") {
            width = parse_svg_length_px(val);
        } else if name.eq_ignore_ascii_case("height") {
            height = parse_svg_length_px(val);
        } else if name.eq_ignore_ascii_case("viewbox") {
            view_box = parse_svg_view_box(val);
        }
    }

    match (width, height, view_box) {
        (Some(w), Some(h), _) => Some([w, h]),
        (Some(w), None, Some([vb_w, vb_h])) => Some([w, w * (vb_h / vb_w)]),
        (None, Some(h), Some([vb_w, vb_h])) => Some([h * (vb_w / vb_h), h]),
        (None, None, Some(vb)) => Some(vb),
        _ => None,
    }
}

/// Draws `svg` with the app fonts (`rune_theme_opencode::FONTS`); generic families such as
/// `sans-serif` use the app sans family. Slow on a large drawing: call it off the UI thread.
pub fn rasterize_svg_with_app_fonts(svg: &[u8]) -> Result<SvgPixels, String> {
    let (sans, _) = rune_theme_opencode::FAMILIES;
    let options = rune_theme_opencode::FONTS
        .iter()
        .fold(SvgRasterOptions::new(0).fallback_family(sans), |o, font| {
            o.font_bytes(*font)
        });
    rune::svg_rgba_with_options(svg, &options).map_err(|e| e.to_string())
}

impl DesktopState {
    /// Initializes the Rune off-thread [`ImageCache`] with the window waker callback.
    pub fn init_image_cache(&mut self, waker: Waker) {
        self.svg_rasters.waker = Some(waker.clone());
        self.image_cache = Some(ImageCache::new(waker));
    }

    /// Shows the SVG `source` under `key` (an SVG fence's Preview, P-101). Rune's decode draws
    /// its shapes at once; a background job then draws it again with the app fonts and
    /// [`Self::finish_svg_rasters`] swaps that image in, so `<text>` shows too (SG-02). When the
    /// job fails, the shapes stay.
    pub fn preview_svg(&mut self, key: String, source: &str) {
        if self.decoded_images.get(&key).is_none() {
            self.cache_image_bytes(key.clone(), source.as_bytes().to_vec());
        }
        let images = &mut self.decoded_images;
        if !images.contains_key(&key)
            || images.drawn(&key)
            || images.jobs.iter().any(|(k, _)| *k == key)
            || images.queued.iter().any(|(k, _)| *k == key)
        {
            return;
        }
        images.queue_svg(key, source);
        // Trim while sources are still cancellable, before transferring them to workers.
        self.trim_images();
        self.start_svg_rasters();
    }

    fn start_svg_rasters(&mut self) {
        let waker = &self.svg_rasters.waker;
        let images = &mut self.decoded_images;
        while let Some((key, worker)) = images.pop_svg(waker.as_ref()) {
            match rune::task::spawn_reply("svg-preview", waker.clone(), move || worker.rasterize())
            {
                Ok(reply) => images.jobs.push((key, reply)),
                Err(err) => tracing::warn!("SVG preview job did not start: {err}"),
            }
        }
    }

    /// Returns the image's own logical dimensions `[width, height]` in pixels for display
    /// (e.g. Image Lightbox header, X-157). For SVGs, returns the document's intrinsic /
    /// `viewBox` size rather than the 2x supersampled raster buffer dimensions.
    pub fn image_display_size(&self, key: &str) -> Option<[u32; 2]> {
        let img = self.decoded_images.get(key)?;
        let raster = img.size()?;
        if let Some([w, h]) = self.decoded_images.intrinsic(key)
            && w > 0.0
            && h > 0.0
            && w.is_finite()
            && h.is_finite()
        {
            return Some([w.round().max(1.0) as u32, h.round().max(1.0) as u32]);
        }
        if let Some([w, h]) = img.intrinsic_size()
            && w > 0.0
            && h > 0.0
            && w.is_finite()
            && h.is_finite()
        {
            return Some([w.round().max(1.0) as u32, h.round().max(1.0) as u32]);
        }
        Some(raster)
    }

    /// Whether the image under `key` is the drawing with the app fonts.
    pub fn svg_raster_drawn(&self, key: &str) -> bool {
        self.decoded_images.drawn(key)
    }

    /// Number of SVG previews whose font-aware rasterization has completed.
    pub fn svg_rasters_drawn_count(&self) -> usize {
        self.decoded_images.drawn_count()
    }

    /// Called by drain_events after a Rune wake. Never wait for a decode on the UI thread.
    pub(super) fn finish_image_decodes(&mut self) -> bool {
        let ready = self.decoded_images.refresh();
        let changed = !ready.is_empty();
        for key in ready {
            self.image_changed(&key);
        }
        self.trim_images();
        changed
    }

    pub fn finish_svg_rasters(&mut self) -> bool {
        let mut changed = false;
        let mut index = 0;
        while index < self.decoded_images.jobs.len() {
            let Some(result) = self.decoded_images.jobs[index].1.take() else {
                index += 1;
                continue;
            };
            let (key, _) = self.decoded_images.jobs.swap_remove(index);
            match result {
                Ok(Ok(((w, h, rgba), intrinsic))) => {
                    let intrinsic = self
                        .decoded_images
                        .get(&key)
                        .and_then(|prev| prev.intrinsic_size())
                        .or(intrinsic);
                    let cache = self
                        .image_cache
                        .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
                    let img = cache.rgba(w, h, rgba);
                    self.decoded_images
                        .store(key.clone(), img, 0, true, intrinsic);
                    self.image_changed(&key);
                    changed = true;
                }
                Ok(Err(err)) => tracing::warn!("SVG preview {key}: {err}"),
                Err(err) => tracing::warn!("SVG preview {key}: {err}"),
            }
        }
        self.start_svg_rasters();
        self.trim_images();
        changed
    }

    fn image_changed(&mut self, key: &str) {
        if key.starts_with("file:") {
            self.bump_file_viewer_ui();
        }
        if self.decoded_images.oversized(key) {
            // A single image that cannot fit must not evict every other image or auto-refetch.
            self.decoded_images.remove(key);
            self.mark_image_fetch_failed(key);
        } else {
            self.bump_image_memo_revs(key);
        }
    }

    fn trim_images(&mut self) {
        while let Some(key) = self.decoded_images.evict_one() {
            self.image_changed(&key);
        }
    }

    /// Submits raw encoded image bytes (PNG/JPEG/WebP/GIF/SVG) to [`ImageCache`] for off-thread decoding.
    ///
    /// In the real app, `main.rs` always calls [`Self::init_image_cache`] with the live Rune window
    /// waker before the backend worker starts or any events arrive. The no-op fallback below is
    /// only a safety net for headless unit tests that construct `DesktopState` directly (X-38).
    pub fn cache_image_bytes(&mut self, key: String, bytes: Vec<u8>) {
        if !self.decoded_images.can_submit(bytes.len()) {
            self.decoded_images.remove(&key);
            self.mark_image_fetch_failed(&key);
            return;
        }
        let cache = self
            .image_cache
            .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
        let encoded_bytes = bytes.len() as u64;
        // Only these keys are thumbnail-only. Files and transcript images also feed the lightbox.
        let img = if key.starts_with("avatar:") || key.starts_with("upload:") {
            cache.load_scaled(bytes, 96.0, 2.0)
        } else {
            cache.load(bytes)
        };
        self.decoded_images
            .store(key.clone(), img, encoded_bytes, false, None);
        self.image_requests_inflight.remove(&key);
        self.image_fetch_failed.remove(&key);
        self.image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        self.image_changed(&key);
        self.trim_images();
    }

    /// Records a failed image fetch so transcript rows show a short error line instead of looping.
    pub fn mark_image_fetch_failed(&mut self, key: &str) {
        self.image_requests_inflight.remove(key);
        self.image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        self.image_fetch_failed.insert(key.to_string());
        self.bump_image_memo_revs(key);
    }

    /// Bumps transcript revision counters for the room/entry owning `key` so memoized transcript
    /// rows re-render immediately when an image finishes loading or fails.
    fn bump_image_memo_revs(&mut self, key: &str) {
        if let Some(rest) = key.strip_prefix("entry:") {
            let mut parts = rest.split(':');
            if let (Some(cid_s), Some(eid_s)) = (parts.next(), parts.next())
                && let (Ok(cid), Ok(eid)) = (cid_s.parse::<ConversationId>(), eid_s.parse::<u64>())
                && let Some(room) = self.app.rooms.get_mut(&cid)
            {
                room.entries_rev = room.entries_rev.wrapping_add(1);
                let rev = room.entry_revs.entry(eid).or_insert(0);
                *rev = rev.wrapping_add(1);
            }
        } else if let Some(rest) = key.strip_prefix("file:")
            && let Some((cid_s, path)) = rest.split_once(':')
            && let Ok(cid) = cid_s.parse::<ConversationId>()
            && let Some(room) = self.app.rooms.get_mut(&cid)
        {
            room.entries_rev = room.entries_rev.wrapping_add(1);
            let matching_ids: Vec<u64> = room
                .entries
                .iter()
                .filter_map(|(&eid, entry)| match entry {
                    ClientEntry::User { text, .. } if text.contains(path) => Some(eid),
                    _ => None,
                })
                .collect();
            for eid in matching_ids {
                let rev = room.entry_revs.entry(eid).or_insert(0);
                *rev = rev.wrapping_add(1);
            }
        } else if let Some(rest) = key.strip_prefix("artifact:")
            && let Some((cid_s, _)) = rest.split_once(':')
            && let Ok(cid) = cid_s.parse::<ConversationId>()
            && let Some(room) = self.app.rooms.get_mut(&cid)
        {
            room.entries_rev = room.entries_rev.wrapping_add(1);
        }
    }

    /// Only explicit loads may replace a failed decode or retry a failed fetch.
    fn begin_image_retry(&mut self, key: &str) -> bool {
        if self
            .decoded_images
            .get(key)
            .is_some_and(|img| img.error().is_none())
            || self
                .image_auto_requested
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(key)
            || !self.image_requests_inflight.insert(key.to_owned())
        {
            return false;
        }
        // Another row can keep Rune's failed handle alive for identical bytes.
        if let Some(image) = self.decoded_images.remove(key)
            && let Some(cache) = &self.image_cache
        {
            cache.evict(image.id());
        }
        self.image_fetch_failed.remove(key);
        self.bump_image_memo_revs(key);
        true
    }

    pub fn ensure_entry_image(&mut self, conv_id: ConversationId, entry_id: u64, index: usize) {
        let key = format!("entry:{conv_id}:{entry_id}:{index}");
        if !self.begin_image_retry(&key) {
            return;
        }
        self.send_command(BackendCommand::FetchEntryImage {
            conv_id,
            entry_id,
            index,
        });
    }

    /// Starts fetching an entry attachment image when a transcript row is built (deduplicated).
    ///
    /// Safe to call from `&DesktopState` view code: skips demo mode, failed keys, decoded keys,
    /// evicted keys, and keys already in flight or auto-requested.
    pub fn request_entry_image(&self, conv_id: ConversationId, entry_id: u64, index: usize) {
        if self.app.demo_mode {
            return;
        }
        let Some(tx) = &self.cmd_tx else {
            return;
        };
        let key = format!("entry:{conv_id}:{entry_id}:{index}");
        if self.decoded_images.contains_key(&key)
            || self.decoded_images.was_evicted(&key)
            || self.image_requests_inflight.contains(&key)
            || self.image_fetch_failed.contains(&key)
        {
            return;
        }
        let inserted = self
            .image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key);
        if !inserted {
            return;
        }
        let _ = tx.send(BackendCommand::FetchEntryImage {
            conv_id,
            entry_id,
            index,
        });
    }

    /// Scans the latest 12 entries in `room.entries` and prefetches up to 4 embedded images per
    /// entry so visible transcript images decode smoothly without requiring manual clicks.
    ///
    /// User messages carrying an `Attached files (saved on the server):` block let the row builder
    /// auto-request their exact file/HEIC URLs (`request_file_image` / `request_entry_image`) so
    /// the same image is never downloaded twice.
    pub fn prefetch_visible_entry_images(&mut self, conv_id: ConversationId) {
        if self.app.demo_mode {
            return;
        }
        let to_fetch: Vec<(u64, usize)> = {
            let Some(room) = self.app.rooms.get(&conv_id) else {
                return;
            };
            let mut items = Vec::new();
            let recent_ids: Vec<u64> = if !room.order.is_empty() {
                room.order.iter().rev().take(12).copied().collect()
            } else {
                let mut ids: Vec<u64> = room.entries.keys().copied().collect();
                ids.sort_unstable();
                ids.into_iter().rev().take(12).collect()
            };
            for entry_id in recent_ids {
                if let Some(entry) = room.entries.get(&entry_id) {
                    let count = match entry {
                        ClientEntry::User { text, images, .. } => {
                            let has_attachments = text.contains(ATTACHMENTS_HEADING)
                                || text.starts_with(ATTACHMENTS_HEADING_BARE);
                            if has_attachments { 0 } else { *images }
                        }
                        ClientEntry::ToolResult { images, .. } => images.unwrap_or(0),
                        _ => 0,
                    };
                    if count > 0 {
                        items.push((entry.id(), (count as usize).min(4)));
                    }
                }
            }
            items
        };

        for (entry_id, count) in to_fetch {
            for idx in 0..count {
                self.request_entry_image(conv_id, entry_id, idx);
            }
        }
    }

    /// Ensures a workspace image file is fetched and decoded off-thread (deduplicated).
    pub fn ensure_file_image(&mut self, conv_id: ConversationId, path: &str) {
        let key = format!("file:{conv_id}:{path}");
        if !self.begin_image_retry(&key) {
            return;
        }
        self.send_command(BackendCommand::FetchFileImage {
            conv_id,
            path: path.to_string(),
        });
    }

    /// Starts fetching a session image file when a transcript row is built (deduplicated).
    ///
    /// Safe to call from `&DesktopState` view code: skips demo mode, failed keys, decoded keys,
    /// and keys already in flight or auto-requested.
    pub fn request_file_image(&self, conv_id: ConversationId, path: &str) {
        if self.app.demo_mode {
            return;
        }
        let Some(tx) = &self.cmd_tx else {
            return;
        };
        let key = format!("file:{conv_id}:{path}");
        if self.decoded_images.contains_key(&key)
            || self.image_requests_inflight.contains(&key)
            || self.image_fetch_failed.contains(&key)
        {
            return;
        }
        let inserted = self
            .image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key);
        if !inserted {
            return;
        }
        let _ = tx.send(BackendCommand::FetchFileImage {
            conv_id,
            path: path.to_string(),
        });
    }

    /// Starts fetching the desktop theme's wallpaper image when needed (deduplicated per stamp, P-054).
    pub fn request_theme_wallpaper(&self, stamp: &str) {
        if self.app.demo_mode || stamp.trim().is_empty() {
            return;
        }
        let Some(tx) = &self.cmd_tx else {
            return;
        };
        let key = format!("wallpaper:{stamp}");
        if self.decoded_images.contains_key(&key)
            || self.image_requests_inflight.contains(&key)
            || self.image_fetch_failed.contains(&key)
        {
            return;
        }
        let inserted = self
            .image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key);
        if !inserted {
            return;
        }
        let _ = tx.send(BackendCommand::FetchThemeWallpaper {
            stamp: stamp.to_string(),
        });
    }
}

#[cfg(test)]
mod t60_tests {
    use super::rasterize_svg_with_app_fonts;

    /// How many pixels in the box `[x0, y0, x1, y1)` of an RGBA8 image `w` wide have ink.
    fn inked(rgba: &[u8], w: u32, [x0, y0, x1, y1]: [u32; 4]) -> usize {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| ((y * w + x) * 4 + 3) as usize))
            .filter(|&a| rgba.get(a).is_some_and(|&v| v > 0))
            .count()
    }

    #[test]
    fn t60_sg02_svg_preview_draws_text() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30"><text x="10" y="20">AB</text></svg>"#;
        let (w, h, rgba) = rasterize_svg_with_app_fonts(svg).expect("SVG with text rasterizes");
        // Drawn at twice its size: the text starts at x = 20, its baseline is at y = 40.
        assert_eq!((w, h), (80, 60));
        let ink = inked(&rgba, w, [20, 10, 80, 44]);
        assert!(
            ink > 20,
            "the text `AB` must be drawn with the app fonts ({ink} inked pixels)"
        );
        // Without fonts (Rune's own SVG decode, the path before SG-02) the text is not drawn.
        let (_, _, bare) = rune::svg_rgba_with_options(svg, &rune::SvgRasterOptions::new(0))
            .expect("SVG rasterizes");
        assert_eq!(
            inked(&bare, w, [20, 10, 80, 44]),
            0,
            "no fonts, no text: SG-02"
        );

        // A generic family (`sans-serif`, as in the SW-G fence) uses the app sans family.
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 120" width="240" height="120"><text x="108" y="66" fill="#f8fafc" font-family="sans-serif" font-size="18">SW-G SVG</text></svg>"##;
        let (w, _, rgba) = rasterize_svg_with_app_fonts(svg).expect("SVG with text rasterizes");
        let ink = inked(&rgba, w, [216, 96, 480, 136]);
        assert!(
            ink > 100,
            "the SW-G SVG text must be drawn ({ink} inked pixels)"
        );
    }
}
