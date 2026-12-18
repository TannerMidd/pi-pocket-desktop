//! The app updates itself (UPD): it asks GitHub for the newest Pi Pocket Desktop release, downloads
//! the file for this install, checks it against the release's `SHA256SUMS`, and installs it. The
//! model is Pi Pocket's own in-app update (`src/server/updates.ts`, the web's Updates sheet).

mod apply_linux;
mod apply_macos;
mod apply_windows;

use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};

/// The version of this build.
pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The release list (not `/latest`: it hides pre-releases).
pub(crate) const RELEASES_API_URL: &str =
    "https://api.github.com/repos/TannerMidd/pi-pocket-desktop/releases?per_page=10";
/// The release page for a person.
pub(crate) const RELEASES_PAGE_URL: &str = "https://github.com/TannerMidd/pi-pocket-desktop/releases";
/// The largest file the app downloads.
pub(crate) const MAX_DOWNLOAD_BYTES: u64 = 500 * 1024 * 1024;
/// The hosts that the updater talks to.
pub(crate) const ALLOWED_HOSTS: [&str; 3] =
    ["api.github.com", "github.com", "objects.githubusercontent.com"];

/// How this copy of the app was installed: it decides the file to download and how to install it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InstallKind {
    /// An AppImage (`$APPIMAGE`).
    AppImage { path: PathBuf },
    /// The `.deb` package (the binary is under `/opt/pi-pocket-desktop`).
    Deb,
    /// The archive's `install.sh` layout in `~/.local/share/pi-pocket-desktop`.
    LinuxArchive { dir: PathBuf },
    /// A macOS app bundle.
    MacApp { bundle: PathBuf },
    /// The Windows setup program's install folder.
    WindowsInstaller { dir: PathBuf },
    /// A zip or archive folder, a source build, a dev build.
    Other,
}

/// The CPU of this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arch {
    X86_64,
    Aarch64,
    Other,
}

impl Arch {
    pub(crate) fn current() -> Self {
        match std::env::consts::ARCH {
            "x86_64" => Self::X86_64,
            "aarch64" => Self::Aarch64,
            _ => Self::Other,
        }
    }
}

/// One file of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A release that is newer than this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    /// The tag, `v<version>`.
    pub tag: String,
    /// The version, without the `v`.
    pub version: String,
    /// The release page (its notes).
    pub notes_url: String,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}

/// What failed, in words for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpdateError {
    /// GitHub refused the check for now (HTTP 403 or 429): a quiet "could not check".
    RateLimited,
    /// No connection, a time-out, or an HTTP error.
    Network(String),
    /// An answer that the app cannot read.
    BadAnswer(String),
    /// A URL outside the allowed hosts, or not `https://`.
    ForeignHost(String),
    /// The file is larger than [`MAX_DOWNLOAD_BYTES`] or than the release says.
    TooLarge,
    /// The release has no `SHA256SUMS` line for the file, or the sum differs.
    Checksum(String),
    /// A file operation failed.
    Io(String),
    /// The release has no file for this install.
    NoAsset,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RateLimited => {
                write!(f, "Could not check for updates: GitHub asks to wait. Try again later.")
            }
            Self::Network(why) => write!(f, "Could not reach GitHub: {why}"),
            Self::BadAnswer(why) => write!(f, "GitHub sent an answer the app cannot read: {why}"),
            Self::ForeignHost(host) => {
                write!(f, "The download moved to {host}, which the app does not trust.")
            }
            Self::TooLarge => write!(f, "The download is larger than expected; it was stopped."),
            Self::Checksum(why) => {
                write!(f, "The download does not match the release's checksum ({why}); it was deleted.")
            }
            Self::Io(why) => write!(f, "Could not save the update: {why}"),
            Self::NoAsset => write!(f, "This release has no file for this computer."),
        }
    }
}

/// A program that the app starts, detached, just before it quits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RestartCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// The result of an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ApplyOutcome {
    /// The new app is in place: start `RestartCommand` detached (it waits for this process to
    /// end, then starts the new app), then quit through the normal path (it stops the server).
    RestartInto(RestartCommand),
    /// The platform code already started a detached helper that waits for this process to end,
    /// installs the update and starts the app again: only quit through the normal path.
    QuitForHelper,
    /// The app cannot install it itself: show `reason`, the `command` to copy, and `url`.
    Manual {
        reason: String,
        command: Option<String>,
        url: String,
    },
}

/// What an update that ran while the app was closed left behind, read at the next start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateResult {
    pub ok: bool,
    /// Words for a person.
    pub message: String,
    /// The log of the install, if there is one.
    pub log: Option<PathBuf>,
}

/// The release page of `release`, else the list.
pub(crate) fn releases_page(release: &Release) -> String {
    if release.notes_url.starts_with("https://github.com/") {
        release.notes_url.clone()
    } else {
        RELEASES_PAGE_URL.to_string()
    }
}

