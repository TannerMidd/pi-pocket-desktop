//! The images in Pi's replies (`![alt](path)`): asked from the server a few at a time, drawn
//! small enough for the memory, and let go when they need more than [`BUDGET`].

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use pp_protocol::types::{ClientBlock, ClientEntry, ConversationId};
use rune::{Image, ImageCache, ImageLimits, SurfaceFit};

use super::DesktopState;
use super::images::svg_intrinsic_size_from_source;
use crate::worker::BackendCommand;

const PREFIX: &str = "reply:";
const MIB: usize = 1024 * 1024;
/// An image is kept at 2,048 pixels on its long side: sharp in the text and in the large view.
const SIDE_PT: f32 = 1024.0;
/// The long side when the images on screen alone use half of [`BUDGET`].
const SMALL_SIDE_PT: f32 = 400.0;
const SCALE: f32 = 2.0;
/// The most memory that decoded reply images use, in all sessions together.
const BUDGET: usize = 256 * MIB;
/// Room in [`BUDGET`] for the 1 image that decodes: 3 frames of an animation with their mips.
const DECODE_ROOM: usize = 68 * MIB;
/// An animation with more bytes than this keeps only 2 frames in memory.
const ANIMATION_BYTES: u64 = 24 * MIB as u64;
/// The largest file that is decoded at all, from the size in its header: the photo of a phone
/// with 50 megapixels.
const MAX_SOURCE_SIDE: u32 = 16_384;
const MAX_SOURCE_PIXELS: u64 = 52_000_000;
/// Images that are asked for, or wait to be decoded, at the same time.
const AT_ONCE: usize = 3;

/// The key in `decoded_images` of the file `path` that a reply of `conv` shows.
pub(crate) fn reply_image_key(conv: ConversationId, path: &str) -> String {
    format!("{PREFIX}{conv}:{path}")
}

pub(crate) fn is_reply_image(key: &str) -> bool {
    key.starts_with(PREFIX)
}

fn conv_of(key: &str) -> Option<ConversationId> {
    key.strip_prefix(PREFIX)?.split_once(':')?.0.parse().ok()
}

/// An image that decodes now.
struct Decoding {
    key: String,
    image: Image,
    /// The source of an SVG, to draw it again with the app fonts.
    svg: Option<Vec<u8>>,
    /// The own size of an SVG that was drawn with the app fonts.
    natural: Option<[f32; 2]>,
}

/// An image that was let go. Its place keeps its size.
struct Away {
    size: [u32; 2],
    /// It was on screen, and there was no room: it comes back on a click, or when it is scrolled
    /// out and in again.
    crowded: bool,
}

#[derive(Default)]
pub struct ReplyImages {
    /// Counts each change of what the replies can show; the memo of a reply with images reads it.
    pub(crate) rev: u64,
    /// Files to ask for when there is room.
    queue: RefCell<VecDeque<(ConversationId, String)>>,
    /// Keys that the server was asked for, each with the number of its newest request.
    sent: RefCell<HashMap<String, u64>>,
    /// Requests until now. It only grows, so that no late answer fits a newer request.
    requests: Cell<u64>,
    /// Files that came and wait for the decoder.
    arrived: VecDeque<(String, Vec<u8>)>,
    decoding: Option<Decoding>,
    /// Keys in `decoded_images`, the one that nobody saw for the longest time first.
    loaded: VecDeque<String>,
    away: HashMap<String, Away>,
    on_screen: HashSet<String>,
    /// The connection that the files are asked on.
    connection: Option<String>,
    /// A reply on screen asked for an image while there was no connection.
    waits: Cell<bool>,
    /// The open session and its last entry, to see a new reply.
    newest: Option<(ConversationId, u64)>,
}

impl ReplyImages {
    fn has_room(&self) -> bool {
        self.sent.borrow().len() + self.arrived.len() + usize::from(self.decoding.is_some())
            < AT_ONCE
    }
}

impl DesktopState {
    /// Asks the server for the file of a reply's image, 1 time. Only for the open session and
    /// while the server answers: other places show what is already there. Returns whether it comes.
    pub(crate) fn request_reply_image(&self, conv: ConversationId, path: &str) -> bool {
        if self.app.demo_mode || self.app.active_session != Some(conv) {
            return false;
        }
        let images = &self.reply_images;
        if !self.app.connection.is_connected()
            || images.connection.is_none()
            || images.connection != self.app.connection_id
        {
            images.waits.set(true);
            return false;
        }
        if self.cmd_tx.is_none() {
            return false;
        }
        let first = self
            .image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(reply_image_key(conv, path));
        if first {
            // One that was let go is on screen now, so it goes first.
            self.ask_for_reply_image(conv, path, images.away.contains_key(&reply_image_key(conv, path)));
        }
        true
    }

