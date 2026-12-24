//! The app updates itself (UPD): it asks GitHub for the newest Pi Pocket Desktop release, downloads
//! the file for this install, checks it against the release's `SHA256SUMS`, and installs it. The
//! model is Pi Pocket's own in-app update (`src/server/updates.ts`, the web's Updates sheet).

mod apply_linux;
mod apply_macos;
mod apply_windows;
#[cfg(test)]
mod tests;
mod wiring;

use std::cmp::Ordering;
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt as _;
use serde_json::Value;

pub(crate) use self::wiring::{AppUpdateState, ManualSteps, Quit, Worker};

/// The version of this build.
pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The release list (not `/latest`: it hides pre-releases).
pub(crate) const RELEASES_API_URL: &str =
    "https://api.github.com/repos/TannerMidd/pi-pocket-desktop/releases?per_page=10";
/// The release page for a person.
pub(crate) const RELEASES_PAGE_URL: &str = "https://github.com/TannerMidd/pi-pocket-desktop/releases";
/// The largest file the app downloads.
pub(crate) const MAX_DOWNLOAD_BYTES: u64 = 500 * 1024 * 1024;
/// The hosts that the updater talks to. GitHub sends a release file from
/// `release-assets.githubusercontent.com` now, and from `objects.githubusercontent.com` before.
pub(crate) const ALLOWED_HOSTS: [&str; 4] = [
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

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
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A release that is newer than this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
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
pub enum UpdateError {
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
pub struct RestartCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// The result of an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// The new app is in place: start `RestartCommand` detached (it waits for this process to
    /// end, then starts the new app), then quit through the normal path (it stops the server).
    RestartInto(RestartCommand),
    /// The platform code already started a detached helper (Windows, macOS: their workers). that waits for this process to end,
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
pub struct UpdateResult {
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
    linux_install_kind(
        &exe,
        std::env::var_os("APPIMAGE").map(PathBuf::from),
        dirs::home_dir(),
        dirs::data_local_dir(),
    )
}

/// The Linux install of `exe`: an AppImage (`$APPIMAGE`), the `.deb` (`/opt/pi-pocket-desktop`),
/// the archive's `install.sh` (`~/.local/bin` and `~/.local/share/pi-pocket-desktop`), else `Other`.
pub(crate) fn linux_install_kind(
    exe: &Path,
    appimage: Option<PathBuf>,
    home: Option<PathBuf>,
    data: Option<PathBuf>,
) -> InstallKind {
    if let Some(path) = appimage.filter(|p| p.is_file()) {
        return InstallKind::AppImage { path };
    }
    let exe = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    if exe.starts_with("/opt/pi-pocket-desktop") {
        return InstallKind::Deb;
    }
    if let (Some(home), Some(data)) = (home, data) {
        let dir = data.join("pi-pocket-desktop");
        let bin = home.join(".local").join("bin").join("pi-pocket-desktop");
        let bin = std::fs::canonicalize(&bin).unwrap_or(bin);
        if exe == bin && dir.is_dir() {
            return InstallKind::LinuxArchive { dir };
        }
    }
    InstallKind::Other
}

/// The hooks of the platform files at start (after the window is up): a result that an update
/// left, and the clean-up of the old copy once the new app runs.
pub(crate) fn after_start(kind: &InstallKind, cache: &Path) -> Option<UpdateResult> {
    after_start_on(kind, cache, cfg!(windows))
}

/// [`after_start`] with the platform as a value, so that the tests run every branch.
pub(crate) fn after_start_on(
    kind: &InstallKind,
    cache: &Path,
    windows: bool,
) -> Option<UpdateResult> {
    match kind {
        InstallKind::MacApp { bundle } => apply_macos::finish_pending(bundle),
        InstallKind::AppImage { path } => apply_linux::finish_pending(path),
        _ => {}
    }
    if windows {
        return apply_windows::take_last_result(cache);
    }
    None
}

/// The app's own folder for update files (`<cache>/pi-pocket-desktop/updates`, mode 0700 on
/// Unix). Every platform file uses this folder.
/// The arguments this app was started with (not the program), for the restart after an update:
/// an app started with `--url` comes back to the same server (PR2-ROWS i). `--token` is refused
/// on the command line, so no secret is in them.
pub(crate) fn launch_args() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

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

/// The hosts that a request may go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hosts {
    /// `https://` on [`ALLOWED_HOSTS`] only (every release build).
    GitHub,
    /// A stand-in server on this computer (`127.0.0.1`, `localhost`): tests, and the dev-only
    /// override with the `dev-tooling` feature.
    Loopback,
}

impl Hosts {
    /// Whether a request to `url` is allowed; else the host (or the URL) that is refused.
    pub(crate) fn check(self, url: &str) -> Result<(), UpdateError> {
        let parsed = url::Url::parse(url).map_err(|_| UpdateError::ForeignHost(url.to_string()))?;
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        let ok = match self {
            Self::GitHub => parsed.scheme() == "https" && ALLOWED_HOSTS.contains(&host.as_str()),
            Self::Loopback => {
                matches!(parsed.scheme(), "http" | "https")
                    && matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]")
            }
        };
        if ok {
            Ok(())
        } else if host.is_empty() {
            Err(UpdateError::ForeignHost(url.to_string()))
        } else {
            Err(UpdateError::ForeignHost(host))
        }
    }
}

