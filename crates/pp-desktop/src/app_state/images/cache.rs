//! UI-thread cache. Reads through shared view state update recency; memo probes do not.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};

use rune::task::Reply;

use super::{Image, SvgPixels};

const IMAGE_BYTES: u64 = 128 * 1024 * 1024;
// Also bound tiny images, failed decodes and their keys.
const MAX_IMAGES: usize = 512;

pub(super) type SvgResult = Result<(SvgPixels, Option<[f32; 2]>), String>;

struct CachedImage {
    image: Image,
    used: Cell<u64>,
    bytes: u64,
    drawn: bool,
    intrinsic: Option<[f32; 2]>,
}

pub struct DecodedImages {
    entries: HashMap<String, CachedImage>,
    clock: Cell<u64>,
    bytes: u64,
    budget: u64,
    pending: Vec<String>,
    // Keep replies and source bytes in the same scope as the handles. Removing a key
    // also drops its work, even if the next server uses exactly the same key.
    pub(super) queued: VecDeque<(String, String)>,
    pub(super) jobs: Vec<(String, Reply<SvgResult>)>,
    source_bytes: u64,
    drawn: usize,
    evicted: VecDeque<String>,
}

impl Default for DecodedImages {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            clock: Cell::default(),
            bytes: 0,
            budget: IMAGE_BYTES,
            pending: Vec::new(),
            queued: VecDeque::new(),
            jobs: Vec::new(),
            source_bytes: 0,
            drawn: 0,
            evicted: VecDeque::new(),
        }
    }
}

fn rgba_bytes([w, h]: [u32; 2]) -> u64 {
    (u64::from(w) * u64::from(h))
        .saturating_mul(4)
        .min(IMAGE_BYTES + 1)
}

// Rune can retain extra animation frames and mip levels. Charge each handle conservatively,
// even for content-deduplicated images, and never less than its displayed RGBA raster.
fn decoded_cost(image: &Image, size: [u32; 2]) -> u64 {
    let retained = image.decoded_bytes() as u64;
    retained.max(rgba_bytes(size))
}

impl DecodedImages {
    fn tick(&self) -> u64 {
        let next = self.clock.get().wrapping_add(1);
        self.clock.set(next);
        next
    }

    pub fn get(&self, key: &str) -> Option<&Image> {
        let entry = self.entries.get(key)?;
        entry.used.set(self.tick());
        Some(&entry.image)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        *self = Self {
            budget: self.budget,
            ..Self::default()
        };
    }

    pub(super) fn drawn(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(|entry| entry.drawn)
    }

    pub(super) fn drawn_count(&self) -> usize {
        self.drawn
    }

    pub(super) fn intrinsic(&self, key: &str) -> Option<[f32; 2]> {
        self.entries.get(key)?.intrinsic
    }

    pub(super) fn queue_svg(&mut self, key: String, source: &str) {
        self.source_bytes += source.len() as u64;
        self.queued.push_back((key, source.to_owned()));
    }

    pub(super) fn pop_svg(&mut self) -> Option<(String, String)> {
        let (key, source) = self.queued.pop_front()?;
        self.source_bytes -= source.len() as u64;
        Some((key, source))
    }

    pub fn remove(&mut self, key: &str) -> Option<Image> {
        let entry = self.entries.remove(key)?;
        self.bytes -= entry.bytes;
        self.drawn -= usize::from(entry.drawn);
        self.pending.retain(|k| k != key);
        self.jobs.retain(|(k, _)| k != key);
        self.queued.retain(|(k, source)| {
            if k == key {
                self.source_bytes -= source.len() as u64;
            }
            k != key
        });
        Some(entry.image)
    }

    // Direct RGBA fixture insertion. Production uses store() and invalidates evicted rows.
    #[cfg(test)]
    pub fn insert(&mut self, key: String, image: Image) {
        self.store(key, image, 0, false, None);
        while self.evict_one().is_some() {}
    }

    pub(super) fn store(
        &mut self,
        key: String,
        image: Image,
        encoded_bytes: u64,
        drawn: bool,
        intrinsic: Option<[f32; 2]>,
    ) {
        self.remove(&key);
        if key.starts_with("entry:") || key.starts_with("file:") {
            self.evicted.retain(|k| k != &key);
        }
        // Rune loads asynchronously. Reserve the encoded size until it publishes dimensions.
        let bytes = if let Some(size) = image.size() {
            decoded_cost(&image, size)
        } else {
            self.pending.push(key.clone());
            encoded_bytes
        };
        self.bytes = self.bytes.saturating_add(bytes);
        self.drawn += usize::from(drawn);
        let used = Cell::new(self.tick());
        self.entries.insert(
            key,
            CachedImage {
                image,
                used,
                bytes,
                drawn,
                intrinsic,
            },
        );
    }

    pub(super) fn refresh(&mut self) -> Vec<String> {
        let mut changed = Vec::new();
        self.pending.retain(|key| {
            let entry = self.entries.get_mut(key).expect("pending image");
            let bytes = if let Some(size) = entry.image.size() {
                decoded_cost(&entry.image, size)
            } else if entry.image.error().is_some() {
                0
            } else {
                return true;
            };
            self.bytes = (self.bytes - entry.bytes).saturating_add(bytes);
            entry.bytes = bytes;
            changed.push(key.clone());
            false
        });
        changed
    }

    pub(super) fn can_submit(&self, bytes: usize) -> bool {
        (bytes as u64) <= self.budget
    }

