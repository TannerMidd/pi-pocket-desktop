use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pp_protocol::{PocketClient, ProtocolError, ServerEvent};

use super::BackendCommand;

/// Runs artifact-specific [`BackendCommand`]s (lane `transcript.cards`).
pub(super) async fn handle(
    client: PocketClient,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), ProtocolError> {
    match cmd {
        BackendCommand::DownloadArtifact {
            conv_id,
            artifact_id,
            artifact_type,
            version,
            dest_dir,
        } => {
            let bytes = client
                .download_artifact(conv_id, &artifact_id, version)
                .await?;
            let dir = dest_dir.unwrap_or_else(default_downloads_dir);
            let stem = safe_stem(&artifact_id);
            let base = match version {
                Some(v) => format!("{stem}-v{v}"),
                None => stem,
            };
            let ext = artifact_extension(&artifact_type, &bytes);
            let saved_path = tokio::task::spawn_blocking(move || {
                save_unique_bytes(&dir, &base, ext, &bytes)
            })
            .await
            .map_err(|err| ProtocolError::Io(io::Error::other(err)))?
            .map_err(ProtocolError::Io)?;

            emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                link: None,
                message: format!("Saved artifact to {}", saved_path.display()),
                server_origin: super::server_origin_of(client.base_url()),
            }));
        }
        other => unreachable!("cmd_artifacts got a command of another area: {other:?}"),
    }
    Ok(())
}

/// Sanitizes an artifact id into a safe file stem, matching Pi Pocket's `artifact-download.ts`.
pub(crate) fn safe_stem(id: &str) -> String {
    let mut out = String::with_capacity(id.len().min(100));
    let mut prev_dash = false;
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    // Collapse consecutive dots (`..` -> `.`) so no path-like segments remain.
    let mut collapsed = String::with_capacity(out.len());
    let mut prev_dot = false;
    for ch in out.chars() {
        if ch == '.' {
            if !prev_dot {
                collapsed.push('.');
                prev_dot = true;
            }
        } else {
            collapsed.push(ch);
            prev_dot = false;
        }
    }
    let trimmed = collapsed.trim_matches(|c| c == '.' || c == '-');
    let truncated: String = trimmed.chars().take(100).collect();
    let final_stem = truncated.trim_matches(|c| c == '.' || c == '-');
    if final_stem.is_empty() {
        "artifact".to_string()
    } else {
        final_stem.to_string()
    }
}

/// Picks the saved file extension: ZIP when the server bundled assets (PK magic bytes),
/// otherwise matching the artifact type.
pub(crate) fn artifact_extension(artifact_type: &str, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return "zip";
    }
    let lower = artifact_type.to_ascii_lowercase();
    if lower.contains("markdown") || lower == "md" {
        "md"
    } else if lower.contains("svg") {
        "svg"
    } else if lower.contains("html") {
        "html"
    } else {
        "txt"
    }
}

/// Parses `XDG_DOWNLOAD_DIR="..."` from an XDG `user-dirs.dirs` file, expanding `$HOME`.
pub(crate) fn parse_xdg_download_dir(contents: &str, home: Option<&Path>) -> Option<PathBuf> {
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix("XDG_DOWNLOAD_DIR=") else {
            continue;
        };
        let unquoted = rest.trim().trim_matches('"');
        if unquoted.is_empty() {
            continue;
        }
        if let Some(sub) = unquoted.strip_prefix("$HOME/") {
            if let Some(h) = home {
                return Some(h.join(sub));
            }
        } else if unquoted == "$HOME" {
            if let Some(h) = home {
                return Some(h.to_path_buf());
            }
        } else {
            let p = PathBuf::from(unquoted);
            if p.is_absolute() {
                return Some(p);
            }
        }
    }
    None
}

/// Resolves the platform Downloads folder without blocking on external crates.
pub(crate) fn default_downloads_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return PathBuf::from(profile).join("Downloads");
        }
        return std::env::temp_dir();
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join("Downloads");
        }
        return std::env::temp_dir();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg_dl) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(xdg_dl);
            if p.is_absolute() {
                return p;
            }
        }
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let config_dir = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".config")));
        if let Some(cfg) = config_dir
            && let Ok(raw) = fs::read_to_string(cfg.join("user-dirs.dirs"))
            && let Some(dir) = parse_xdg_download_dir(&raw, home.as_deref())
        {
            return dir;
        }
        if let Some(h) = home {
            return h.join("Downloads");
        }
        std::env::temp_dir()
    }
}

/// Writes `bytes` into `dir` using a unique filename (`{base}.{ext}`, `{base}-2.{ext}`, …).
pub(crate) fn save_unique_bytes(
    dir: &Path,
    base: &str,
    ext: &str,
    bytes: &[u8],
) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    for idx in 1..=10_000u32 {
        let name = if idx == 1 {
            format!("{base}.{ext}")
        } else {
            format!("{base}-{idx}.{ext}")
        };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                file.flush()?;
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("Could not pick a unique filename for {base}.{ext}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t28_x22_safe_stem_and_extension_match_server_conventions() {
        assert_eq!(safe_stem("layout-metrics"), "layout-metrics");
        assert_eq!(safe_stem("my chart / v2..3"), "my-chart-v2.3");
        assert_eq!(safe_stem("...---..."), "artifact");
        assert_eq!(safe_stem(""), "artifact");

        assert_eq!(artifact_extension("html", b"<h1>Hi</h1>"), "html");
        assert_eq!(artifact_extension("markdown", b"# Hi"), "md");
        assert_eq!(artifact_extension("svg", b"<svg/>"), "svg");
        assert_eq!(artifact_extension("other", b"plain"), "txt");
        assert_eq!(artifact_extension("html", b"PK\x03\x04zipbytes"), "zip");
    }

    #[test]
    fn t28_x22_parse_xdg_download_dir_handles_home_and_absolute_paths() {
        let home = Path::new("/home/alice");
        let cfg = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/MyDownloads\"\n";
        assert_eq!(
            parse_xdg_download_dir(cfg, Some(home)),
            Some(PathBuf::from("/home/alice/MyDownloads"))
        );

        let abs = "XDG_DOWNLOAD_DIR=\"/mnt/data/dl\"\n";
        assert_eq!(
            parse_xdg_download_dir(abs, Some(home)),
            Some(PathBuf::from("/mnt/data/dl"))
        );
    }
}
