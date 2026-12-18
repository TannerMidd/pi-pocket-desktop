//! Image cache, entry and file image fetches.

use std::sync::Arc;

use pp_protocol::types::{ClientEntry, ConversationId};
use rune::{ImageCache, Waker};

use crate::worker::BackendCommand;

use super::DesktopState;

const ATTACHMENTS_HEADING: &str = "\n\nAttached files (saved on the server):\n";
const ATTACHMENTS_HEADING_BARE: &str = "Attached files (saved on the server):\n";

impl DesktopState {
    /// Initializes the Rune off-thread [`ImageCache`] with the window waker callback.
    pub fn init_image_cache(&mut self, waker: Waker) {
        self.image_cache = Some(ImageCache::new(waker));
    }

    /// Submits raw encoded image bytes (PNG/JPEG/WebP/GIF/SVG) to [`ImageCache`] for off-thread decoding.
    ///
    /// In the real app, `main.rs` always calls [`Self::init_image_cache`] with the live Rune window
    /// waker before the backend worker starts or any events arrive. The no-op fallback below is
    /// only a safety net for headless unit tests that construct `DesktopState` directly (X-38).
    pub fn cache_image_bytes(&mut self, key: String, bytes: Vec<u8>) {
        let cache = self
            .image_cache
            .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
        let img = cache.load(bytes);
        self.decoded_images.insert(key.clone(), img);
        self.image_requests_inflight.remove(&key);
        self.image_fetch_failed.remove(&key);
        self.image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        self.bump_image_memo_revs(&key);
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
        }
    }

    /// Ensures an entry attachment image is fetched and decoded off-thread (deduplicated).
    pub fn ensure_entry_image(&mut self, conv_id: ConversationId, entry_id: u64, index: usize) {
        let key = format!("entry:{conv_id}:{entry_id}:{index}");
        self.image_fetch_failed.remove(&key);
        self.image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        if self.decoded_images.contains_key(&key) || !self.image_requests_inflight.insert(key) {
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
    /// and keys already in flight or auto-requested.
    pub fn request_entry_image(&self, conv_id: ConversationId, entry_id: u64, index: usize) {
        if self.app.demo_mode {
            return;
        }
        let Some(tx) = &self.cmd_tx else {
            return;
        };
        let key = format!("entry:{conv_id}:{entry_id}:{index}");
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
                self.ensure_entry_image(conv_id, entry_id, idx);
            }
        }
    }

    /// Ensures a workspace image file is fetched and decoded off-thread (deduplicated).
    pub fn ensure_file_image(&mut self, conv_id: ConversationId, path: &str) {
        let key = format!("file:{conv_id}:{path}");
        self.image_fetch_failed.remove(&key);
        self.image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        if self.decoded_images.contains_key(&key) || !self.image_requests_inflight.insert(key) {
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
}
