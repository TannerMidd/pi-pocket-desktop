//! macOS: the verified disk image replaces the app bundle (MACOS worker).

use std::path::{Path, PathBuf};

use super::{ApplyOutcome, Release, UpdateError, releases_page};

/// Installs `file` (the verified `.dmg`) in place of the app bundle `bundle`.
pub(super) fn apply(bundle: &Path, file: &Path, release: &Release) -> Result<ApplyOutcome, UpdateError> {
    let _ = (bundle, file);
    Ok(ApplyOutcome::Manual {
        reason: "This copy of Pi Pocket Desktop cannot update itself yet.".to_string(),
        command: None,
        url: releases_page(release),
    })
}

/// The `.app` bundle that holds the running executable `exe`, if it is ours.
pub(super) fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let _ = exe;
    None
}

/// At start: removes what an earlier update left beside `bundle` once the new app runs.
pub(super) fn finish_pending(bundle: &Path) {
    let _ = bundle;
}
