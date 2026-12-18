//! Windows: the verified setup program runs silently over the installed app (WINDOWS worker).

use std::path::Path;

use super::{ApplyOutcome, Release, UpdateError, UpdateResult, releases_page};

/// Installs `file` (the verified `pi-pocket-desktop-windows-x64-setup.exe`) over the app in `dir`.
pub(super) fn apply(dir: &Path, file: &Path, release: &Release) -> Result<ApplyOutcome, UpdateError> {
    let _ = (dir, file);
    Ok(ApplyOutcome::Manual {
        reason: "This copy of Pi Pocket Desktop cannot update itself yet.".to_string(),
        command: None,
        url: releases_page(release),
    })
}

/// Whether `dir` is a folder that the setup program installed.
pub(super) fn is_installer_dir(dir: &Path) -> bool {
    let _ = dir;
    false
}

/// The result that the update helper left in `cache` (read once, then removed).
pub(super) fn take_last_result(cache: &Path) -> Option<UpdateResult> {
    let _ = cache;
    None
}
