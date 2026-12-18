//! Changes panel state helpers: diff layout preference (`Auto` / `Unified` / `Split`)
//! and patch-fingerprint-keyed viewed tracking (P-206, P-207).

use std::collections::HashSet;

use pp_protocol::types::{ChangesResponse, ConversationId};

use crate::AppState;

/// Minimum inspector width in logical points at which `DiffLayout::Auto` shows a split diff.
pub const DIFF_AUTO_SPLIT_WIDTH: f32 = 900.0;

/// User preference for how diffs lay out (`Auto` splits when wide, matching `web/diff.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffLayout {
    #[default]
    Auto,
    Unified,
    Split,
}

impl DiffLayout {
    /// Returns `true` when diffs should render side-by-side at `inspector_width`.
    #[inline]
    pub fn is_split(self, inspector_width: f32) -> bool {
        match self {
            Self::Auto => inspector_width >= DIFF_AUTO_SPLIT_WIDTH,
            Self::Unified => false,
            Self::Split => true,
        }
    }

    /// Steps through layouts in the same cycle as `web/diff.js` (`auto -> split -> unified -> auto`).
    #[inline]
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Split,
            Self::Split => Self::Unified,
            Self::Unified => Self::Auto,
        }
    }

    /// Human-readable label shown in the toolbar layout switch.
    #[inline]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Unified => "Unified",
            Self::Split => "Split",
        }
    }
}

