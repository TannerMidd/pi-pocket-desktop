//! UI-thread cache. Reads through shared view state update recency; memo probes do not.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::Waker;
use rune::task::Reply;

use super::{Image, SvgPixels};

const IMAGE_BYTES: u64 = 128 * 1024 * 1024;
// Also bound tiny images, failed decodes and their keys.
const MAX_IMAGES: usize = 512;
const MAX_JOBS: usize = 2;

/// Each worker holds one strong reference beyond the cache's own reference.
/// A dropped Rune reply suppresses its wake, but must not strand the next preview.
pub(super) struct SvgWorker {
    active: Option<Arc<AtomicU64>>,
    source: String,
    wake: Option<Waker>,
}

impl SvgWorker {
    pub(super) fn rasterize(self) -> SvgResult {
        let pixels = super::rasterize_svg_with_app_fonts(self.source.as_bytes())?;
        Ok((pixels, super::svg_intrinsic_size_from_source(&self.source)))
    }
}

impl Drop for SvgWorker {
    fn drop(&mut self) {
        let bytes = self.source.len() as u64;
        drop(std::mem::take(&mut self.source));
        if let Some(active) = self.active.take() {
            active.fetch_sub(bytes, Ordering::Relaxed);
            drop(active);
        }
        // Release the slot before signalling. Rune separately wakes after publishing a live reply.
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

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
    // Eviction drops replies and queued work. Running workers retain their source
    // charge across eviction and server changes until their slot is released.
    pub(super) queued: VecDeque<(String, String)>,
    pub(super) jobs: Vec<(String, Reply<SvgResult>)>,
    source_bytes: u64,
    active_sources: Arc<AtomicU64>,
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
            active_sources: Arc::default(),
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

// Rune reports only materialized mips. Reserve through 1x1, including thin images
// whose mip tail can approach the size of the base. Match Rune's floor-halving.
fn mip_tail_bytes([mut w, mut h]: [u32; 2]) -> u64 {
    let mut bytes = 0u64;
    while w > 1 || h > 1 {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        bytes = bytes.saturating_add(rgba_bytes([w, h]));
    }
    bytes
}

fn decoded_cost(image: &Image, size: [u32; 2]) -> u64 {
    let retained = image.decoded_bytes() as u64;
    let base = rgba_bytes(size);
    let tail = mip_tail_bytes(size);
    if image.is_animated() {
        // Some frames may already have mips. Prefer overcharging to missing lazy frames.
        retained
            .max(base)
            .saturating_add(tail.saturating_mul(image.frame_count() as u64))
    } else {
        retained.max(base.saturating_add(tail))
    }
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
            active_sources: Arc::clone(&self.active_sources),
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

    pub(super) fn pop_svg(&mut self, wake: Option<&Waker>) -> Option<(String, SvgWorker)> {
        if self.jobs.len() >= MAX_JOBS || Arc::strong_count(&self.active_sources) > MAX_JOBS {
            return None;
        }
        let (key, source) = self.queued.pop_front()?;
        let bytes = source.len() as u64;
        self.source_bytes -= bytes;
        self.active_sources.fetch_add(bytes, Ordering::Relaxed);
        Some((
            key,
            SvgWorker {
                active: Some(Arc::clone(&self.active_sources)),
                source,
                wake: wake.cloned(),
            },
        ))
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
        let total = self
            .bytes
            .saturating_add(self.source_bytes)
            .saturating_add(self.active_sources.load(Ordering::Relaxed));
        if total <= self.budget && self.len() <= MAX_IMAGES {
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
            budget: 20,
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
        assert_eq!(images.bytes, 20);
        assert_eq!(images.len(), 2);
        images.insert("entry:1:1:0".into(), rgba(&cache, 3));
        assert_eq!(images.len(), 1);
        assert!(!images.was_evicted("entry:1:1:0"));
    }

    #[test]
    fn svg_eviction_removes_dimensions_and_invalidates_the_owning_row() {
        let mut st = DesktopState::new(None, None);
        st.app.rooms.insert(7, RoomState::default());
        let cache = ImageCache::new(Arc::new(|| {}));
        let key = "entry:7:9:0";
        st.decoded_images.budget = 12;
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
    fn lazy_mips_reserve_through_the_last_pixel() {
        assert_eq!(mip_tail_bytes([1, 1]), 0);
        assert_eq!(mip_tail_bytes([8, 1]), (4 + 2 + 1) * 4);
        assert_eq!(mip_tail_bytes([5, 7]), (2 * 3 + 1) * 4);
        let cache = ImageCache::new(Arc::new(|| {}));
        let image = rgba(&cache, 8);
        assert!(decoded_cost(&image, [8, 1]) >= 15 * 4);
    }

    #[test]
    fn abandoned_worker_releases_source_and_wakes_a_full_queue_after_server_switch() {
        use std::sync::mpsc;
        use std::time::Duration;

        let mut st = DesktopState::new(None, None);
        let (wake_tx, wake_rx) = mpsc::channel();
        let slots = Arc::downgrade(&st.decoded_images.active_sources);
        let wake: Waker = Arc::new(move || {
            let _ = wake_tx.send(slots.strong_count());
        });
        let (release, wait) = mpsc::channel();
        let images = &mut st.decoded_images;
        images.queue_svg("old".into(), "abcd");
        images.queue_svg("other".into(), "efgh");
        let (key, worker) = images.pop_svg(Some(&wake)).unwrap();
        let (_, other) = images.pop_svg(None).unwrap();
        let reply = rune::task::spawn_reply("abandoned-svg", Some(wake), move || {
            let _ = wait.recv();
            drop(worker);
            Err("discarded".into())
        })
        .unwrap();
        images.jobs.push((key, reply));
        st.forget_server_scope();
        let images = &mut st.decoded_images;
        assert_eq!(images.active_sources.load(Ordering::Relaxed), 8);
        let cache = ImageCache::new(Arc::new(|| {}));
        images.budget = 8;
        images.insert("victim".into(), rgba(&cache, 1));
        assert!(!images.contains_key("victim"));
        images.budget = IMAGE_BYTES;
        images.insert("new".into(), rgba(&cache, 1));
        images.queue_svg("new".into(), "<svg/>");
        st.start_svg_rasters();
        assert_eq!(st.decoded_images.queued.len(), 1);
        release.send(()).unwrap();
        assert_eq!(wake_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 2);
        assert_eq!(st.decoded_images.active_sources.load(Ordering::Relaxed), 4);
        st.finish_svg_rasters();
        assert!(st.decoded_images.queued.is_empty());
        assert_eq!(st.decoded_images.jobs[0].0, "new");
        drop(other);
    }

    #[test]
    fn retry_decodes_identical_bytes_with_failed_handle_still_live() {
        let mut st = DesktopState::new(None, None);
        let key = "entry:7:9:0";
        let bytes = b"not an image";
        st.cache_image_bytes(key.into(), bytes.to_vec());
        let old = st.decoded_images[key].clone();
        let old_error = old.wait().unwrap_err();

        assert!(st.begin_image_retry(key));
        assert!(!st.decoded_images.contains_key(key));
        st.cache_image_bytes(key.into(), bytes.to_vec());
        let retry = &st.decoded_images[key];
        assert_eq!(retry.id(), old.id());
        // The payload ID is stable, but a new decode owns a distinct error.
        assert!(!std::ptr::eq(old_error, retry.wait().unwrap_err()));
    }

    #[test]
    fn prefetch_skips_failures_and_evictions_until_explicit_retry() {
        use super::super::{BackendCommand, ClientEntry};

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        let mut room = RoomState::default();
        room.entries.insert(
            9,
            ClientEntry::User {
                id: 9,
                text: String::new(),
                images: 4,
                from: None,
                files: None,
                at: None,
                presentation: None,
            },
        );
        st.app.rooms.insert(7, room);
        let cache = ImageCache::new(Arc::new(|| {}));
        st.decoded_images.budget = 4;
        st.cache_image_bytes("entry:7:9:0".into(), vec![0; 5]);
        st.mark_image_fetch_failed("entry:7:9:1");
        st.decoded_images
            .insert("entry:7:9:2".into(), rgba(&cache, 1));
        st.decoded_images
            .insert("replacement".into(), rgba(&cache, 1));
        assert!(st.decoded_images.was_evicted("entry:7:9:2"));
        for _ in 0..2 {
            st.prefetch_visible_entry_images(7);
            for index in 0..4 {
                st.request_entry_image(7, 9, index);
            }
        }
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendCommand::FetchEntryImage { index: 3, .. })
        ));
        assert!(rx.try_recv().is_err());
        assert!(st.image_fetch_failed.contains("entry:7:9:0"));
        for index in 0..4 {
            st.ensure_entry_image(7, 9, index);
        }
        st.prefetch_visible_entry_images(7);
        for expected in 0..3 {
            assert!(
                matches!(rx.try_recv(), Ok(BackendCommand::FetchEntryImage { index, .. }) if index == expected)
            );
        }
        assert!(rx.try_recv().is_err());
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
