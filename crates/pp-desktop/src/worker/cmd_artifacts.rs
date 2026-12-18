use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pp_protocol::{PocketClient, ProtocolError};

use super::{BackendCommand, BackendEvent};

/// Runs artifact-specific [`BackendCommand`]s (lane `transcript.cards`).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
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
            let dir = dest_dir.unwrap_or_else(default_downloads_dir);
            let stem = safe_stem(&artifact_id);
            let base = match version {
                Some(v) => format!("{stem}-v{v}"),
                None => stem,
            };
            let staging = dir.join(format!(".pp-artifact-{}.part", uuid::Uuid::new_v4()));
            let mut staging_guard = StagingFileGuard(Some(staging.clone()));
            client
                .download_artifact_to_path(conv_id, &artifact_id, version, &staging)
                .await?;

            let staging_for_move = staging.clone();
            let saved_path = tokio::task::spawn_blocking(move || {
                let header = read_magic_prefix(&staging_for_move)?;
                let ext = artifact_extension(&artifact_type, &header);
                move_to_unique_path(&staging_for_move, &dir, &base, ext)
            })
            .await
            .map_err(|err| ProtocolError::Io(io::Error::other(err)))?
            .map_err(ProtocolError::Io)?;
            staging_guard.disarm();

            emit(BackendEvent::FileDownloaded {
                dest: saved_path,
                server_origin: super::server_origin_of(client.base_url()),
            });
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
#[cfg_attr(not(any(test, all(unix, not(target_os = "macos")))), allow(dead_code))]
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
        std::env::temp_dir()
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join("Downloads");
        }
        std::env::temp_dir()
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

struct StagingFileGuard(Option<PathBuf>);

impl StagingFileGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for StagingFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Reads up to the first 4 bytes of a downloaded file to detect ZIP magic bytes.
fn read_magic_prefix(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = fs::File::open(path)?;
    let mut buf = [0u8; 4];
    let mut total = 0;
    while total < buf.len() {
        let n = file.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(buf[..total].to_vec())
}

/// Moves a completed temporary download file into `dir` under a unique filename
/// (`{base}.{ext}`, `{base}-2.{ext}`, …) without overwriting existing files.
fn move_to_unique_path(
    staging: &Path,
    dir: &Path,
    base: &str,
    ext: &str,
) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    for idx in 1..=10_000u32 {
        let name = if idx == 1 {
            format!("{base}.{ext}")
        } else {
            format!("{base}-{idx}.{ext}")
        };
        let path = dir.join(name);
        match fs::hard_link(staging, &path) {
            Ok(()) => {
                let _ = fs::remove_file(staging);
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // Fallback for filesystems that do not support hard links (e.g., FAT32/exFAT).
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(file) => {
                        drop(file);
                        if let Err(err) = fs::rename(staging, &path) {
                            let _ = fs::remove_file(&path);
                            return Err(err);
                        }
                        return Ok(path);
                    }
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(err) => return Err(err),
                }
            }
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
            Some(home.join("MyDownloads"))
        );

        #[cfg(unix)]
        {
            let abs = "XDG_DOWNLOAD_DIR=\"/mnt/data/dl\"\n";
            assert_eq!(
                parse_xdg_download_dir(abs, Some(home)),
                Some(PathBuf::from("/mnt/data/dl"))
            );
        }
    }

    #[tokio::test]
    async fn t119_x263_download_artifact_streams_and_cleans_partial_on_error() {
        use std::collections::HashMap;
        use std::sync::Mutex;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = std::env::temp_dir().join(format!(
            "ppd-t119-x263-artifact-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let addr = listener.local_addr().expect("local addr");
        let drop_midstream = Arc::new(tokio::sync::Notify::new());
        let drop_srv = drop_midstream.clone();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: 65536\r\nConnection: close\r\n\r\n";
            sock.write_all(head.as_bytes()).await.expect("write head");
            let mut first_half = vec![b'Z'; 32768];
            first_half[..4].copy_from_slice(b"PK\x03\x04");
            sock.write_all(&first_half).await.expect("write first half");
            sock.flush().await.expect("flush first half");
            drop_srv.notified().await;
            drop(sock);
        });

        let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
        let bg = Arc::new(Mutex::new(HashMap::new()));
        let backend_events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let srv_events: Arc<Mutex<Vec<pp_protocol::ServerEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let backend_cb = backend_events.clone();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            backend_cb.lock().unwrap().push(ev);
        });
        let srv_cb = srv_events.clone();
        let emit_srv: Arc<dyn Fn(pp_protocol::ServerEvent) + Send + Sync> = Arc::new(move |ev| {
            srv_cb.lock().unwrap().push(ev);
        });

        let dl_task = tokio::spawn({
            let dir = dir.clone();
            async move {
                crate::worker::dispatch::execute_command(
                    client,
                    None,
                    0,
                    bg,
                    BackendCommand::DownloadArtifact {
                        conv_id: 7,
                        artifact_id: "bundle".into(),
                        artifact_type: "html".into(),
                        version: Some(1),
                        dest_dir: Some(dir),
                    },
                    &emit,
                    &emit_srv,
                )
                .await;
            }
        });

        // CIFIX-4: the size comes from `fs::metadata`, which opens the file. On Windows,
        // `DirEntry::metadata` gives the size from the directory listing (`FindNextFileW`), and
        // NTFS updates that size only when the writer closes the file: it stays 0 while the
        // download writes. The name is the temp-file pattern of `stream_response_to_file`.
        let is_streaming_temp = |path: &std::path::Path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".pp-download-") && name.ends_with(".part"))
                && std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0)
        };
        let mut saw_temp_file = false;
        for _ in 0..500 {
            if dl_task.is_finished() {
                break;
            }
            let entries: Vec<_> = fs::read_dir(&dir)
                .expect("read dir")
                .filter_map(Result::ok)
                .collect();
            if entries.iter().any(|entry| is_streaming_temp(&entry.path())) {
                assert!(
                    !dir.join("bundle-v1.zip").exists() && !dir.join("bundle-v1.html").exists(),
                    "final artifact file must not exist before the stream finishes"
                );
                saw_temp_file = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        drop_midstream.notify_one();
        dl_task.await.expect("artifact download task done");
        server.await.expect("mock server done");

        let leftover: Vec<_> = fs::read_dir(&dir)
            .expect("read dir after error")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        let _ = fs::remove_dir_all(&dir);

        assert!(
            saw_temp_file,
            "X-263: DownloadArtifact must stream chunks to a temp file in the destination folder"
        );
        assert!(
            leftover.is_empty(),
            "X-263: failed artifact download must leave no partial or temp file, found {leftover:?}"
        );
        assert!(
            backend_events.lock().unwrap().is_empty(),
            "failed artifact download must not emit FileDownloaded"
        );
        assert!(
            srv_events
                .lock()
                .unwrap()
                .iter()
                .any(|ev| matches!(ev, pp_protocol::ServerEvent::ActionError(_))),
            "failed artifact download must emit ActionError"
        );
    }
}