    /// Puts a file in the queue, if it is not there.
    fn ask_for_reply_image(&self, conv: ConversationId, path: &str, first: bool) {
        {
            let mut queue = self.reply_images.queue.borrow_mut();
            if !queue.iter().any(|(c, p)| *c == conv && p == path) {
                let file = (conv, path.to_owned());
                if first { queue.push_front(file) } else { queue.push_back(file) }
            }
        }
        self.send_reply_image_requests();
    }

    fn send_reply_image_requests(&self) {
        let Some(tx) = &self.cmd_tx else { return };
        let images = &self.reply_images;
        while images.has_room() {
            let mut queue = images.queue.borrow_mut();
            let mut sent = images.sent.borrow_mut();
            // A file that is on its way is asked again only after it came.
            let next = queue
                .iter()
                .position(|(conv, path)| !sent.contains_key(&reply_image_key(*conv, path)));
            let Some((conv_id, path)) = next.and_then(|at| queue.remove(at)) else {
                return;
            };
            let request = images.requests.get() + 1;
            images.requests.set(request);
            sent.insert(reply_image_key(conv_id, &path), request);
            let _ = tx.send(BackendCommand::FetchReplyImage { conv_id, path, request });
        }
    }

    /// A file came, or it failed. Only the answer to the newest request for it counts: one of an
    /// older connection, or of another person or server, is dropped.
    pub(super) fn take_reply_image_answer(
        &mut self,
        key: String,
        request: u64,
        bytes: Option<Vec<u8>>,
    ) {
        let sent = self.reply_images.sent.get_mut();
        if sent.get(&key) != Some(&request) {
            return;
        }
        sent.remove(&key);
        if let Some(bytes) = bytes {
            self.reply_images.arrived.push_back((key, bytes));
            self.decode_next_reply_image();
        } else {
            self.mark_image_fetch_failed(&key);
            self.send_reply_image_requests();
        }
    }

    /// Decodes the next file on the image thread, not larger than it can show. Only 1 at a time:
    /// a large file needs much more memory while it decodes than after.
    fn decode_next_reply_image(&mut self) {
        if self.reply_images.decoding.is_some() || self.svg_rasters.draws(is_reply_image) {
            return;
        }
        let Some((key, bytes)) = self.reply_images.arrived.pop_front() else {
            return;
        };
        let on_screen = self.reply_image_bytes(|key| self.reply_images.on_screen.contains(key));
        let mut side = if on_screen < BUDGET / 2 { SIDE_PT } else { SMALL_SIDE_PT };
        let svg = (key.to_ascii_lowercase().ends_with(".svg"))
            .then(|| std::str::from_utf8(&bytes).ok())
            .flatten()
            .filter(|source| source.contains("<svg"));
        if let Some([w, h]) = svg.and_then(svg_intrinsic_size_from_source) {
            side = side.min(w.max(h).ceil());
        }
        let svg = svg.map(|source| source.as_bytes().to_vec());
        let limits = ImageLimits::new()
            .with_max_source_side(MAX_SOURCE_SIDE)
            .with_max_source_pixels(MAX_SOURCE_PIXELS)
            .with_stream_animations_over(ANIMATION_BYTES)
            .with_first_frame_only(crate::ui::motion::reduced());
        let cache = self
            .image_cache
            .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
        let image =
            cache.load_resized_with_limits(bytes, [side; 2], SCALE, SurfaceFit::Fit, limits);
        self.reply_images.decoding = Some(Decoding { key, image, svg, natural: None });
        self.trim_reply_images();
    }

    /// An SVG was drawn with the app fonts: it takes the place of the first drawing when it is
    /// ready. Nothing else decodes while its job runs.
    pub(super) fn take_reply_svg(&mut self, key: String, w: u32, h: u32, rgba: Vec<u8>) {
        let natural = self.decoded_images.get(&key).and_then(Image::intrinsic_size);
        let cache = self
            .image_cache
            .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
        let image = cache.rgba(w, h, rgba);
        self.reply_images.decoding = Some(Decoding { key, image, svg: None, natural });
    }

