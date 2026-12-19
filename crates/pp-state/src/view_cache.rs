//! Device-local snapshot cache for session transcripts (P-061, `web/view-cache.js`).
//!
//! Keeps the newest entries of recently opened sessions in the app's config folder so a restart
//! can draw the transcript at once while the server's view is in flight. Files hold only
//! `ClientEntry` data from the transcript, no tokens, and are private (dir 0700, file 0600).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use pp_protocol::types::{ClientEntry, ConversationId};
use serde::{Deserialize, Serialize};

use crate::prefs::default_prefs_path;
use crate::state::RoomState;

/// Snapshot format version.
pub const VIEW_CACHE_VERSION: u32 = 1;
/// Newest entries kept for one session.
pub const MAX_CACHED_ENTRIES: usize = 80;
/// Size cap for one snapshot file.
pub const MAX_CACHE_FILE_BYTES: usize = 512 * 1024;
/// Most session snapshot files kept in the cache folder; oldest removed first.
pub const MAX_CACHED_SESSIONS: usize = 20;

/// One session's cached transcript snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedView {
    #[serde(default)]
    pub version: u32,
    /// Normalized server origin the snapshot belongs to.
    #[serde(default)]
    pub server: String,
    /// Person id the snapshot belongs to.
    #[serde(default)]
    pub person: String,
    #[serde(default)]
    pub conversation_id: ConversationId,
    /// Local save time in milliseconds; oldest snapshots are removed first.
    #[serde(default)]
    pub saved_at: u64,
    /// The newest entries, oldest first.
    #[serde(default)]
    pub entries: Vec<ClientEntry>,
}

/// The cache folder beside the preferences file (`<config>/pi-pocket-rune/view-cache`).
pub fn default_view_cache_dir() -> Option<PathBuf> {
    default_prefs_path().and_then(|p| p.parent().map(|d| d.join("view-cache")))
}

/// Stable hash of a cache key (FNV-1a 64-bit) for the file name.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// File name for one `(server, person, conversation)` snapshot.
pub fn cache_file_name(server: &str, person: &str, conv_id: ConversationId) -> String {
    let key = format!("{server}\u{0}{person}\u{0}{conv_id}");
    format!("{:016x}.json", fnv1a64(key.as_bytes()))
}

/// Builds a bounded snapshot of `room` for `(server, person, conversation)`.
/// Returns `None` when the room has no entries or nothing fits under the file size cap.
pub fn snapshot_for_room(
    server: &str,
    person: &str,
    conv_id: ConversationId,
    room: &RoomState,
    saved_at: u64,
) -> Option<CachedView> {
    let skip = room.order.len().saturating_sub(MAX_CACHED_ENTRIES);
    let entries: Vec<ClientEntry> = room
        .order
        .iter()
        .skip(skip)
        .filter_map(|id| room.entries.get(id).cloned())
        .collect();
    if entries.is_empty() {
        return None;
    }
    let mut snapshot = CachedView {
        version: VIEW_CACHE_VERSION,
        server: server.to_string(),
        person: person.to_string(),
        conversation_id: conv_id,
        saved_at,
        entries,
    };
    while !snapshot.entries.is_empty() {
        let len = serde_json::to_vec(&snapshot)
            .map(|b| b.len())
            .unwrap_or(usize::MAX);
        if len <= MAX_CACHE_FILE_BYTES {
            break;
        }
        snapshot.entries.remove(0);
    }
    if snapshot.entries.is_empty() {
        None
    } else {
        Some(snapshot)
    }
}

#[cfg(unix)]
fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    if let Ok(meta) = fs::metadata(dir)
        && meta.permissions().mode() & 0o077 != 0
    {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

/// Writes a snapshot atomically to `dir`, keeping only the newest [`MAX_CACHED_SESSIONS`] files.
pub fn save_snapshot(dir: &Path, snapshot: &CachedView) -> io::Result<()> {
    ensure_private_dir(dir)?;
    let mut fitted = snapshot.clone();
    fitted.entries.truncate(MAX_CACHED_ENTRIES);
    while !fitted.entries.is_empty() {
        let len = serde_json::to_vec(&fitted)
            .map(|b| b.len())
            .unwrap_or(usize::MAX);
        if len <= MAX_CACHE_FILE_BYTES {
            break;
        }
        fitted.entries.remove(0);
    }
    if fitted.entries.is_empty() {
        return Ok(());
    }
    let name = cache_file_name(&fitted.server, &fitted.person, fitted.conversation_id);
    let path = dir.join(&name);
    let tmp = dir.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec(&fitted)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    if let Err(err) = write_private_file(&tmp, &bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    prune_dir(dir, MAX_CACHED_SESSIONS);
    Ok(())
}

/// Removes the oldest snapshot files in `dir` until at most `max` remain.
pub fn prune_dir(dir: &Path, max: usize) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(u64, String, PathBuf)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".json") || name.starts_with('.') {
            continue;
        }
        let saved_at = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CachedView>(&bytes).ok())
            .map(|view| view.saved_at)
            .unwrap_or(0);
        files.push((saved_at, name, path));
    }
    if files.len() <= max {
        return;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let remove_count = files.len() - max;
    for (_, _, path) in files.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
}

