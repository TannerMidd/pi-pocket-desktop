//! Persistent remembered server connection, stored beside `prefs.json` in an owner-only file
//! (`connection.json`, mode `0600`). The access key never goes into `prefs.json`, logs, or
//! `Debug` output.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::normalize_origin;
use crate::prefs::{default_config_dir, ensure_private_dir, write_private_file};

/// File name of the saved server connection inside the config folder.
pub const SAVED_CONNECTION_FILE: &str = "connection.json";

/// Returns the default saved connection file path beside `prefs.json`:
/// `$XDG_CONFIG_HOME/pi-pocket-rune/connection.json`, `%APPDATA%\pi-pocket-rune\connection.json`
/// on Windows, or `~/.config/pi-pocket-rune/connection.json`.
pub fn default_connection_path() -> Option<PathBuf> {
    default_config_dir().map(|dir| dir.join(SAVED_CONNECTION_FILE))
}

/// Canonicalizes an `http` or `https` server URL for persistence and display:
/// lowercase scheme and host, omits default port (`:80` / `:443`), drops userinfo, query, and
/// fragment, strips trailing `/`, and preserves any clean subpath (e.g. Tailscale Serve mounts).
pub fn canonical_server_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let origin = normalize_origin(trimmed)?;
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();

    let origin_clean = match scheme_lower.as_str() {
        "http" => origin.strip_suffix(":80").unwrap_or(&origin),
        "https" => origin.strip_suffix(":443").unwrap_or(&origin),
        _ => return None,
    };

    let auth_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let after_auth = &rest[auth_end..];
    if after_auth.starts_with('\\') {
        return None;
    }

    let path = if after_auth.starts_with('/') {
        let path_end = after_auth.find(['?', '#']).unwrap_or(after_auth.len());
        let raw_path = after_auth[..path_end].trim_end_matches('/');
        if raw_path
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b < 0x20 || b == b'\\')
        {
            return None;
        }
        raw_path
    } else {
        ""
    };

    Some(format!("{origin_clean}{path}"))
}

/// The last server explicitly connected to by the user.
///
/// Stored exclusively in `connection.json` with mode `0600` (owner read/write only).
/// Its [`std::fmt::Debug`] implementation always redacts `token`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedConnection {
    pub url: String,
    #[serde(default)]
    pub token: String,
}

impl std::fmt::Debug for SavedConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedConnection")
            .field("url", &self.url)
            .field("token", &"***")
            .finish()
    }
}

/// Outcome of reading `connection.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedConnectionLoad {
    /// No saved connection file exists.
    Missing,
    /// A valid saved connection was loaded.
    Loaded(SavedConnection),
    /// The file existed but was unreadable, corrupt, or had an invalid URL.
    /// A best-effort removal was attempted so startup continues cleanly.
    Corrupt {
        /// Token-free description of why the file was rejected.
        reason: String,
        /// `true` if the corrupt file was removed.
        removed: bool,
    },
}

impl SavedConnection {
    /// Constructs a canonicalized `SavedConnection`, returning `None` if `url` is invalid.
    pub fn new(url: &str, token: &str) -> Option<Self> {
        let url = canonical_server_url(url)?;
        Some(Self {
            url,
            token: token.trim().to_string(),
        })
    }

    /// Loads from the default path (`connection.json` beside `prefs.json`).
    pub fn load() -> SavedConnectionLoad {
        match default_connection_path() {
            Some(path) => Self::load_from(&path),
            None => SavedConnectionLoad::Missing,
        }
    }