    pub(super) fn oversized(&self, key: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|entry| entry.bytes > self.budget)
    }

    pub(super) fn evict_one(&mut self) -> Option<String> {
        if self.bytes.saturating_add(self.source_bytes) <= self.budget && self.len() <= MAX_IMAGES {
            return None;
        }
        let key = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.used.get())?
            .0
            .clone();
        self.remove(&key);
        if key.starts_with("entry:") || key.starts_with("file:") {
            // Mounted transcript rows must not continuously refetch one another's victims.
            if self.evicted.len() == MAX_IMAGES {
                self.evicted.pop_front();
            }
            self.evicted.push_back(key.clone());
        }
        Some(key)
    }

    pub fn was_evicted(&self, key: &str) -> bool {
        self.evicted.iter().any(|k| k == key)
    }
}

#[cfg(test)]
impl std::ops::Index<&str> for DecodedImages {
    type Output = Image;

    fn index(&self, key: &str) -> &Image {
        self.get(key).expect("cached image")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pp_state::RoomState;
    use rune::ImageCache;

    use super::super::DesktopState;
    use super::*;

    fn rgba(cache: &ImageCache, width: u32) -> Image {
        let img = cache.rgba(width, 1, vec![255; width as usize * 4]);
        assert_eq!(img.wait().unwrap(), [width, 1]);
        img
    }

    #[test]
    fn byte_lru_touches_reads_not_memo_probes_and_replaces_in_place() {
        let cache = ImageCache::new(Arc::new(|| {}));
        let mut images = DecodedImages {
            budget: 16,
            ..Default::default()
        };
        images.insert("a".into(), rgba(&cache, 1));
        images.insert("entry:1:1:0".into(), rgba(&cache, 3));
        assert!(images.get("a").is_some());
        assert!(images.contains_key("entry:1:1:0"));
        images.insert("c".into(), rgba(&cache, 1));
        assert!(images.was_evicted("entry:1:1:0"));
        assert_eq!(images.bytes, 8);
        images.insert("a".into(), rgba(&cache, 3));
        assert_eq!(images.bytes, 16);
        assert_eq!(images.len(), 2);
        images.insert("entry:1:1:0".into(), rgba(&cache, 4));
        assert_eq!(images.len(), 1);
        assert!(!images.was_evicted("entry:1:1:0"));
    }

    #[test]
    fn svg_eviction_removes_dimensions_and_invalidates_the_owning_row() {
        let mut st = DesktopState::new(None, None);
        st.app.rooms.insert(7, RoomState::default());
        let cache = ImageCache::new(Arc::new(|| {}));
        let key = "entry:7:9:0";
        st.decoded_images.budget = 8;
        st.decoded_images
            .store(key.into(), rgba(&cache, 2), 0, true, Some([1.0, 1.0]));
        assert_eq!(st.image_display_size(key), Some([1, 1]));
        st.decoded_images
            .store("b".into(), rgba(&cache, 1), 0, false, None);
        st.trim_images();
        assert_eq!(st.svg_rasters_drawn_count(), 0);
        assert_eq!(st.image_display_size(key), None);
        assert_eq!(st.app.rooms[&7].entry_revs[&9], 1);
        assert!(st.app.rooms[&7].entries_rev > 0);
        st.decoded_images
            .store("big".into(), rgba(&cache, 3), 0, false, None);
        st.image_changed("big");
        assert!(st.image_fetch_failed.contains("big"));
        assert_eq!(st.decoded_images.bytes, 4);
    }

    #[test]
    fn switching_server_drops_pending_svg_work_and_old_replies() {
        let mut st = DesktopState::new(None, None);
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"/>"#;
        for i in 0..3 {
            st.preview_svg(format!("svg:{i}"), svg);
        }
        assert_eq!(st.decoded_images.jobs.len(), 2);
        assert_eq!(st.decoded_images.queued.len(), 1);
        st.forget_server_scope();
        assert!(st.decoded_images.jobs.is_empty());
        assert!(st.decoded_images.queued.is_empty());
        assert_eq!(st.decoded_images.bytes, 0);
        assert!(!st.finish_svg_rasters());
        assert_eq!(st.decoded_images.len(), 0);
    }

    #[test]
    fn thumbnails_do_not_downsample_lightbox_images() {
        let mut st = DesktopState::new(None, None);
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="384" height="128"/>"#;
        for key in ["upload:1", "avatar:u:2", "entry:1:1:0"] {
            st.cache_image_bytes(key.into(), svg.to_vec());
            let size = st.decoded_images[key].wait().unwrap();
            if key.starts_with("entry:") {
                assert_eq!(size, [768, 256]);
            } else {
                assert_eq!(size, [192, 64]);
            }
        }
    }

    #[test]
    fn poll_charges_actual_pixels_instead_of_encoded_length() {
        let mut st = DesktopState::new(None, None);
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16"><rect width="32" height="16"/></svg>"#;
        st.cache_image_bytes("test".into(), svg.to_vec());
        let size = st.decoded_images.get("test").unwrap().wait().unwrap();
        st.finish_image_decodes();
        assert_eq!(
            st.decoded_images.bytes,
            decoded_cost(&st.decoded_images["test"], size)
        );
        assert!(st.decoded_images.bytes >= rgba_bytes(size));
        assert!(st.decoded_images.pending.is_empty());
        assert!(!st.finish_image_decodes());
    }
}