    /// Shows the image that decoded, in place of an older one. Returns whether there was one.
    fn finish_reply_image(&mut self) -> bool {
        if !self.reply_images.decoding.as_ref().is_some_and(|d| d.image.is_ready()) {
            return false;
        }
        let Some(Decoding { key, image, svg, natural }) = self.reply_images.decoding.take() else {
            return false;
        };
        self.drop_reply_image(&key);
        if let Some(err) = image.error() {
            tracing::warn!("The image {key} does not decode: {err}");
            self.mark_image_fetch_failed(&key);
            return true;
        }
        let side = image.size().map_or(1, |[w, h]| w.max(h));
        self.put_image(key.clone(), image);
        if let Some(natural) = natural {
            self.svg_rasters.intrinsic_sizes.insert(key.clone(), natural);
        }
        self.reply_images.away.remove(&key);
        self.reply_images.loaded.push_back(key.clone());
        if let Some(source) = svg {
            self.draw_svg_with_app_fonts(key, source, side);
        }
        true
    }

    /// Removes an image and what is known of it.
    fn drop_reply_image(&mut self, key: &str) {
        self.reply_images.loaded.retain(|k| k != key);
        self.decoded_images.remove(key);
        self.svg_rasters.forget(key);
    }

    fn reply_image_bytes(&self, which: impl Fn(&str) -> bool) -> usize {
        self.reply_images
            .loaded
            .iter()
            .filter(|key| which(key))
            .filter_map(|key| self.decoded_images.get(key))
            .map(Image::decoded_bytes)
            .sum()
    }

    /// Runs with each batch of events: images that are ready, a new connection, a new reply.
    pub(super) fn update_reply_images(&mut self) -> bool {
        let mut changed = false;
        if self.app.connection.is_connected()
            && self.app.connection_id.is_some()
            && self.app.connection_id != self.reply_images.connection
        {
            // What failed or was on its way in the old connection gets another try.
            self.reply_images.connection.clone_from(&self.app.connection_id);
            self.reply_images.queue.get_mut().clear();
            self.reply_images.sent.get_mut().clear();
            let failed = self.image_fetch_failed.len();
            self.image_fetch_failed.retain(|key| !is_reply_image(key));
            let mut asked = self.image_auto_requested.lock().unwrap_or_else(|e| e.into_inner());
            let before = asked.len();
            asked.retain(|key| !is_reply_image(key));
            changed = self.reply_images.waits.take()
                || asked.len() < before
                || self.image_fetch_failed.len() < failed;
            drop(asked);
            self.bring_back_reply_images_on_screen();
        }
        self.see_newest_reply();
        changed |= self.finish_reply_image();
        self.decode_next_reply_image();
        changed |= self.trim_reply_images();
        self.send_reply_image_requests();
        if changed {
            self.reply_images.rev = self.reply_images.rev.wrapping_add(1);
        }
        changed
    }

    /// Lets go of images until the rest fits in [`BUDGET`]: first those of other sessions, then
    /// those that are not on screen, and only then those on screen. Returns whether one went.
    fn trim_reply_images(&mut self) -> bool {
        let limit = match self.reply_images.decoding {
            Some(_) => BUDGET - DECODE_ROOM,
            None => BUDGET,
        };
        let mut changed = false;
        while self.reply_image_bytes(|_| true) > limit {
            let active = self.app.active_session;
            let images = &self.reply_images;
            let next = images
                .loaded
                .iter()
                .filter(|key| self.lightbox_image_key.as_ref() != Some(*key))
                .min_by_key(|key| {
                    if conv_of(key) != active {
                        0
                    } else {
                        1 + usize::from(images.on_screen.contains(*key))
                    }
                })
                .cloned();
            let Some(key) = next else { break };
            let crowded =
                conv_of(&key) == active && self.reply_images.on_screen.contains(&key);
            if let Some(size) = self.image_display_size(&key) {
                self.reply_images.away.insert(key.clone(), Away { size, crowded });
            }
            self.drop_reply_image(&key);
            changed = true;
        }
        changed
    }

    /// The size of an image that was let go to save memory.
    pub(crate) fn reply_image_away(&self, key: &str) -> Option<[u32; 2]> {
        self.reply_images.away.get(key).map(|away| away.size)
    }

