//! Image cache, entry and file image fetches.

use std::sync::Arc;

use pp_protocol::types::{ClientEntry, ConversationId};
use rune::{ImageCache, Waker};

use crate::worker::BackendCommand;

use super::DesktopState;

impl DesktopState {
    /// Initializes the Rune off-thread [`ImageCache`] with the window waker callback.
    pub fn init_image_cache(&mut self, waker: Waker) {
        self.image_cache = Some(ImageCache::new(waker));
    }

    /// Submits raw encoded image bytes (PNG/JPEG/WebP/GIF/SVG) to [`ImageCache`] for off-thread decoding.
    pub fn cache_image_bytes(&mut self, key: String, bytes: Vec<u8>) {
        let cache = self
            .image_cache
            .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
        let img = cache.load(bytes);
        self.decoded_images.insert(key.clone(), img);
        self.image_requests_inflight.remove(&key);
    }

    /// Ensures an entry attachment image is fetched and decoded off-thread (deduplicated).
    pub fn ensure_entry_image(&mut self, conv_id: ConversationId, entry_id: u64, index: usize) {
        let key = format!("entry:{conv_id}:{entry_id}:{index}");
        if self.decoded_images.contains_key(&key) || !self.image_requests_inflight.insert(key) {
            return;
        }
        self.send_command(BackendCommand::FetchEntryImage {
            conv_id,
            entry_id,
            index,
        });
    }

    /// Scans the latest 12 entries in `room.entries` and prefetches up to 4 attachment images per
    /// entry so visible transcript images decode smoothly without requiring manual clicks.
    pub fn prefetch_visible_entry_images(&mut self, conv_id: ConversationId) {
        if self.app.demo_mode {
            return;
        }
        let to_fetch: Vec<(u64, usize)> = {
            let Some(room) = self.app.rooms.get(&conv_id) else {
                return;
            };
            let mut items = Vec::new();
            if !room.order.is_empty() {
                for entry_id in room.order.iter().rev().take(12) {
                    if let Some(entry) = room.entries.get(entry_id) {
                        let count = match entry {
                            ClientEntry::User { images, .. } => *images,
                            ClientEntry::ToolResult { images, .. } => images.unwrap_or(0),
                            _ => 0,
                        };
                        if count > 0 {
                            items.push((entry.id(), (count as usize).min(4)));
                        }
                    }
                }
            } else {
                let mut ids: Vec<u64> = room.entries.keys().copied().collect();
                ids.sort_unstable();
                for entry_id in ids.into_iter().rev().take(12) {
                    if let Some(entry) = room.entries.get(&entry_id) {
                        let count = match entry {
                            ClientEntry::User { images, .. } => *images,
                            ClientEntry::ToolResult { images, .. } => images.unwrap_or(0),
                            _ => 0,
                        };
                        if count > 0 {
                            items.push((entry.id(), (count as usize).min(4)));
                        }
                    }
                }
            }
            items
        };

        for (entry_id, count) in to_fetch {
            for idx in 0..count {
                self.ensure_entry_image(conv_id, entry_id, idx);
            }
        }
    }

    /// Ensures a workspace image file is fetched and decoded off-thread (deduplicated).
    pub fn ensure_file_image(&mut self, conv_id: ConversationId, path: &str) {
        let key = format!("file:{conv_id}:{path}");
        if self.decoded_images.contains_key(&key) || !self.image_requests_inflight.insert(key) {
            return;
        }
        self.send_command(BackendCommand::FetchFileImage {
            conv_id,
            path: path.to_string(),
        });
    }
}
