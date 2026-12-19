//! Linux: the AppImage replaces itself; the `.deb` and the archive install give the command to run.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{ApplyOutcome, Release, RestartCommand, UpdateError, releases_page};

/// How long the new AppImage may take to print its version.
const VERSION_WAIT: Duration = Duration::from_secs(60);

/// Replaces the AppImage at `path` with the verified `file`. The new file is written beside the
/// old one, made executable, and run with `--version`; only when it prints the new version does
/// it take the old one's name (an atomic rename). The old file stays as `<name>.old` until the new
/// app has started 1 time ([`finish_pending`]). A folder that is not writable gives `Manual`.
pub(super) fn apply_appimage(
    path: &Path,
    file: &Path,
    release: &Release,
) -> Result<ApplyOutcome, UpdateError> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(UpdateError::Io("the AppImage path has no folder".to_string()));
    };
    let name = name.to_string_lossy().to_string();
    let new = dir.join(format!(".{name}.new"));
    let old = dir.join(format!("{name}.old"));

    if let Err(err) = std::fs::copy(file, &new) {
        let _ = std::fs::remove_file(&new);
        if matches!(
            err.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
        ) {
            return Ok(ApplyOutcome::Manual {
                reason: format!(
                    "The folder {} is not writable, so the app cannot replace its AppImage. Download the new AppImage and replace it by hand.",
                    dir.display()
                ),
                command: None,
                url: releases_page(release),
            });
        }
        return Err(UpdateError::Io(err.to_string()));
    }
    let result = install_new_appimage(path, &new, &old, &release.version);
    if result.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    result?;
    let _ = std::fs::remove_file(file);
    Ok(ApplyOutcome::RestartInto(restart_command(path, &super::launch_args())))
}

fn install_new_appimage(
    path: &Path,
    new: &Path,
    old: &Path,
    version: &str,
) -> Result<(), UpdateError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| UpdateError::Io(e.to_string()))?;
    }
    check_version(new, version)?;
    let _ = std::fs::remove_file(old);
    if std::fs::hard_link(path, old).is_err() {
        std::fs::copy(path, old).map_err(|e| UpdateError::Io(e.to_string()))?;
    }
    std::fs::rename(new, path).map_err(|e| {
        let _ = std::fs::remove_file(old);
        UpdateError::Io(e.to_string())
    })
}

/// Runs `program --version` (then `--appimage-extract-and-run --version` when FUSE is missing)
/// and checks that it prints `version`.
fn check_version(program: &Path, version: &str) -> Result<(), UpdateError> {
    for args in [&["--version"][..], &["--appimage-extract-and-run", "--version"][..]] {
        if let Some(out) = run_for_output(program, args)
            && out.split_whitespace().any(|word| word == version)
        {
            return Ok(());
        }
    }
    Err(UpdateError::Io(format!(
        "the new AppImage does not start or does not report version {version}"
    )))
}

/// The standard output of `program args`, if it ends well within [`VERSION_WAIT`].
fn run_for_output(program: &Path, args: &[&str]) -> Option<String> {
    use std::io::Read as _;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < VERSION_WAIT => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    status.filter(|s| s.success()).map(|_| text)
}

/// A shell line that waits for this app to end, then starts the AppImage at `path` with the
/// app's own arguments (`launch`), each 1 argument of the shell, never in the script text.
pub(super) fn restart_command(path: &Path, launch: &[String]) -> RestartCommand {
    let mut args = vec![
        "-c".to_string(),
        "pid=$1; app=$2; shift 2; n=0; while kill -0 \"$pid\" 2>/dev/null && [ $n -lt 300 ]; do sleep 0.2; n=$((n+1)); done; exec \"$app\" \"$@\"".to_string(),
        "pi-pocket-desktop-restart".to_string(),
        std::process::id().to_string(),
        path.display().to_string(),
    ];
    args.extend(launch.iter().cloned());
    RestartCommand {
        program: PathBuf::from("/bin/sh"),
        args,
    }
}

/// At start: removes `<name>.old` that an earlier update kept beside the AppImage at `path`.
/// This app runs from the new file, so the old one is no longer needed.
pub(super) fn finish_pending(path: &Path) {
    if let (Some(dir), Some(name)) = (path.parent(), path.file_name()) {
        let name = name.to_string_lossy();
        let _ = std::fs::remove_file(dir.join(format!("{name}.old")));
        let _ = std::fs::remove_file(dir.join(format!(".{name}.new")));
    }
}

/// A `.deb` install: the verified package goes to the Downloads folder, and the person installs
/// it with apt (the app never asks for a root password).
pub(super) fn apply_deb(file: &Path, release: &Release) -> Result<ApplyOutcome, UpdateError> {
    apply_deb_into(file, release, &downloads_dir()?)
}

pub(super) fn apply_deb_into(
    file: &Path,
    release: &Release,
    downloads: &Path,
) -> Result<ApplyOutcome, UpdateError> {
    let saved = move_to(file, downloads)?;
    Ok(ApplyOutcome::Manual {
        reason: format!(
            "Pi Pocket Desktop was installed from a .deb package. The checked package is in {}: install it with apt, then start the app again.",
            downloads.display()
        ),
        command: Some(format!("sudo apt install {}", shell_quote(&saved.display().to_string()))),
        url: releases_page(release),
    })
}

/// The archive install (`install.sh`): the verified archive goes to the Downloads folder, and
/// the person runs its `install.sh`, which also installs its server and Node.js.
pub(super) fn apply_archive(
    dir: &Path,
    file: &Path,
    release: &Release,
) -> Result<ApplyOutcome, UpdateError> {
    let _ = dir;
    apply_archive_into(file, release, &downloads_dir()?)
}

pub(super) fn apply_archive_into(
    file: &Path,
    release: &Release,
    downloads: &Path,
) -> Result<ApplyOutcome, UpdateError> {
    let saved = move_to(file, downloads)?;
    let name = saved
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let folder = name.trim_end_matches(".tar.gz").to_string();
    Ok(ApplyOutcome::Manual {
        reason: format!(
            "Pi Pocket Desktop was installed with install.sh. The checked archive is in {}: unpack it and run its install.sh, then start the app again.",
            downloads.display()
        ),
        command: Some(format!(
            "cd {} && tar -xzf {} && ./{}/install.sh",
            shell_quote(&downloads.display().to_string()),
            shell_quote(&name),
            shell_quote(&folder)
        )),
        url: releases_page(release),
    })
}

fn downloads_dir() -> Result<PathBuf, UpdateError> {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .ok_or_else(|| UpdateError::Io("this computer has no Downloads folder".to_string()))
}

/// Moves the verified `file` into `dir` (a copy when they are on different disks).
fn move_to(file: &Path, dir: &Path) -> Result<PathBuf, UpdateError> {
    let name = file
        .file_name()
        .ok_or_else(|| UpdateError::Io("the download has no file name".to_string()))?;
    std::fs::create_dir_all(dir).map_err(|e| UpdateError::Io(e.to_string()))?;
    let dest = dir.join(name);
    if std::fs::rename(file, &dest).is_err() {
        std::fs::copy(file, &dest).map_err(|e| UpdateError::Io(e.to_string()))?;
        let _ = std::fs::remove_file(file);
    }
    Ok(dest)
}

/// `s` quoted for a POSIX shell.
pub(super) fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | ':'))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}
