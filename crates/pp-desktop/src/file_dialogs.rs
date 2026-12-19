//! Native file dialogs: whether the system has a file chooser, and what the app does when it
//! has none (SI-02).
//!
//! Rune shows one file dialog at a time. On Linux the dialog is the XDG desktop portal
//! `FileChooser`. Without it, a press must not wait for a dialog that never comes.

use std::path::{Path, PathBuf};

/// The notice when the system has no file chooser.
pub(crate) const NO_CHOOSER_NOTICE: &str =
    "No file chooser is available on this system (XDG desktop portal FileChooser).";

/// Rune's answer to a request while another file dialog is still pending.
const BUSY_REASON: &str = "a file dialog is already open";

/// Rune's answer when the portal has no `FileChooser` (`rune-shell` `portal.rs`).
const PORTAL_UNAVAILABLE_REASON: &str = "no XDG desktop portal FileChooser is available";

/// Starts the chooser probe on a worker thread, so the answer is ready before the first press.
pub(crate) fn start_probe() {
    #[cfg(all(target_os = "linux", not(test)))]
    probe::start();
}

/// `Some(true)`: a file chooser is there. `Some(false)`: the system has none, so the app must
/// not ask for a dialog. `None`: not known (the probe still runs, or it timed out): the app
/// asks for the dialog.
#[cfg(all(target_os = "linux", not(test)))]
pub(crate) fn chooser_available() -> Option<bool> {
    probe::result()
}

#[cfg(all(not(target_os = "linux"), not(test)))]
pub(crate) fn chooser_available() -> Option<bool> {
    Some(true)
}

#[cfg(test)]
pub(crate) fn chooser_available() -> Option<bool> {
    test_hooks::CHOOSER.with(|c| c.get())
}

/// The folder that a download without a dialog goes to.
pub(crate) fn downloads_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = test_hooks::DOWNLOADS.with(|d| d.borrow().clone()) {
        return dir;
    }
    crate::worker::default_downloads_dir()
}

/// True when a dialog error says that the system has no file chooser.
pub(crate) fn is_no_chooser_error(raw: &str) -> bool {
    raw.trim().trim_end_matches('.') == PORTAL_UNAVAILABLE_REASON
}

/// The notice text for a refused dialog: `"{prefix}: {reason}."`. A refusal because another
/// dialog is still pending says what to do.
pub(crate) fn refusal_notice(prefix: &str, raw: &str) -> String {
    let reason = raw.trim().trim_end_matches('.');
    if reason == BUSY_REASON {
        return format!(
            "{prefix}: another file dialog is still open. Close it first. If you cannot see it, restart Pi Pocket."
        );
    }
    let reason = if reason.is_empty() {
        "unknown error"
    } else {
        reason
    };
    format!("{prefix}: {reason}.")
}

/// A path in `dir` for `name` that no file uses yet: `name.ext`, then `name (1).ext`,
/// `name (2).ext`, as a browser names downloads.
pub(crate) fn free_download_path(dir: &Path, name: &str) -> PathBuf {
    let name = if is_one_plain_name(name) { name } else { "file" };
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, Some(ext)),
        _ => (name, None),
    };
    for n in 1..10_000u32 {
        let candidate = dir.join(match ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        });
        if !candidate.exists() {
            return candidate;
        }
    }
    first
}

/// True when `name` is 1 normal path component, with no separator of any platform (SEC-FIX-1).
fn is_one_plain_name(name: &str) -> bool {
    use std::path::Component;
    !name.contains(['/', '\\', ':'])
        && matches!(
            Path::new(name).components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        )
}

/// Reads a probe tool's result: success means a chooser. Only an error that says the bus, the
/// portal or its `FileChooser` is missing means none; any other error (a timeout) is not known.
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
pub(crate) fn classify_probe(success: bool, stderr: &str) -> Option<bool> {
    if success {
        return Some(true);
    }
    const ABSENT: &[&str] = &[
        "failed to connect",
        "error connecting",
        "cannot autolaunch",
        "not activatable",
        "serviceunknown",
        "not provided by any",
        "no such interface",
        "unknown interface",
        "unknownproperty",
        "unknown property",
        "no such property",
    ];
    let err = stderr.to_ascii_lowercase();
    ABSENT.iter().any(|m| err.contains(m)).then_some(false)
}