    /// Loads from `path`. Missing files return [`SavedConnectionLoad::Missing`]. Corrupt or
    /// unreadable files are ignored and removed (best-effort) with a sanitized, token-free reason.
    pub fn load_from(path: &Path) -> SavedConnectionLoad {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return SavedConnectionLoad::Missing;
            }
            Err(err) => {
                let removed = fs::remove_file(path).is_ok();
                return SavedConnectionLoad::Corrupt {
                    reason: format!("unreadable saved connection ({:?})", err.kind()),
                    removed,
                };
            }
        };

        let parsed = match serde_json::from_slice::<Self>(&bytes) {
            Ok(parsed) => parsed,
            Err(err) => {
                let removed = fs::remove_file(path).is_ok();
                return SavedConnectionLoad::Corrupt {
                    reason: format!("corrupt saved connection JSON ({:?})", err.classify()),
                    removed,
                };
            }
        };

        let Some(url) = canonical_server_url(&parsed.url) else {
            let removed = fs::remove_file(path).is_ok();
            return SavedConnectionLoad::Corrupt {
                reason: "invalid saved server URL".to_string(),
                removed,
            };
        };

        SavedConnectionLoad::Loaded(Self {
            url,
            token: parsed.token.trim().to_string(),
        })
    }

    /// Atomically saves to the default `connection.json` path with owner-only permissions.
    pub fn save(&self) -> io::Result<()> {
        let path = default_connection_path().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Could not determine config directory (HOME/XDG_CONFIG_HOME unset)",
            )
        })?;
        self.save_to(&path)
    }

    /// Atomically writes `self` to `path` via a sibling temporary file + rename.
    ///
    /// On Unix, creates the parent directory with mode `0700` and the file with mode `0600`.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let Some(canonical) = Self::new(&self.url, &self.token) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid server URL",
            ));
        };

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_private_dir(parent)?;
        }

        let bytes = serde_json::to_vec_pretty(&canonical).map_err(|err| {
            io::Error::new(io::ErrorKind::InvalidData, format!("{:?}", err.classify()))
        })?;

        let tmp_name = format!(
            ".{}.{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(SAVED_CONNECTION_FILE),
            uuid::Uuid::new_v4()
        );
        let tmp_path = path.with_file_name(tmp_name);

        if let Err(err) = write_private_file(&tmp_path, &bytes) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        Ok(())
    }

    /// Removes the default `connection.json` file if it exists.
    pub fn clear() -> io::Result<()> {
        match default_connection_path() {
            Some(path) => Self::clear_at(&path),
            None => Ok(()),
        }
    }

    /// Removes `path` if it exists (succeeds silently if already absent).
    pub fn clear_at(path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// `true` when `other_url` has the same normalized origin (`scheme://host:port`) as `self.url`.
    pub fn same_origin(&self, other_url: &str) -> bool {
        let a = normalize_origin(&self.url);
        a.is_some() && a == normalize_origin(other_url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("pp-saved-conn-{label}-{}", uuid::Uuid::new_v4()));
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn canonical_url_normalizes_origin_ports_and_subpaths() {
        assert_eq!(
            canonical_server_url("  HTTPS://My-Box.Tail1234.ts.net/  ").as_deref(),
            Some("https://my-box.tail1234.ts.net")
        );
        assert_eq!(
            canonical_server_url("https://my-box.ts.net:443/pocket/").as_deref(),
            Some("https://my-box.ts.net/pocket")
        );
        assert_eq!(
            canonical_server_url("http://100.64.1.2:8787/").as_deref(),
            Some("http://100.64.1.2:8787")
        );
        assert_eq!(
            canonical_server_url("http://127.0.0.1:80/").as_deref(),
            Some("http://127.0.0.1")
        );
        assert_eq!(
            canonical_server_url("https://user:secret@my-box.ts.net/pocket?token=leak#frag")
                .as_deref(),
            Some("https://my-box.ts.net/pocket")
        );
        assert_eq!(
            canonical_server_url("http://[::1]:8787/").as_deref(),
            Some("http://[::1]:8787")
        );
        assert_eq!(
            canonical_server_url("http://[::1]:80/").as_deref(),
            Some("http://[::1]")
        );
        for bad in [
            "",
            "   ",
            "ftp://host",
            "my-box.ts.net",
            "https://",
            "https://a b/c",
        ] {
            assert_eq!(canonical_server_url(bad), None, "expected None for {bad:?}");
        }
    }

    #[test]
    fn debug_redacts_token() {
        let secret = "tk-1";
        let conn = SavedConnection::new("https://my-box.ts.net", secret).unwrap();
        let dbg = format!("{conn:?}");
        assert!(!dbg.contains(secret), "Debug leaked token: {dbg}");
        assert!(dbg.contains("***"), "Debug missing redaction: {dbg}");
        assert!(
            dbg.contains("https://my-box.ts.net"),
            "Debug missing url: {dbg}"
        );
    }

    #[test]
    fn save_load_clear_roundtrip_and_unix_permissions() {
        let dir = TempDir::new("roundtrip");
        let path = dir.0.join("pi-pocket-rune").join(SAVED_CONNECTION_FILE);

        assert_eq!(
            SavedConnection::load_from(&path),
            SavedConnectionLoad::Missing
        );

        let conn = SavedConnection::new("HTTPS://My-Box.ts.net:443/", "  tk-2  ").unwrap();
        conn.save_to(&path).expect("save saved connection");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            let dir_mode = fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(file_mode, 0o600, "connection.json must be mode 0600");
            assert_eq!(dir_mode, 0o700, "config dir must be mode 0700");
        }

        // No leftover temp files in config dir.
        let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![SAVED_CONNECTION_FILE.to_string()]);

        assert_eq!(
            SavedConnection::load_from(&path),
            SavedConnectionLoad::Loaded(SavedConnection {
                url: "https://my-box.ts.net".to_string(),
                token: "tk-2".to_string(),
            })
        );

        // Overwriting atomically replaces with the new server.
        let updated = SavedConnection::new("http://100.64.2.5:8787", "tk-3").unwrap();
        updated.save_to(&path).expect("overwrite saved connection");
        assert_eq!(
            SavedConnection::load_from(&path),
            SavedConnectionLoad::Loaded(updated)
        );

        // Clear removes file and is idempotent.
        SavedConnection::clear_at(&path).expect("clear");
        assert!(!path.exists());
        SavedConnection::clear_at(&path).expect("idempotent clear");
        assert_eq!(
            SavedConnection::load_from(&path),
            SavedConnectionLoad::Missing
        );
    }

    #[test]
    fn corrupt_or_invalid_file_is_ignored_and_removed_without_leaking_contents() {
        let dir = TempDir::new("corrupt");
        fs::create_dir_all(&dir.0).unwrap();

        // 1. Corrupt JSON containing a secret-like string.
        let secret = "tk-4";
        let path = dir.0.join(SAVED_CONNECTION_FILE);
        fs::write(&path, format!("{{\"url\": 123, \"token\": \"{secret}\"}}")).unwrap();
        let outcome = SavedConnection::load_from(&path);
        match &outcome {
            SavedConnectionLoad::Corrupt { reason, removed } => {
                assert!(*removed, "corrupt file must be removed");
                assert!(
                    !reason.contains(secret),
                    "corrupt reason must never contain file contents: {reason}"
                );
            }
            other => panic!("expected Corrupt, got {other:?}"),
        }
        assert!(!path.exists(), "corrupt file must be gone after load");

        // 2. Valid JSON with invalid URL.
        fs::write(&path, r#"{"url":"ftp://bad.example","token":"tk-5"}"#).unwrap();
        let outcome = SavedConnection::load_from(&path);
        assert!(matches!(
            outcome,
            SavedConnectionLoad::Corrupt { removed: true, .. }
        ));
        assert!(!path.exists(), "invalid-url file must be gone after load");

        // 3. Truncated / non-JSON garbage.
        fs::write(&path, b"{not valid json").unwrap();
        let outcome = SavedConnection::load_from(&path);
        assert!(matches!(
            outcome,
            SavedConnectionLoad::Corrupt { removed: true, .. }
        ));
        assert!(!path.exists());
    }

    #[test]
    fn connection_path_sits_beside_prefs_path() {
        let prefs = crate::default_prefs_path();
        let conn = default_connection_path();
        assert_eq!(
            prefs.as_deref().and_then(Path::parent),
            conn.as_deref().and_then(Path::parent)
        );
        if let Some(p) = conn {
            assert_eq!(
                p.file_name().and_then(|n| n.to_str()),
                Some("connection.json")
            );
        }
    }
}