/// How this copy of the app was installed.
pub(crate) fn detect_install_kind() -> InstallKind {
    let Ok(exe) = std::env::current_exe() else {
        return InstallKind::Other;
    };
    if cfg!(windows) {
        if let Some(dir) = exe.parent()
            && apply_windows::is_installer_dir(dir)
        {
            return InstallKind::WindowsInstaller { dir: dir.to_path_buf() };
        }
        return InstallKind::Other;
    }
    if cfg!(target_os = "macos") {
        return match apply_macos::bundle_of(&exe) {
            Some(bundle) => InstallKind::MacApp { bundle },
            None => InstallKind::Other,
        };
    }
    InstallKind::Other
}

/// The hooks of the platform files at start (after the window is up): a result that an update
/// left, and the clean-up of the old copy once the new app runs.
pub(crate) fn after_start(kind: &InstallKind, cache: &Path) -> Option<UpdateResult> {
    match kind {
        InstallKind::MacApp { bundle } => apply_macos::finish_pending(bundle),
        InstallKind::AppImage { path } => apply_linux::finish_pending(path),
        _ => {}
    }
    if cfg!(windows) {
        return apply_windows::take_last_result(cache);
    }
    None
}

/// The releases URL: the dev-only override `PI_POCKET_DESKTOP_UPDATE_URL` with the `dev-tooling`
/// feature, else GitHub. A release build never reads the variable.
pub(crate) fn releases_api_url() -> String {
    #[cfg(feature = "dev-tooling")]
    if let Ok(url) = std::env::var("PI_POCKET_DESKTOP_UPDATE_URL")
        && !url.trim().is_empty()
    {
        return url;
    }
    RELEASES_API_URL.to_string()
}

/// The newest release that is newer than `current`, if any.
pub(crate) async fn check_latest(current: &str) -> Result<Option<Release>, UpdateError> {
    let _ = current;
    Err(UpdateError::Network("not built yet".to_string()))
}

/// The file of `release` for an install of `kind` on `arch`.
pub(crate) fn asset_for<'a>(kind: &InstallKind, arch: Arch, release: &'a Release) -> Option<&'a Asset> {
    let _ = (kind, arch);
    release.assets.first().filter(|_| false)
}

/// Downloads `asset` into `dest_dir` and checks it against `SHA256SUMS` of the same `release`.
/// `progress(done, total)` reports the bytes. On any failure the file is gone.
pub(crate) async fn download_verified(
    asset: &Asset,
    release: &Release,
    dest_dir: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<PathBuf, UpdateError> {
    let _ = (asset, release, dest_dir, progress);
    Err(UpdateError::Network("not built yet".to_string()))
}

/// The app's own folder for update files (`<cache>/pi-pocket-desktop/updates`, mode 0700 on
/// Unix). Every platform file uses this folder.
pub(crate) fn cache_dir() -> Result<PathBuf, UpdateError> {
    let base = dirs::cache_dir()
        .ok_or_else(|| UpdateError::Io("this computer has no cache folder".to_string()))?;
    let dir = base.join("pi-pocket-desktop").join("updates");
    make_private_dir(&dir)?;
    Ok(dir)
}

/// Creates `dir` (and its parents) and makes it private to this user (0700 on Unix).
pub(crate) fn make_private_dir(dir: &Path) -> Result<(), UpdateError> {
    std::fs::create_dir_all(dir).map_err(|e| UpdateError::Io(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| UpdateError::Io(e.to_string()))?;
    }
    Ok(())
}

/// Installs the verified `file` for an install of `kind`. It blocks: call it off the UI thread.
/// An error leaves the installed app as it was.
pub(crate) fn apply(
    kind: &InstallKind,
    file: &Path,
    release: &Release,
) -> Result<ApplyOutcome, UpdateError> {
    match kind {
        InstallKind::AppImage { path } => apply_linux::apply_appimage(path, file, release),
        InstallKind::Deb => apply_linux::apply_deb(file, release),
        InstallKind::LinuxArchive { dir } => apply_linux::apply_archive(dir, file, release),
        InstallKind::MacApp { bundle } => apply_macos::apply(bundle, file, release),
        InstallKind::WindowsInstaller { dir } => apply_windows::apply(dir, file, release),
        InstallKind::Other => Ok(ApplyOutcome::Manual {
            reason: "This copy of Pi Pocket Desktop was not installed by a package; download the new version."
                .to_string(),
            command: None,
            url: releases_page(release),
        }),
    }
}

/// Semver order with pre-release order: `0.1.0-alpha.2 < 0.1.0-alpha.10 < 0.1.0-beta.1 < 0.1.0`.
pub(crate) fn compare_versions(a: &str, b: &str) -> Ordering {
    let _ = (a, b);
    Ordering::Equal
}