#[cfg(all(target_os = "linux", not(test)))]
mod probe {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::Once;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::time::{Duration, Instant};

    const DEST: &str = "org.freedesktop.portal.Desktop";
    const OBJECT: &str = "/org/freedesktop/portal/desktop";
    const IFACE: &str = "org.freedesktop.portal.FileChooser";
    const LIMIT: Duration = Duration::from_secs(2);

    const UNKNOWN: u8 = 0;
    const YES: u8 = 1;
    const NO: u8 = 2;

    static STATE: AtomicU8 = AtomicU8::new(UNKNOWN);
    static START: Once = Once::new();

    pub(super) fn start() {
        START.call_once(|| {
            let _ = std::thread::Builder::new()
                .name("pp-file-chooser-probe".into())
                .spawn(|| {
                    let state = match run() {
                        Some(true) => YES,
                        Some(false) => NO,
                        None => UNKNOWN,
                    };
                    STATE.store(state, Ordering::Release);
                });
        });
    }

    pub(super) fn result() -> Option<bool> {
        start();
        match STATE.load(Ordering::Acquire) {
            YES => Some(true),
            NO => Some(false),
            _ => None,
        }
    }

    /// Reads the `version` property of the portal's `FileChooser` with `busctl`, else `gdbus`.
    fn run() -> Option<bool> {
        let busctl = [
            "--user",
            "--timeout=2",
            "get-property",
            DEST,
            OBJECT,
            IFACE,
            "version",
        ];
        if let Some(answer) = run_with_limit("busctl", &busctl) {
            return answer;
        }
        let gdbus = [
            "call",
            "--session",
            "--timeout",
            "2",
            "--dest",
            DEST,
            "--object-path",
            OBJECT,
            "--method",
            "org.freedesktop.DBus.Properties.Get",
            IFACE,
            "version",
        ];
        run_with_limit("gdbus", &gdbus).flatten()
    }