    /// An image, or its empty place, comes on screen or leaves it. Returns whether that changes
    /// what the reply shows.
    pub(crate) fn reply_image_on_screen(&mut self, key: &str, on: bool) -> bool {
        let images = &mut *self.reply_images;
        if on {
            images.on_screen.insert(key.to_owned());
            return images.away.get(key).is_some_and(|away| !away.crowded)
                && self.bring_back_reply_image(key);
        }
        images.on_screen.remove(key);
        if let Some(away) = images.away.get_mut(key) {
            away.crowded = false;
        }
        if let Some(at) = images.loaded.iter().position(|k| k == key)
            && let Some(key) = images.loaded.remove(at)
        {
            images.loaded.push_back(key);
        }
        false
    }

    /// Asks again for the images whose empty places are on screen: a request that ended with the
    /// old connection does not come again by itself.
    fn bring_back_reply_images_on_screen(&mut self) {
        let images = &self.reply_images;
        let empty: Vec<String> = images
            .on_screen
            .iter()
            .filter(|key| images.away.get(*key).is_some_and(|away| !away.crowded))
            .cloned()
            .collect();
        for key in empty {
            self.bring_back_reply_image(&key);
        }
    }

    /// Asks again for an image that was let go. Its place stays until it is there.
    pub(crate) fn bring_back_reply_image(&mut self, key: &str) -> bool {
        let Some((conv, path)) = key
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once(':'))
            .and_then(|(conv, path)| Some((conv.parse().ok()?, path)))
        else {
            return false;
        };
        self.request_reply_image(conv, path)
    }

    /// A new reply can show a file that an earlier reply showed, with other content now. The old
    /// picture stays until the new one is there.
    fn see_newest_reply(&mut self) {
        let newest = self
            .app
            .active_room()
            .and_then(|room| Some((room.header.id, *room.order.last()?)));
        let before = std::mem::replace(&mut self.reply_images.newest, newest);
        if newest.map(|n| n.0) != before.map(|b| b.0) {
            self.leave_reply_images(newest.map(|n| n.0));
        }
        let (Some((conv, id)), Some((old_conv, old_id))) = (newest, before) else {
            return;
        };
        if conv != old_conv || id <= old_id {
            return;
        }
        let Some(room) = self.app.active_room() else { return };
        let mut again = HashSet::new();
        for entry in room.order.iter().rev().take_while(|id| **id > old_id) {
            let Some(ClientEntry::Assistant { blocks, .. }) = room.entries.get(entry) else {
                continue;
            };
            for block in blocks {
                if let ClientBlock::Text { text } = block {
                    again.extend(crate::ui::markdown::image_files(text));
                }
            }
        }
        for path in again {
            let key = reply_image_key(conv, &path);
            self.image_fetch_failed.remove(&key);
            if self.decoded_images.contains_key(&key) {
                self.ask_for_reply_image(conv, &path, false);
            }
        }
    }

    /// Another session is open: the files that only the old one waits for are not asked for.
    fn leave_reply_images(&mut self, open: Option<ConversationId>) {
        self.reply_images.on_screen.retain(|key| conv_of(key) == open);
        let mut asked = self.image_auto_requested.lock().unwrap_or_else(|e| e.into_inner());
        self.reply_images.queue.get_mut().retain(|(conv, path)| {
            let stays = Some(*conv) == open;
            if !stays {
                asked.remove(&reply_image_key(*conv, path));
            }
            stays
        });
        drop(asked);
        self.reply_images.rev = self.reply_images.rev.wrapping_add(1);
    }

    /// The way of an image from the server's answer to the screen, without the server.
    #[cfg(test)]
    pub(crate) fn show_reply_image_for_test(&mut self, key: &str, bytes: Vec<u8>) {
        self.reply_images.sent.get_mut().insert(key.to_owned(), 0);
        self.take_reply_image_answer(key.to_owned(), 0, Some(bytes));
        if let Some(decoding) = &self.reply_images.decoding {
            let _ = decoding.image.wait();
        }
        self.update_reply_images();
    }

    /// Lets go of an image, as when there is no room for it.
    #[cfg(test)]
    pub(crate) fn let_go_of_reply_image_for_test(&mut self, key: &str) {
        let size = self.image_display_size(key).unwrap();
        self.reply_images.away.insert(key.to_owned(), Away { size, crowded: false });
        self.drop_reply_image(key);
    }

    /// After a change of the server or the person.
    pub(super) fn reset_reply_images(&mut self) {
        let rev = self.reply_images.rev.wrapping_add(1);
        let requests = self.reply_images.requests.clone();
        *self.reply_images = ReplyImages { rev, requests, ..Default::default() };
    }
}

#[cfg(test)]
#[path = "reply_images_tests.rs"]
mod tests;