/// Deterministic 64-bit FNV-1a fingerprint of a unified diff patch (16 lowercase hex chars).
///
/// Stable across processes so a future prefs persistence layer (T-17) can save and match
/// viewed keys across restarts without hash-seed drift.
pub fn diff_patch_hash(patch: &str) -> String {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = FNV_OFFSET;
    for &byte in patch.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

/// Viewed-set key combining conversation id, file path, and patch fingerprint (`P-207`).
pub fn diff_viewed_key(cid: ConversationId, path: &str, patch_hash: &str) -> String {
    format!("{cid}:{path}@{patch_hash}")
}

/// Key prefix matching any patch-hash viewed entry for `(cid, path)`.
pub fn diff_viewed_prefix(cid: ConversationId, path: &str) -> String {
    format!("{cid}:{path}@")
}

impl AppState {
    /// Returns the known patch fingerprint for `(cid, path)` if that file's diff has been loaded.
    pub fn diff_patch_hash_for(&self, cid: ConversationId, path: &str) -> Option<String> {
        let room = self.rooms.get(&cid)?;
        if let Some(hash) = room.diff_patch_hashes.get(path) {
            return Some(hash.clone());
        }
        if room.selected_diff_path.as_deref() == Some(path) {
            return room.selected_diff_patch.as_deref().map(diff_patch_hash);
        }
        None
    }

    /// Returns the active viewed-set key (`"{cid}:{path}@{patch_hash}"`) for `(cid, path)`
    /// once its patch is known.
    pub fn current_diff_viewed_key(&self, cid: ConversationId, path: &str) -> Option<String> {
        self.diff_patch_hash_for(cid, path)
            .map(|h| diff_viewed_key(cid, path, &h))
    }

    /// Returns `true` when `(cid, path)` is marked viewed for its current diff patch.
    ///
    /// When the patch changes to a different fingerprint, any prior hash-keyed mark no longer
    /// matches and this returns `false`.
    pub fn is_diff_viewed(&self, cid: ConversationId, path: &str) -> bool {
        let prefix = diff_viewed_prefix(cid, path);
        let legacy = format!("{cid}:{path}");
        let has_hash_mark = self.viewed_diff_keys.iter().any(|k| k.starts_with(&prefix));
        if has_hash_mark {
            if !self.viewed_diffs.contains(&legacy) {
                return false;
            }
            match self.diff_patch_hash_for(cid, path) {
                Some(hash) => self
                    .viewed_diff_keys
                    .contains(&diff_viewed_key(cid, path, &hash)),
                None => true,
            }
        } else {
            self.viewed_diffs.contains(&legacy)
        }
    }

    /// Returns `true` when `(cid, path)` was previously marked viewed, and its diff changed
    /// since then (`web/diff.js` `"changed"` chip).
    pub fn is_diff_viewed_stale(&self, cid: ConversationId, path: &str) -> bool {
        if self.stale_viewed_diffs.contains(&(cid, path.to_owned())) {
            return true;
        }
        let prefix = diff_viewed_prefix(cid, path);
        let has_hash_mark = self.viewed_diff_keys.iter().any(|k| k.starts_with(&prefix));
        if !has_hash_mark {
            return false;
        }
        self.diff_patch_hash_for(cid, path)
            .is_some_and(|hash| !self.viewed_diff_keys.contains(&diff_viewed_key(cid, path, &hash)))
    }

    /// Marks `(cid, path)` as viewed (keyed by path + patch hash when known) or unviewed.
    pub fn mark_diff_viewed(
        &mut self,
        cid: ConversationId,
        path: &str,
        patch: Option<&str>,
        viewed: bool,
    ) {
        let prefix = diff_viewed_prefix(cid, path);
        let legacy = format!("{cid}:{path}");
        self.viewed_diff_keys.retain(|k| !k.starts_with(&prefix));
        self.stale_viewed_diffs.remove(&(cid, path.to_owned()));
        if viewed {
            let hash = patch
                .map(diff_patch_hash)
                .or_else(|| self.diff_patch_hash_for(cid, path));
            if let Some(h) = hash {
                self.viewed_diff_keys
                    .insert(diff_viewed_key(cid, path, &h));
            }
            self.viewed_diffs.insert(legacy);
        } else {
            self.viewed_diffs.remove(&legacy);
        }
    }

    /// Toggles the viewed mark for `(cid, path)`, returning the new viewed state.
    pub fn toggle_diff_viewed(
        &mut self,
        cid: ConversationId,
        path: &str,
        patch: Option<&str>,
    ) -> bool {
        let next = !self.is_diff_viewed(cid, path);
        self.mark_diff_viewed(cid, path, patch, next);
        next
    }

    /// Records the fingerprint of a newly loaded diff patch and invalidates any viewed mark
    /// whose fingerprint no longer matches (`P-207`).
    pub fn record_diff_patch_loaded(&mut self, cid: ConversationId, path: &str, patch: &str) {
        let new_hash = diff_patch_hash(patch);
        let prev_hash = self
            .rooms
            .entry(cid)
            .or_default()
            .diff_patch_hashes
            .insert(path.to_owned(), new_hash.clone());
        let legacy = format!("{cid}:{path}");
        let prefix = diff_viewed_prefix(cid, path);
        let new_key = diff_viewed_key(cid, path, &new_hash);

        let had_matching_key = self.viewed_diff_keys.contains(&new_key);
        let had_any_key = self.viewed_diff_keys.iter().any(|k| k.starts_with(&prefix));

        if let Some(old_hash) = prev_hash {
            if old_hash != new_hash {
                let was_viewed = self.viewed_diffs.remove(&legacy) || had_any_key;
                self.viewed_diff_keys.retain(|k| !k.starts_with(&prefix));
                if was_viewed {
                    self.stale_viewed_diffs.insert((cid, path.to_owned()));
                }
            }
        } else if had_any_key && !had_matching_key {
            self.viewed_diffs.remove(&legacy);
            self.viewed_diff_keys.retain(|k| !k.starts_with(&prefix));
            self.stale_viewed_diffs.insert((cid, path.to_owned()));
        } else if self.viewed_diffs.contains(&legacy) && !had_any_key {
            self.viewed_diff_keys.insert(new_key);
        }
    }

    /// Removes viewed marks for files that are no longer in `changes.files` (committed or
    /// reverted), matching `web/diff.js:1653-1673`.
    pub fn prune_viewed_diffs_for_changes(
        &mut self,
        cid: ConversationId,
        changes: &ChangesResponse,
    ) {
        if changes.repo.is_none() || changes.more > 0 {
            return;
        }
        let listed: HashSet<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
        let cid_prefix = format!("{cid}:");
        self.viewed_diffs.retain(|entry| {
            entry
                .strip_prefix(&cid_prefix)
                .is_none_or(|path| listed.contains(path))
        });
        self.viewed_diff_keys.retain(|entry| {
            entry
                .strip_prefix(&cid_prefix)
                .and_then(|rest| rest.rsplit_once('@'))
                .is_none_or(|(path, _)| listed.contains(path))
        });
        self.stale_viewed_diffs
            .retain(|(id, path)| *id != cid || listed.contains(path.as_str()));
        if let Some(room) = self.rooms.get_mut(&cid) {
            room.diff_patch_hashes
                .retain(|path, _| listed.contains(path.as_str()));
        }
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ChangedFile, ChangesResponse, RepoMeta, ServerEvent};

    use super::{DIFF_AUTO_SPLIT_WIDTH, DiffLayout, diff_patch_hash, diff_viewed_key};
    use crate::{AppState, apply_server_event};

    #[test]
    fn b109b_diff_layout_auto_threshold_at_900() {
        assert!(!DiffLayout::Auto.is_split(DIFF_AUTO_SPLIT_WIDTH - 1.0));
        assert!(DiffLayout::Auto.is_split(DIFF_AUTO_SPLIT_WIDTH));
        assert!(DiffLayout::Auto.is_split(1100.0));
        assert!(!DiffLayout::Unified.is_split(1200.0));
        assert!(DiffLayout::Split.is_split(320.0));
        assert_eq!(DiffLayout::Auto.next(), DiffLayout::Split);
        assert_eq!(DiffLayout::Split.next(), DiffLayout::Unified);
        assert_eq!(DiffLayout::Unified.next(), DiffLayout::Auto);
    }

    #[test]
    fn b109b_diff_viewed_key_changes_when_patch_changes() {
        let patch_a = "@@ -1 +1 @@\n-old\n+new_a\n";
        let patch_b = "@@ -1 +1 @@\n-old\n+new_b\n";

        let hash_a = diff_patch_hash(patch_a);
        let hash_b = diff_patch_hash(patch_b);
        assert_ne!(hash_a, hash_b, "different patches must produce different hashes");
        assert_eq!(hash_a, diff_patch_hash(patch_a), "patch hash must be deterministic");

        let key_a = diff_viewed_key(7, "src/lib.rs", &hash_a);
        let key_b = diff_viewed_key(7, "src/lib.rs", &hash_b);
        assert_ne!(key_a, key_b, "viewed key must change when patch changes");

        let mut app = AppState::default();
        apply_server_event(
            &mut app,
            ServerEvent::DiffLoaded {
                conversation_id: 7,
                path: "src/lib.rs".into(),
                patch: patch_a.into(),
            },
        );
        assert_eq!(app.current_diff_viewed_key(7, "src/lib.rs"), Some(key_a.clone()));

        app.mark_diff_viewed(7, "src/lib.rs", Some(patch_a), true);
        assert!(app.is_diff_viewed(7, "src/lib.rs"));
        assert!(!app.is_diff_viewed_stale(7, "src/lib.rs"));
        assert!(app.viewed_diff_keys.contains(&key_a));

        // Loading a modified patch invalidates the viewed state and flags it stale.
        apply_server_event(
            &mut app,
            ServerEvent::DiffLoaded {
                conversation_id: 7,
                path: "src/lib.rs".into(),
                patch: patch_b.into(),
            },
        );
        assert_eq!(app.current_diff_viewed_key(7, "src/lib.rs"), Some(key_b));
        assert!(!app.is_diff_viewed(7, "src/lib.rs"));
        assert!(app.is_diff_viewed_stale(7, "src/lib.rs"));

        // Marking viewed again clears stale and records the new patch hash.
        app.mark_diff_viewed(7, "src/lib.rs", Some(patch_b), true);
        assert!(app.is_diff_viewed(7, "src/lib.rs"));
        assert!(!app.is_diff_viewed_stale(7, "src/lib.rs"));
    }

    #[test]
    fn b109b_prune_viewed_diffs_drops_committed_files() {
        let mut app = AppState::default();
        app.mark_diff_viewed(7, "a.rs", Some("patch-a"), true);
        app.mark_diff_viewed(7, "b.rs", Some("patch-b"), true);
        assert!(app.is_diff_viewed(7, "a.rs"));
        assert!(app.is_diff_viewed(7, "b.rs"));

        apply_server_event(
            &mut app,
            ServerEvent::ChangesLoaded {
                conversation_id: 7,
                changes: ChangesResponse {
                    repo: Some(RepoMeta {
                        root: "/tmp/demo".into(),
                        branch: Some("main".into()),
                        head: Some("abc".into()),
                    }),
                    files: vec![ChangedFile {
                        path: "a.rs".into(),
                        kind: "modified".into(),
                        added: Some(1),
                        removed: Some(0),
                        by_pi: false,
                        ..ChangedFile::default()
                    }],
                    more: 0,
                    ..ChangesResponse::default()
                },
            },
        );
        assert!(app.is_diff_viewed(7, "a.rs"));
        assert!(!app.is_diff_viewed(7, "b.rs"));
    }
}
