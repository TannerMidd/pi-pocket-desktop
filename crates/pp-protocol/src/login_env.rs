//! The environment of the user's login shell, for the server that the app starts on macOS.
//!
//! An app started from Finder or the Dock gets the short `PATH` of launchd
//! (`/usr/bin:/bin:/usr/sbin:/sbin`) and nothing from the shell profile, so the agents do not
//! find Homebrew's `git`, `node` or `rg`. The Pi Pocket macOS app starts its launcher through
//! the login shell (`packaging/macos/app/main.swift`). This app reads that environment once
//! (`$SHELL -l -c`, at most [`LIMIT`]) and gives it to the server. From a terminal it changes
//! nothing. Values are never logged.

use std::ffi::OsString;
#[cfg(unix)]
use std::path::Path;
use std::time::Duration;

/// The longest time that the login shell can take; after it, the app's own environment stays.
pub const LIMIT: Duration = Duration::from_secs(5);

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MARKER: &str = "__PI_POCKET_DESKTOP_LOGIN_ENV__";

/// The shell prints the marker, then `env -0`: text from the profile before the marker is skipped.
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SCRIPT: &str = "printf '%s' \"$0\"; exec /usr/bin/env -0";

/// Shell bookkeeping, and the app's own `PI_POCKET_*` settings (data folder, token, URL), stay
/// as the app has them.
fn keep_login_var(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "_" | "SHLVL" | "PWD" | "OLDPWD")
        && !name.starts_with("PI_POCKET_")
}

/// The `NAME=value` pairs after `marker` in `out` (NUL-separated, as `env -0` prints them).
/// No marker (a timeout, a shell that failed): no pairs. A pair that is not UTF-8 is skipped.
pub fn parse_login_env(out: &[u8], marker: &str) -> Vec<(OsString, OsString)> {
    let marker = marker.as_bytes();
    let Some(start) = (!marker.is_empty())
        .then(|| out.windows(marker.len()).position(|w| w == marker))
        .flatten()
    else {
        return Vec::new();
    };
    out[start + marker.len()..]
        .split(|b| *b == 0)
        .filter_map(|entry| {
            let entry = std::str::from_utf8(entry).ok()?;
            let (name, value) = entry.split_once('=')?;
            keep_login_var(name).then(|| (OsString::from(name), OsString::from(value)))
        })
        .collect()
}

/// Runs `shell -l -c script` and parses its output; empty when it fails or takes longer than
/// `limit` (a profile that waits for input, or a slow network mount).
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn run_login_shell(shell: &Path, script: &str, limit: Duration) -> Vec<(OsString, OsString)> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut cmd = Command::new(shell);
    cmd.args(["-l", "-c", script, MARKER])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(home) = dirs::home_dir() {
        cmd.current_dir(home);
    }
    let Ok(mut child) = cmd.spawn() else {
        return Vec::new();
    };
    let Some(mut stdout) = child.stdout.take() else {
        return Vec::new();
    };
    // A reader thread: a process that the profile starts can keep the pipe open after the shell ends.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let out = rx.recv_timeout(limit).unwrap_or_default();
    let _ = child.kill();
    let _ = child.wait();
    parse_login_env(&out, MARKER)
}

/// The login shell's environment, read once; empty when the app runs in a terminal.
#[cfg(target_os = "macos")]
pub fn login_env() -> &'static [(OsString, OsString)] {
    static ENV: std::sync::OnceLock<Vec<(OsString, OsString)>> = std::sync::OnceLock::new();
    ENV.get_or_init(|| {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() {
            return Vec::new();
        }
        // As the Pi Pocket app: the user's shell when it takes sh's `-c`, else zsh.
        let shell = std::env::var_os("SHELL")
            .map(std::path::PathBuf::from)
            .filter(|s| {
                s.is_file()
                    && s.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| ["zsh", "bash", "sh", "ksh", "dash"].contains(&n))
            })
            .unwrap_or_else(|| "/bin/zsh".into());
        let vars = run_login_shell(&shell, SCRIPT, LIMIT);
        tracing::info!("login shell environment: {} variables", vars.len());
        vars
    })
}

/// The `PATH` that a child process starts from: the login shell's on macOS, else the app's.
pub fn inherited_path() -> Option<OsString> {
    #[cfg(target_os = "macos")]
    if let Some((_, path)) = login_env().iter().find(|(name, _)| name == "PATH") {
        return Some(path.clone());
    }
    std::env::var_os("PATH")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        list.iter()
            .map(|(k, v)| (OsString::from(*k), OsString::from(*v)))
            .collect()
    }

    #[test]
    fn empty_output_or_no_marker_gives_nothing() {
        assert!(parse_login_env(b"", MARKER).is_empty());
        assert!(parse_login_env(b"PATH=/opt/homebrew/bin\0", MARKER).is_empty());
        assert!(parse_login_env(b"PATH=/x\0", "").is_empty());
    }

    #[test]
    fn banner_before_the_marker_is_skipped_and_values_keep_newlines_and_equals() {
        let out = format!(
            "Welcome!\nPATH=/evil\n{MARKER}PATH=/opt/homebrew/bin:/usr/bin\0MULTI=a\nb\0EQ=x=y\0"
        );
        assert_eq!(
            parse_login_env(out.as_bytes(), MARKER),
            pairs(&[
                ("PATH", "/opt/homebrew/bin:/usr/bin"),
                ("MULTI", "a\nb"),
                ("EQ", "x=y")
            ])
        );
    }

    #[test]
    fn shell_bookkeeping_app_settings_and_bad_entries_are_dropped() {
        let mut out = format!(
            "{MARKER}_=/usr/bin/env\0SHLVL=1\0PWD=/\0OLDPWD=/\0PI_POCKET_DIR=/other\0PI_POCKET_TOKEN=t\0=x\0NOEQUALS\0"
        )
        .into_bytes();
        out.extend_from_slice(b"BAD=\xff\0LANG=en_US.UTF-8\0");
        assert_eq!(
            parse_login_env(&out, MARKER),
            pairs(&[("LANG", "en_US.UTF-8")])
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_real_shell_with_a_banner_gives_its_environment() {
        let script = "echo banner; export PP_LOGIN_TEST='a\nb'; printf '%s' \"$0\"; exec env -0";
        let vars = run_login_shell(Path::new("/bin/sh"), script, LIMIT);
        assert!(
            vars.iter()
                .any(|(k, v)| k == "PP_LOGIN_TEST" && v == "a\nb")
        );
        assert!(vars.iter().any(|(k, _)| k == "PATH"));
        assert!(!vars.iter().any(|(k, _)| k == "_" || k == "PWD"));
        // The script that the app runs.
        let vars = run_login_shell(Path::new("/bin/sh"), SCRIPT, LIMIT);
        assert!(vars.iter().any(|(k, _)| k == "PATH"));
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_that_hangs_or_fails_gives_nothing_within_the_limit() {
        let start = std::time::Instant::now();
        let hung = run_login_shell(Path::new("/bin/sh"), "sleep 30", Duration::from_millis(300));
        assert!(hung.is_empty());
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(run_login_shell(Path::new("/bin/sh"), "exit 3", LIMIT).is_empty());
        assert!(run_login_shell(Path::new("/nonexistent/shell"), SCRIPT, LIMIT).is_empty());
    }
}