    /// `None` when the tool cannot start; else its answer. A tool that runs past the limit
    /// is stopped, and the answer is not known.
    fn run_with_limit(program: &str, args: &[&str]) -> Option<Option<bool>> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + LIMIT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut stderr = String::new();
                    if let Some(mut pipe) = child.stderr.take() {
                        let _ = pipe.read_to_string(&mut stderr);
                    }
                    return Some(super::classify_probe(status.success(), &stderr));
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Some(None);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_hooks {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    thread_local! {
        pub(super) static CHOOSER: Cell<Option<bool>> = const { Cell::new(Some(true)) };
        pub(super) static DOWNLOADS: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    /// Sets what `chooser_available` answers on this test thread.
    pub(crate) fn set_chooser(available: Option<bool>) {
        CHOOSER.with(|c| c.set(available));
    }

    /// Sets the Downloads folder on this test thread.
    pub(crate) fn set_downloads_dir(dir: Option<PathBuf>) {
        DOWNLOADS.with(|d| *d.borrow_mut() = dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use pp_protocol::types::{ConversationId, FileViewResponse};
    use pp_state::{ConnectionStatus, InspectorTab, RailDestination};
    use rune::{Env, FileDialogKind, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::worker::BackendCommand;

    /// Resets the test hooks when a test ends, also when it fails.
    struct Hooks;
    impl Hooks {
        fn set(chooser: Option<bool>, downloads: Option<PathBuf>) -> Self {
            test_hooks::set_chooser(chooser);
            test_hooks::set_downloads_dir(downloads);
            Hooks
        }
    }
    impl Drop for Hooks {
        fn drop(&mut self) {
            test_hooks::set_chooser(Some(true));
            test_hooks::set_downloads_dir(None);
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppd-t88-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 0..4 {
            rt.frame(from + step as f64 * 0.5);
        }
    }

    fn notices(rt: &Runtime<DesktopState>) -> Vec<(String, String)> {
        rt.state
            .app
            .notices
            .iter()
            .map(|n| (n.level.clone(), n.message.clone()))
            .collect()
    }

    fn downloads(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::DownloadSessionFile { path, dest, .. } = cmd {
                out.push((path, dest));
            }
        }
        out
    }

    /// The chat scene with README.md open in the Files viewer.
    #[inline(never)]
    fn viewer_runtime() -> (Runtime<DesktopState>, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::Files;
        let cid: ConversationId = st.app.active_session.expect("active demo session");
        let room = st.app.rooms.get_mut(&cid).expect("active demo room");
        let text = "# Readme\n";
        room.selected_file_path = Some("README.md".into());
        room.selected_file_view = Some(FileViewResponse {
            path: "/workspace/README.md".into(),
            display: "README.md".into(),
            kind: "text".into(),
            size: text.len() as u64,
            text: Some(text.into()),
            truncated: Some(false),
            entries: None,
        });
        st.app.notices.clear();
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        settle(&mut rt, 0.0);
        (rt, rx)
    }

    /// The Account page of a connected owner.
    #[inline(never)]
    fn account_runtime() -> Runtime<DesktopState> {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_url = "http://127.0.0.1:4101".to_string();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.connection_id = Some("conn-1".to_string());
        st.app.user.id = "u1".to_string();
        st.app.user.name = "Jordan".to_string();
        st.app.user.role = "owner".to_string();
        st.sync_account_name_from_state();
        st.app.rail_dest = RailDestination::Account;
        st.app.sidebar_folded = false;
        st.app.notices.clear();
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        settle(&mut rt, 0.0);
        rt
    }

    /// The chat scene with the composer's Attach button.
    #[inline(never)]
    fn composer_runtime() -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.notices.clear();
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        settle(&mut rt, 0.0);
        rt
    }

    #[test]
    fn t88_si02_never_answering_dialog_then_second_request_shows_notice() {
        let _hooks = Hooks::set(Some(true), None);
        let (mut rt, _rx) = viewer_runtime();
        rt.try_click("file-viewer-download")
            .expect("Download is pressable");
        rt.frame(2.5);
        assert_eq!(
            rt.file_dialog().map(|(kind, _)| kind),
            Some(FileDialogKind::Save),
            "Download asks for a Save dialog"
        );

        // The Save dialog never answers. The person goes to Account and presses Add photo.
        rt.state.app.rail_dest = RailDestination::Account;
        settle(&mut rt, 3.0);
        rt.try_click("account-avatar-upload")
            .expect("Add photo is pressable");
        settle(&mut rt, 5.0);

        let expected = "Cannot open the file dialog: another file dialog is still open. Close it first. If you cannot see it, restart Pi Pocket.";
        assert!(
            notices(&rt)
                .iter()
                .any(|(level, msg)| level == "error" && msg == expected),
            "a refused Add photo must say what to do: {:?}",
            notices(&rt)
        );
        assert_eq!(
            rt.file_dialog().map(|(kind, _)| kind),
            Some(FileDialogKind::Save),
            "the first dialog stays the pending one"
        );
    }

    #[test]
    fn t88_si02_no_chooser_download_saves_to_downloads_with_free_name() {
        let dir = temp_dir("downloads");
        std::fs::write(dir.join("README.md"), "old").expect("seed README.md");
        std::fs::write(dir.join("README (1).md"), "old").expect("seed README (1).md");
        let _hooks = Hooks::set(Some(false), Some(dir.clone()));
        let (mut rt, mut rx) = viewer_runtime();
        while rx.try_recv().is_ok() {}

        rt.try_click("file-viewer-download")
            .expect("Download is pressable");
        settle(&mut rt, 2.5);

        assert!(
            rt.file_dialog().is_none(),
            "with no chooser, Download must not ask for a dialog"
        );
        assert_eq!(
            downloads(&mut rx),
            vec![(
                "/workspace/README.md".to_string(),
                dir.join("README (2).md")
            )],
            "Download saves straight to the Downloads folder with a free name"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t88_si02_portal_unavailable_error_download_falls_back_to_downloads() {
        let dir = temp_dir("fallback");
        let _hooks = Hooks::set(None, Some(dir.clone()));
        let (mut rt, mut rx) = viewer_runtime();
        while rx.try_recv().is_ok() {}

        rt.try_click("file-viewer-download")
            .expect("Download is pressable");
        rt.frame(2.5);
        rt.refuse_file_dialog("no XDG desktop portal FileChooser is available");
        settle(&mut rt, 3.0);

        assert_eq!(
            downloads(&mut rx),
            vec![("/workspace/README.md".to_string(), dir.join("README.md"))],
            "a dialog that reports no chooser falls back to the Downloads folder"
        );
        assert!(rt.file_dialog().is_none(), "the lock is free");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t88_si02_no_chooser_add_photo_shows_notice_and_opens_no_dialog() {
        let _hooks = Hooks::set(Some(false), None);
        let mut rt = account_runtime();
        rt.try_click("account-avatar-upload")
            .expect("Add photo is pressable");
        settle(&mut rt, 2.5);

        assert!(
            rt.file_dialog().is_none(),
            "with no chooser, Add photo must not ask for a dialog"
        );
        assert!(
            notices(&rt)
                .iter()
                .any(|(level, msg)| level == "error" && msg == NO_CHOOSER_NOTICE),
            "Add photo must say that no file chooser is there: {:?}",
            notices(&rt)
        );
    }

    #[test]
    fn t88_si02_no_chooser_attach_shows_notice_and_opens_no_dialog() {
        let _hooks = Hooks::set(Some(false), None);
        let mut rt = composer_runtime();
        rt.try_click("composer-attach-btn")
            .expect("Attach is pressable");
        settle(&mut rt, 2.5);

        assert!(
            rt.file_dialog().is_none(),
            "with no chooser, Attach must not ask for a dialog"
        );
        assert!(
            notices(&rt)
                .iter()
                .any(|(level, msg)| level == "error" && msg.starts_with(NO_CHOOSER_NOTICE)),
            "Attach must say that no file chooser is there: {:?}",
            notices(&rt)
        );
    }

    /// SEC-FIX-1 (finding 4): a name with a path in it never leaves `dir`.
    #[test]
    fn sec4_free_download_path_stays_in_the_folder() {
        let dir = Path::new("/nonexistent-ppd-sec4");
        for bad in ["../x.txt", "..\\x.txt", "a/b", "a\\b", "C:\\x", "C:x", "/etc/passwd", "..", ".", ""] {
            assert_eq!(free_download_path(dir, bad), dir.join("file"), "{bad:?}");
        }
        assert_eq!(free_download_path(dir, "a b.txt"), dir.join("a b.txt"));
    }

    #[test]
    fn t88_si02_free_download_path_counts_up_like_a_browser() {
        let dir = temp_dir("names");
        assert_eq!(free_download_path(&dir, "a.txt"), dir.join("a.txt"));
        std::fs::write(dir.join("a.txt"), "x").expect("seed");
        assert_eq!(free_download_path(&dir, "a.txt"), dir.join("a (1).txt"));
        std::fs::write(dir.join("Makefile"), "x").expect("seed");
        assert_eq!(free_download_path(&dir, "Makefile"), dir.join("Makefile (1)"));
        std::fs::write(dir.join(".env"), "x").expect("seed");
        assert_eq!(free_download_path(&dir, ".env"), dir.join(".env (1)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t88_si02_probe_reads_absent_portal_as_no_and_timeouts_as_unknown() {
        assert_eq!(classify_probe(true, ""), Some(true));
        for absent in [
            "Failed to connect to user scope bus via local transport: No such file or directory",
            "Error connecting: Cannot autolaunch D-Bus without X11 $DISPLAY",
            "Failed to get property version on interface org.freedesktop.portal.FileChooser: The name is not activatable",
            "Error: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable",
            "Failed to get property version on interface org.freedesktop.portal.FileChooser: No such interface “org.freedesktop.portal.FileChooser”",
        ] {
            assert_eq!(classify_probe(false, absent), Some(false), "{absent}");
        }
        assert_eq!(
            classify_probe(false, "Failed to get property version: Connection timed out"),
            None
        );
        assert_eq!(classify_probe(false, "Access denied"), None);
    }

    #[test]
    fn t88_si02_refusal_text() {
        assert_eq!(
            refusal_notice("Cannot open the save dialog", "portal unavailable"),
            "Cannot open the save dialog: portal unavailable."
        );
        assert_eq!(
            refusal_notice("Cannot open the save dialog", "  "),
            "Cannot open the save dialog: unknown error."
        );
        assert!(is_no_chooser_error(
            "no XDG desktop portal FileChooser is available"
        ));
        assert!(!is_no_chooser_error("portal unavailable"));
    }
}