/// Where the app asks for releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    pub api_url: String,
    pub hosts: Hosts,
}

impl Source {
    /// GitHub, or the dev-only override (`dev-tooling` builds only).
    pub(crate) fn current() -> Self {
        Self::from_override(override_url())
    }

    /// The source for an override URL. A release build ignores `url`.
    pub(crate) fn from_override(url: Option<String>) -> Self {
        let url = url.filter(|u| !u.trim().is_empty() && cfg!(feature = "dev-tooling"));
        match url {
            Some(api_url) => {
                let hosts = if Hosts::Loopback.check(&api_url).is_ok() {
                    Hosts::Loopback
                } else {
                    Hosts::GitHub
                };
                Self { api_url, hosts }
            }
            None => Self {
                api_url: RELEASES_API_URL.to_string(),
                hosts: Hosts::GitHub,
            },
        }
    }
}

/// `PI_POCKET_DESKTOP_UPDATE_URL`, read ONLY by a `dev-tooling` build.
fn override_url() -> Option<String> {
    #[cfg(feature = "dev-tooling")]
    {
        std::env::var("PI_POCKET_DESKTOP_UPDATE_URL").ok()
    }
    #[cfg(not(feature = "dev-tooling"))]
    {
        None
    }
}

fn user_agent() -> String {
    format!("pi-pocket-desktop/{CURRENT_VERSION}")
}

/// An HTTP client that follows a redirect only to an allowed host.
fn client(hosts: Hosts, total: Option<Duration>) -> Result<reqwest::Client, UpdateError> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > 10 {
            return attempt.error("too many redirects");
        }
        match hosts.check(attempt.url().as_str()) {
            Ok(()) => attempt.follow(),
            Err(err) => attempt.error(err.to_string()),
        }
    });
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent())
        .redirect(policy)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30));
    if let Some(total) = total {
        builder = builder.timeout(total);
    }
    builder
        .build()
        .map_err(|e| UpdateError::Network(e.to_string()))
}

/// A `reqwest` error in words; a refused redirect is [`UpdateError::ForeignHost`].
fn network_error(err: &reqwest::Error) -> UpdateError {
    if err.is_redirect() {
        let mut why = String::new();
        let mut cur: Option<&dyn std::error::Error> = std::error::Error::source(err);
        while let Some(e) = cur {
            why = e.to_string();
            cur = e.source();
        }
        let host = why
            .strip_prefix("The download moved to ")
            .and_then(|rest| rest.split(',').next())
            .unwrap_or("another host")
            .to_string();
        return UpdateError::ForeignHost(host);
    }
    if err.is_timeout() {
        return UpdateError::Network("the request timed out".to_string());
    }
    if err.is_connect() {
        return UpdateError::Network("no connection".to_string());
    }
    UpdateError::Network("the request failed".to_string())
}

