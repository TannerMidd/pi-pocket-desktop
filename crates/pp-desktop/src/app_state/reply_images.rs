//! The images in Pi's replies (`![alt](path)`): asked from the server, drawn small enough for
//! the memory, and let go when there are too many.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::Arc;

use pp_protocol::types::{ClientBlock, ClientEntry, ConversationId};
use rune::{Image, ImageCache, ImageLimits, SurfaceFit};

use super::DesktopState;
use crate::worker::BackendCommand;

const PREFIX: &str = "reply:";
/// An image is kept at 2,048 pixels on its long side: sharp in the text and in the large view.
const SIDE_PT: f32 = 1024.0;
/// The long side when the open session alone uses [`BUDGET`].
const SMALL_SIDE_PT: f32 = 400.0;
const SCALE: f32 = 2.0;
/// The most memory that decoded reply images use before older sessions let go of theirs.
const BUDGET: usize = 256 * 1024 * 1024;
/// An animation with more bytes than this keeps only 2 frames in memory.
const ANIMATION_BYTES: u64 = 24 * 1024 * 1024;
/// The largest side of a file that is decoded at all.
const MAX_SOURCE_SIDE: u32 = 16_384;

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

#[derive(Default)]
pub struct ReplyImages {
    /// Counts each change of what the replies can show; the memo of a reply with images reads it.
    pub(crate) rev: u64,
    /// Keys whose image decodes now.
    pending: Vec<String>,
    /// Keys in the order they came.
    loaded: VecDeque<String>,
    connected: bool,
    /// A reply on screen asked for an image while there was no connection.
    waits: Cell<bool>,
    /// The open session and its last entry, to see a new reply.
    newest: Option<(ConversationId, u64)>,
}

impl DesktopState {
    /// Asks the server for the file of a reply's image, 1 time. Only for the open session and
    /// while the server answers: other places show what is already there. Returns whether it comes.
    pub(crate) fn request_reply_image(&self, conv: ConversationId, path: &str) -> bool {
        if self.app.demo_mode || self.app.active_session != Some(conv) {
            return false;
        }
        if !self.reply_images.connected {
            self.reply_images.waits.set(true);
            return false;
        }
        let Some(tx) = &self.cmd_tx else { return false };
        let first = self
            .image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(reply_image_key(conv, path));
        if first {
            let _ = tx.send(BackendCommand::FetchReplyImage {
                conv_id: conv,
                path: path.to_owned(),
            });
        }
        true
    }

    /// Decodes a reply's image on the image thread, not larger than it can show.
    pub(crate) fn cache_reply_image(&mut self, key: String, bytes: Vec<u8>) {
        if key.to_ascii_lowercase().ends_with(".svg")
            && let Ok(svg) = std::str::from_utf8(&bytes)
            && svg.contains("<svg")
        {
            self.decoded_images.remove(&key);
            self.preview_svg(key.clone(), svg);
        } else {
            let active = self.app.active_session;
            let used = self.reply_image_bytes(|key| conv_of(key) == active);
            let side = if used < BUDGET { SIDE_PT } else { SMALL_SIDE_PT };
            let limits = ImageLimits::new()
                .with_max_source_side(MAX_SOURCE_SIDE)
                .with_stream_animations_over(ANIMATION_BYTES)
                .with_first_frame_only(crate::ui::motion::reduced());
            let cache = self
                .image_cache
                .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
            let image =
                cache.load_resized_with_limits(bytes, [side; 2], SCALE, SurfaceFit::Fit, limits);
            self.put_image(key.clone(), image);
        }
        self.reply_images.loaded.retain(|k| *k != key);
        self.reply_images.loaded.push_back(key.clone());
        if !self.reply_images.pending.contains(&key) {
            self.reply_images.pending.push(key);
        }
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
        let connected = self.app.connection_id.is_some();
        let mut changed = false;
        if connected != self.reply_images.connected {
            self.reply_images.connected = connected;
            if connected {
                // What failed without the server gets another try.
                self.image_fetch_failed.retain(|key| !is_reply_image(key));
                let mut asked =
                    self.image_auto_requested.lock().unwrap_or_else(|e| e.into_inner());
                let before = asked.len();
                asked.retain(|key| !is_reply_image(key));
                changed = self.reply_images.waits.take() || asked.len() < before;
            }
            self.reply_images.rev = self.reply_images.rev.wrapping_add(1);
        }
        self.refresh_images_of_new_reply();

        let pending = std::mem::take(&mut self.reply_images.pending);
        for key in pending {
            match self.decoded_images.get(&key) {
                Some(image) if !image.is_ready() => self.reply_images.pending.push(key),
                Some(image) => {
                    if let Some(err) = image.error() {
                        tracing::warn!("The image {key} does not decode: {err}");
                    }
                    changed = true;
                }
                None => {}
            }
        }
        if changed {
            self.trim_reply_images();
            self.reply_images.rev = self.reply_images.rev.wrapping_add(1);
        }
        changed
    }

    /// Lets go of the oldest images of the sessions that are not open, above [`BUDGET`].
    fn trim_reply_images(&mut self) {
        let mut used = self.reply_image_bytes(|_| true);
        while used > BUDGET {
            let active = self.app.active_session;
            let Some(at) = self.reply_images.loaded.iter().position(|key| conv_of(key) != active)
            else {
                return;
            };
            if let Some(key) = self.reply_images.loaded.remove(at)
                && let Some(image) = self.decoded_images.remove(&key)
            {
                used = used.saturating_sub(image.decoded_bytes());
            }
        }
    }

    /// A new reply can show a file that an earlier reply showed, with other content now. The old
    /// picture stays until the new one is there.
    fn refresh_images_of_new_reply(&mut self) {
        let newest = self
            .app
            .active_room()
            .and_then(|room| Some((room.header.id, *room.order.last()?)));
        let before = std::mem::replace(&mut self.reply_images.newest, newest);
        let (Some((conv, id)), Some((old_conv, old_id))) = (newest, before) else {
            return;
        };
        if conv != old_conv || id <= old_id {
            return;
        }
        let Some(room) = self.app.active_room() else { return };
        let mut again = Vec::new();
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
            let known = self.decoded_images.contains_key(&key)
                && !self.reply_images.pending.contains(&key);
            if known {
                self.send_command(BackendCommand::FetchReplyImage { conv_id: conv, path });
            }
        }
    }

    /// After a change of the server.
    pub(super) fn reset_reply_images(&mut self) {
        let rev = self.reply_images.rev.wrapping_add(1);
        *self.reply_images = ReplyImages { rev, ..Default::default() };
    }
}

#[cfg(test)]
#[path = "reply_images_tests.rs"]
mod tests;