/// Reads one session's snapshot, only when it is for this server, person and conversation and
/// is valid. A missing, corrupt or oversized file is ignored.
pub fn load_snapshot(
    dir: &Path,
    server: &str,
    person: &str,
    conv_id: ConversationId,
) -> Option<CachedView> {
    let path = dir.join(cache_file_name(server, person, conv_id));
    let meta = fs::metadata(&path).ok()?;
    if meta.len() > (MAX_CACHE_FILE_BYTES as u64).saturating_mul(2) {
        return None;
    }
    let bytes = fs::read(&path).ok()?;
    let mut view: CachedView = serde_json::from_slice(&bytes).ok()?;
    if view.version != VIEW_CACHE_VERSION
        || view.server != server
        || view.person != person
        || view.conversation_id != conv_id
        || view.entries.is_empty()
    {
        return None;
    }
    if view.entries.len() > MAX_CACHED_ENTRIES {
        let skip = view.entries.len() - MAX_CACHED_ENTRIES;
        view.entries.drain(0..skip);
    }
    Some(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(id: u64, text: &str) -> ClientEntry {
        serde_json::from_value(json!({"kind": "user", "id": id, "text": text}))
            .expect("client entry")
    }

    fn room_with(entries: &[(u64, &str)]) -> RoomState {
        let mut room = RoomState::default();
        room.header.id = 7;
        for (id, text) in entries {
            room.order.push(*id);
            room.entries.insert(*id, entry(*id, text));
        }
        room
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pp-view-cache-{label}-{}", uuid::Uuid::new_v4()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn round_trip_writes_private_file_and_reads_it() {
        let dir = temp_dir("roundtrip");
        let room = room_with(&[(1, "first"), (2, "second")]);
        let snapshot =
            snapshot_for_room("https://pocket.example", "u1", 7, &room, 100).expect("snapshot");
        save_snapshot(&dir, &snapshot).expect("save");
        let path = dir.join(cache_file_name("https://pocket.example", "u1", 7));
        assert!(path.exists(), "cache file must exist");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "cache file must be private (0600)");
            let dir_mode = fs::metadata(&dir).expect("dir meta").permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700, "cache dir must be private (0700)");
        }
        let loaded = load_snapshot(&dir, "https://pocket.example", "u1", 7).expect("load");
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.entries[0].id(), 1);
        assert_eq!(loaded.entries[1].id(), 2);
        assert_eq!(loaded.saved_at, 100);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_keeps_only_the_newest_entries() {
        let entries: Vec<(u64, String)> = (1..=120).map(|id| (id, format!("row {id}"))).collect();
        let refs: Vec<(u64, &str)> = entries
            .iter()
            .map(|(id, text)| (*id, text.as_str()))
            .collect();
        let room = room_with(&refs);
        let snapshot = snapshot_for_room("https://a", "u1", 7, &room, 1).expect("snapshot");
        assert_eq!(snapshot.entries.len(), MAX_CACHED_ENTRIES);
        assert_eq!(snapshot.entries.first().map(ClientEntry::id), Some(41));
        assert_eq!(snapshot.entries.last().map(ClientEntry::id), Some(120));
    }

    #[test]
    fn size_cap_drops_oldest_entries_and_file_stays_under_cap() {
        let dir = temp_dir("size");
        let big = "x".repeat(40_000);
        let entries: Vec<(u64, String)> = (1..=60).map(|id| (id, big.clone())).collect();
        let refs: Vec<(u64, &str)> = entries
            .iter()
            .map(|(id, text)| (*id, text.as_str()))
            .collect();
        let room = room_with(&refs);
        let snapshot = snapshot_for_room("https://a", "u1", 7, &room, 1).expect("snapshot");
        assert!(snapshot.entries.len() < 60);
        save_snapshot(&dir, &snapshot).expect("save");
        let path = dir.join(cache_file_name("https://a", "u1", 7));
        let len = fs::metadata(&path).expect("meta").len() as usize;
        assert!(len <= MAX_CACHE_FILE_BYTES, "cache file {len} over cap");
        assert!(snapshot.entries.last().map(ClientEntry::id) == Some(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_count_cap_removes_oldest_first() {
        let dir = temp_dir("count");
        for conv in 1..=(MAX_CACHED_SESSIONS as u64 + 4) {
            let room = room_with(&[(1, "row")]);
            let snapshot =
                snapshot_for_room("https://a", "u1", conv, &room, conv).expect("snapshot");
            save_snapshot(&dir, &snapshot).expect("save");
        }
        let files: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .collect();
        assert_eq!(files.len(), MAX_CACHED_SESSIONS);
        assert!(
            load_snapshot(&dir, "https://a", "u1", 1).is_none(),
            "oldest snapshot must be removed first"
        );
        assert!(
            load_snapshot(&dir, "https://a", "u1", MAX_CACHED_SESSIONS as u64 + 4).is_some(),
            "newest snapshot stays"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_mismatched_snapshot_is_ignored() {
        let dir = temp_dir("mismatch");
        let room = room_with(&[(1, "row")]);
        let snapshot = snapshot_for_room("https://a", "u1", 7, &room, 1).expect("snapshot");
        save_snapshot(&dir, &snapshot).expect("save");

        assert!(load_snapshot(&dir, "https://b", "u1", 7).is_none());
        assert!(load_snapshot(&dir, "https://a", "u2", 7).is_none());
        assert!(load_snapshot(&dir, "https://a", "u1", 8).is_none());

        let path = dir.join(cache_file_name("https://a", "u1", 7));
        fs::write(&path, b"{not valid json").expect("corrupt write");
        assert!(load_snapshot(&dir, "https://a", "u1", 7).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