/// The newest release that is newer than `current` and has a file for this install, if any
/// (from [`Source::current`]). A release without one (an Intel Mac after alpha.2) is skipped.
pub(crate) async fn check_latest(current: &str) -> Result<Option<Release>, UpdateError> {
    let kind = detect_install_kind();
    let arch = Arch::current();
    check_latest_from(&Source::current(), current, |r: &Release| {
        has_file_for(&kind, std::env::consts::OS, arch, r)
    })
    .await
}

/// [`check_latest`] against `source`, over the releases that `keep` accepts.
pub(crate) async fn check_latest_from(
    source: &Source,
    current: &str,
    keep: impl Fn(&Release) -> bool,
) -> Result<Option<Release>, UpdateError> {
    source.hosts.check(&source.api_url)?;
    let resp = client(source.hosts, Some(Duration::from_secs(10)))?
        .get(&source.api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    let status = resp.status().as_u16();
    if status == 403 || status == 429 {
        return Err(UpdateError::RateLimited);
    }
    if !(200..300).contains(&status) {
        return Err(UpdateError::Network(format!("GitHub answered HTTP {status}")));
    }
    let body = read_limited(resp, 4 * 1024 * 1024).await?;
    let json: Value = serde_json::from_slice(&body)
        .map_err(|_| UpdateError::BadAnswer("the release list is not JSON".to_string()))?;
    let releases = parse_releases(&json)?;
    Ok(newest_release(releases.into_iter().filter(keep).collect(), current))
}

/// Reads a whole small body, at most `limit` bytes.
async fn read_limited(resp: reqwest::Response, limit: usize) -> Result<Vec<u8>, UpdateError> {
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| network_error(&e))?;
        if out.len() + chunk.len() > limit {
            return Err(UpdateError::TooLarge);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// The releases of a GitHub release list, without drafts and without tags that are no version.
pub(crate) fn parse_releases(json: &Value) -> Result<Vec<Release>, UpdateError> {
    let list = json
        .as_array()
        .ok_or_else(|| UpdateError::BadAnswer("the release list is not a list".to_string()))?;
    let mut out = Vec::new();
    for item in list {
        if item.get("draft").and_then(Value::as_bool) != Some(false) {
            continue;
        }
        let Some(tag) = item.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        let version = tag.strip_prefix('v').unwrap_or(tag).to_string();
        if parse_version(&version).is_none() {
            continue;
        }
        let assets = item
            .get("assets")
            .and_then(Value::as_array)
            .map(|assets| {
                assets
                    .iter()
                    .filter_map(|a| {
                        Some(Asset {
                            name: a.get("name")?.as_str()?.to_string(),
                            url: a.get("browser_download_url")?.as_str()?.to_string(),
                            size: a.get("size").and_then(Value::as_u64).unwrap_or(0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(Release {
            tag: tag.to_string(),
            version,
            notes_url: item
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or(RELEASES_PAGE_URL)
                .to_string(),
            prerelease: item.get("prerelease").and_then(Value::as_bool).unwrap_or(false),
            assets,
        });
    }
    Ok(out)
}

/// The highest release that is newer than `current`. A build that is a full release ignores
/// pre-releases; a pre-release build takes both.
pub(crate) fn newest_release(releases: Vec<Release>, current: &str) -> Option<Release> {
    let current_is_pre = parse_version(current).is_some_and(|v| !v.pre.is_empty());
    releases
        .into_iter()
        .filter(|r| current_is_pre || !r.prerelease)
        .filter(|r| compare_versions(&r.version, current) == Ordering::Greater)
        .max_by(|a, b| compare_versions(&a.version, &b.version))
}

/// The file of `release` for an install of `kind` on `arch`.
pub(crate) fn asset_for<'a>(kind: &InstallKind, arch: Arch, release: &'a Release) -> Option<&'a Asset> {
    let name = match (kind, arch) {
        (InstallKind::AppImage { .. }, Arch::X86_64) => {
            "pi-pocket-desktop-x86_64.AppImage".to_string()
        }
        (InstallKind::Deb, Arch::X86_64) => {
            format!("pi-pocket-desktop_{}_amd64.deb", release.version)
        }
        (InstallKind::LinuxArchive { .. }, Arch::X86_64) => {
            "pi-pocket-desktop-linux-x86_64.tar.gz".to_string()
        }
        (InstallKind::MacApp { .. }, Arch::Aarch64) => "pi-pocket-desktop-macos-arm64.dmg".to_string(),
        (InstallKind::MacApp { .. }, Arch::X86_64) => "pi-pocket-desktop-macos-x64.dmg".to_string(),
        (InstallKind::WindowsInstaller { .. }, Arch::X86_64) => {
            "pi-pocket-desktop-windows-x64-setup.exe".to_string()
        }
        _ => return None,
    };
    release.assets.iter().find(|a| a.name == name)
}

/// Whether `release` has a file for an install of `kind` on `os` (`std::env::consts::OS`) and
/// `arch`. A copy that no package installed (`Other`) needs the archive of its platform; on a
/// platform with no archive it keeps every release (its steps are the releases page).
pub(crate) fn has_file_for(kind: &InstallKind, os: &str, arch: Arch, release: &Release) -> bool {
    if *kind != InstallKind::Other {
        return asset_for(kind, arch, release).is_some();
    }
    let archive = match (os, arch) {
        ("linux", Arch::X86_64) => "pi-pocket-desktop-linux-x86_64.tar.gz",
        ("macos", Arch::Aarch64) => "pi-pocket-desktop-macos-arm64.tar.gz",
        ("macos", Arch::X86_64) => "pi-pocket-desktop-macos-x64.tar.gz",
        ("windows", Arch::X86_64) => "pi-pocket-desktop-windows-x64.zip",
        _ => return true,
    };
    release.assets.iter().any(|a| a.name == archive)
}

/// The SHA-256 of the file at `path`, in lower-case hex (the Windows helper checks it again).
pub(crate) fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).map_err(|e| UpdateError::Io(e.to_string()))?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| UpdateError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(hex(ctx.finish().as_ref()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The sum of `name` in a `SHA256SUMS` text (`<sha256>  <name>`, or `<sha256> *<name>`).
pub(crate) fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (sum, rest) = line.trim().split_once(char::is_whitespace)?;
        let file = rest.trim_start().trim_start_matches('*');
        (file == name && sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| sum.to_ascii_lowercase())
    })
}

/// A file that is deleted when it is dropped, unless it was kept.
struct Partial {
    path: PathBuf,
    keep: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Downloads `asset` into `dest_dir` and checks it against `SHA256SUMS` of the same `release`.
/// `progress(done, total)` reports the bytes. On any failure the file is gone.
pub(crate) async fn download_verified(
    asset: &Asset,
    release: &Release,
    dest_dir: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<PathBuf, UpdateError> {
    download_verified_with(Source::current().hosts, asset, release, dest_dir, progress).await
}

/// [`download_verified`] with the hosts that `hosts` allows.
pub(crate) async fn download_verified_with(
    hosts: Hosts,
    asset: &Asset,
    release: &Release,
    dest_dir: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<PathBuf, UpdateError> {
    if asset.name.is_empty()
        || asset.name.contains(['/', '\\'])
        || asset.name.starts_with('.')
    {
        return Err(UpdateError::BadAnswer(format!("the file name {:?} is not safe", asset.name)));
    }
    hosts.check(&asset.url)?;
    if asset.size > MAX_DOWNLOAD_BYTES {
        return Err(UpdateError::TooLarge);
    }
    let sums_asset = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS")
        .ok_or_else(|| UpdateError::Checksum("the release has no SHA256SUMS".to_string()))?;
    hosts.check(&sums_asset.url)?;
    let http = client(hosts, None)?;

    let sums_resp = http
        .get(&sums_asset.url)
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    if !sums_resp.status().is_success() {
        return Err(UpdateError::Network(format!(
            "SHA256SUMS: HTTP {}",
            sums_resp.status().as_u16()
        )));
    }
    let sums = read_limited(sums_resp, 64 * 1024).await?;
    let sums = String::from_utf8_lossy(&sums);
    let expected = sum_for(&sums, &asset.name)
        .ok_or_else(|| UpdateError::Checksum(format!("no line for {}", asset.name)))?;

    make_private_dir(dest_dir)?;
    let final_path = dest_dir.join(&asset.name);
    let part_path = dest_dir.join(format!("{}.part", asset.name));
    let mut part = Partial {
        path: part_path.clone(),
        keep: false,
    };
    let mut file = open_private(&part_path)?;

    let resp = http
        .get(&asset.url)
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    if !resp.status().is_success() {
        return Err(UpdateError::Network(format!(
            "{}: HTTP {}",
            asset.name,
            resp.status().as_u16()
        )));
    }
    let limit = if asset.size > 0 {
        asset.size.min(MAX_DOWNLOAD_BYTES)
    } else {
        MAX_DOWNLOAD_BYTES
    };
    let total = resp.content_length();
    if total.is_some_and(|t| t > limit) {
        return Err(UpdateError::TooLarge);
    }
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut done: u64 = 0;
    let mut stream = resp.bytes_stream();
    progress(0, total.or((asset.size > 0).then_some(asset.size)));
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| network_error(&e))?;
        done += chunk.len() as u64;
        if done > limit {
            return Err(UpdateError::TooLarge);
        }
        ctx.update(&chunk);
        file.write_all(&chunk)
            .map_err(|e| UpdateError::Io(e.to_string()))?;
        progress(done, total.or((asset.size > 0).then_some(asset.size)));
    }
    file.sync_all().map_err(|e| UpdateError::Io(e.to_string()))?;
    drop(file);
    let got = hex(ctx.finish().as_ref());
    if got != expected {
        return Err(UpdateError::Checksum("the SHA-256 differs".to_string()));
    }
    std::fs::rename(&part_path, &final_path).map_err(|e| UpdateError::Io(e.to_string()))?;
    part.keep = true;
    Ok(final_path)
}

/// A new file that only this user can read and write (0600 on Unix).
fn open_private(path: &Path) -> Result<std::fs::File, UpdateError> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    opts.open(path).map_err(|e| UpdateError::Io(e.to_string()))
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

/// A parsed version: the numbers and the pre-release identifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    pub nums: [u64; 3],
    pub pre: Vec<String>,
}

/// `MAJOR.MINOR.PATCH[-pre][+build]`; else `None`.
pub(crate) fn parse_version(s: &str) -> Option<Version> {
    let s = s.trim();
    let s = s.split_once('+').map_or(s, |(v, _)| v);
    let (core, pre) = match s.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (s, None),
    };
    let mut parts = core.split('.');
    let mut nums = [0u64; 3];
    for n in &mut nums {
        let part = parts.next()?;
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre {
        Some(pre) => {
            let ids: Vec<String> = pre.split('.').map(str::to_string).collect();
            if ids.iter().any(String::is_empty) {
                return None;
            }
            ids
        }
        None => Vec::new(),
    };
    Some(Version { nums, pre })
}

/// Semver order with pre-release order: `0.1.0-alpha.2 < 0.1.0-alpha.10 < 0.1.0-beta.1 < 0.1.0`.
/// A version that cannot be read is lower than every version.
pub(crate) fn compare_versions(a: &str, b: &str) -> Ordering {
    match (parse_version(a), parse_version(b)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => a.nums.cmp(&b.nums).then_with(|| compare_pre(&a.pre, &b.pre)),
    }
}

fn compare_pre(a: &[String], b: &[String]) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    for (x, y) in a.iter().zip(b) {
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}
