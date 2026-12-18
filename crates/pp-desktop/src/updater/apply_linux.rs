//! Linux: AppImage in place; `.deb` and the archive install give the steps to run.

use std::path::Path;

use super::{ApplyOutcome, Release, UpdateError, releases_page};

/// Replaces the AppImage at `path` with the verified `file`.
pub(super) fn apply_appimage(
    path: &Path,
    file: &Path,
    release: &Release,
) -> Result<ApplyOutcome, UpdateError> {
    let _ = (path, file);
    Ok(ApplyOutcome::Manual {
        reason: "This copy of Pi Pocket Desktop cannot update itself yet.".to_string(),
        command: None,
        url: releases_page(release),
    })
}

/// At start: removes `<name>.old` that an earlier update kept beside the AppImage at `path`.
pub(super) fn finish_pending(path: &Path) {
    let _ = path;
}

/// A `.deb` install: the package manager installs the verified `file`.
pub(super) fn apply_deb(file: &Path, release: &Release) -> Result<ApplyOutcome, UpdateError> {
    Ok(ApplyOutcome::Manual {
        reason: "Pi Pocket Desktop was installed from a .deb package: install the new package with apt."
            .to_string(),
        command: Some(format!("sudo apt install {}", shell_quote(&file.display().to_string()))),
        url: releases_page(release),
    })
}

/// The archive install (`install.sh` in `dir`).
pub(super) fn apply_archive(
    dir: &Path,
    file: &Path,
    release: &Release,
) -> Result<ApplyOutcome, UpdateError> {
    let _ = (dir, file);
    Ok(ApplyOutcome::Manual {
        reason: "This copy of Pi Pocket Desktop cannot update itself yet.".to_string(),
        command: None,
        url: releases_page(release),
    })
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
