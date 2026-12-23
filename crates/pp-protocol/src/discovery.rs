use crate::client::ProtocolError;
use crate::compat;
use crate::proc_util::{no_console, no_console_async};
use crate::types::LauncherRunning;
use futures_util::StreamExt;
use serde::Deserialize;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use uuid::Uuid;

pub const DEFAULT_LOCAL_URL: &str = "http://127.0.0.1:8787";
/// Connect timeout for the managed Node.js archive download (X-264).
pub const NODE_DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Per-read timeout for the managed Node.js archive download (X-264).
pub const NODE_DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Maximum size accepted for the managed Node.js archive before SHA-256 verification (X-264).
pub const MAX_NODE_ARCHIVE_BYTES: usize = 200 * 1024 * 1024;
pub const BUNDLED_NODE_VERSION: &str = "26.15.1";
pub const BUNDLED_NODE_SHA256_LINUX_X64: &str =
    "382e7f8a496c242fcfa2063d23d7904cb5b0629a6cb059e26548f047511e41ae";
pub const BUNDLED_NODE_SHA256_LINUX_ARM64: &str =
    "47740c479c839dec174bfffccda8207540211c4d33031759fa168472f2fa6420";
pub const BUNDLED_NODE_SHA256_DARWIN_ARM64: &str =
    "61736b6519adcc3142aba5a7cffe0763cd750f96b58a27ea4c95f109d9fe6515";
pub const BUNDLED_NODE_SHA256_DARWIN_X64: &str =
    "e03baed9ebdf74d98987bff133984d3546458ace517fe6669c6e995ff0c61a32";
pub const BUNDLED_NODE_SHA256_WIN_X64: &str =
    "d2547f11d5f9b9d227c73ae32ce7c47ea9acfdf1fe77421268909c5e0c37de1e";
pub const BUNDLED_NODE_SHA256_WIN_ARM64: &str =
    "41319cc1ed09ff2ec785fcc23343867d03e9479c5ebed3546a7fa50fb220729a";

pub type DiscoveryError = ProtocolError;

const GITHUB_REPO_URL: &str = "https://github.com/TannerMidd/pi-pocket.git";
const MIN_NODE_VERSION: (u32, u32) = (22, 19);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeRuntimeSource {
    Bundled(PathBuf),
    Managed(PathBuf),
    System(PathBuf),
}

impl NodeRuntimeSource {
    pub fn node_path(&self) -> &Path {
        match self {
            Self::Bundled(p) | Self::Managed(p) | Self::System(p) => p.as_path(),
        }
    }

    pub fn bin_dir(&self) -> Option<&Path> {
        self.node_path().parent()
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Bundled(_) => "bundled",
            Self::Managed(_) => "managed",
            Self::System(_) => "system",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerInstallSource {
    Bundled(PathBuf),
    Managed(PathBuf),
    GlobalBin(PathBuf),
    DevCheckout(PathBuf),
}

impl ServerInstallSource {
    pub fn entry_path(&self) -> &Path {
        match self {
            Self::Bundled(p) | Self::Managed(p) | Self::GlobalBin(p) | Self::DevCheckout(p) => {
                p.as_path()
            }
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Bundled(_) => "bundled",
            Self::Managed(_) => "managed",
            Self::GlobalBin(_) => "global",
            Self::DevCheckout(_) => "dev-checkout",
        }
    }
}

/// A running launcher of this user, from `launcher-running.json`, with the owner token for it.
#[derive(Clone, PartialEq, Eq)]
pub struct LocalDiscovery {
    pub url: String,
    pub token: String,
    /// The launcher process that wrote `launcher-running.json`. It is alive (and on Linux, it
    /// runs as this user).
    pub pid: u32,
    /// The console launcher's access mode, to show it. `None` for a server that a desktop app
    /// started (`desktop: true`): the console's choice does not apply to it.
    pub access_mode: Option<String>,
}

impl std::fmt::Debug for LocalDiscovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalDiscovery")
            .field("url", &self.url)
            .field("token", &"***")
            .field("pid", &self.pid)
            .field("access_mode", &self.access_mode)
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LauncherSettingsFile {
    #[serde(default)]
    access: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigFile {
    owner_token: String,
}

/// The first server that reads `cleanSlate` in `config.json`. An older one ignores it, and turns on
/// each feature that the owner of such a profile left off.
const CLEAN_SLATE_SINCE: &str = "0.37.0-beta.2";

/// What a data folder and its `config.json` say about who made them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileKind {
    /// No `config.json` and no data: the server makes them.
    New,
    /// From before `cleanSlate`: any server can open it.
    Legacy,
    /// With `cleanSlate`: every feature is off until the owner turns it on.
    Bare,
    /// `config.json` cannot be read, or it is gone and its data is still there.
    Unknown,
}

pub fn profile_kind(data_dir: &Path) -> ProfileKind {
    let path = data_dir.join("config.json");
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        // A link to a file that is gone is not a new profile.
        Err(err)
            if err.kind() == io::ErrorKind::NotFound
                && std::fs::symlink_metadata(&path).is_err()
                && holds_no_data(data_dir) =>
        {
            return ProfileKind::New;
        }
        Err(_) => return ProfileKind::Unknown,
    };
    match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(serde_json::Value::Object(config)) => match config.get("cleanSlate") {
            Some(serde_json::Value::Bool(true)) => ProfileKind::Bare,
            _ => ProfileKind::Legacy,
        },
        _ => ProfileKind::Unknown,
    }
}

/// The folder is not there, or it holds only what comes before the server's data: the launcher's own
/// files (`launcher.log`) and hidden files (`.DS_Store`).
fn holds_no_data(data_dir: &Path) -> bool {
    match std::fs::read_dir(data_dir) {
        Ok(mut entries) => entries.all(|entry| {
            entry.is_ok_and(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.starts_with("launcher") || name.starts_with('.')
            })
        }),
        Err(err) => err.kind() == io::ErrorKind::NotFound,
    }
}

impl ProfileKind {
    /// The oldest server that can open the profile, if it matters.
    pub fn min_server(self) -> Option<compat::Version> {
        matches!(self, Self::Bare | Self::Unknown)
            .then(|| CLEAN_SLATE_SINCE.parse().expect("a valid version"))
    }

    /// Whether a server of this version (`None`: unknown) must not open the profile.
    pub fn refuses(self, server_version: Option<&str>) -> bool {
        self.min_server().is_some_and(|min| {
            !server_version
                .and_then(|version| version.parse::<compat::Version>().ok())
                .is_some_and(|version| version >= min)
        })
    }
}

/// Returns the default Pi Pocket data directory (`~/.pi-pocket`), respecting `PI_POCKET_DIR`.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PI_POCKET_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }

    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".pi-pocket")
}

/// The one absolute data folder for `dir`, or for the default when it is absent or empty. The server
/// runs in another folder, and Node.js reads `..` and an empty `PI_POCKET_DIR` in its own way, so
/// the app resolves the folder itself (as Node's `path.resolve`) and always passes it.
pub fn resolve_data_dir(dir: Option<&Path>) -> PathBuf {
    let dir = dir
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(default_data_dir, Path::to_path_buf);
    let mut resolved = PathBuf::new();
    for part in std::path::absolute(&dir).unwrap_or(dir).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            part => resolved.push(part),
        }
    }
    resolved
}

/// Reads `<data_dir>/config.json` and extracts `ownerToken`.
pub fn read_owner_token(data_dir: &Path) -> Result<String, ProtocolError> {
    let raw = std::fs::read_to_string(data_dir.join("config.json"))?;
    parse_owner_token_json(&raw)
}

/// Parses `config.json` content and extracts `ownerToken`.
pub fn parse_owner_token_json(raw: &str) -> Result<String, ProtocolError> {
    let parsed: ConfigFile = serde_json::from_str(raw)?;
    let token = parsed.owner_token.trim();
    if token.is_empty() {
        return Err(ProtocolError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            "config.json has an empty ownerToken",
        )));
    }
    Ok(token.to_string())
}

pub use crate::compat::is_pid_alive;

/// Parses `launcher-running.json` content into `LauncherRunning`.
pub fn parse_running_server_json(raw: &str) -> Result<LauncherRunning, ProtocolError> {
    Ok(serde_json::from_str(raw)?)
}

/// Reads `<data_dir>/launcher-running.json` and verifies PID liveness with [`is_pid_alive`].
/// Returns `None` if the file is absent, invalid, or the recorded PID is not alive.
pub fn read_running_server(data_dir: &Path) -> Option<LauncherRunning> {
    let raw = std::fs::read_to_string(data_dir.join("launcher-running.json")).ok()?;
    let running = parse_running_server_json(&raw).ok()?;
    if is_pid_alive(running.pid) {
        Some(running)
    } else {
        None
    }
}

/// Reads `<data_dir>/launcher.json` (falling back to `<data_dir>/serve-mount.json`)
/// to detect the console launcher's configured/active access mode (`local`, `lan`,
/// `cloudflare`, `tailscale`, or `tailscale-serve`). Only to show the mode of a console server
/// that this app did not start: never a start mode for the app's own server (SEC-01).
pub fn read_launcher_access_mode(data_dir: &Path) -> Option<String> {
    if let Ok(raw) = std::fs::read_to_string(data_dir.join("launcher.json"))
        && let Ok(parsed) = serde_json::from_str::<LauncherSettingsFile>(&raw)
        && let Some(raw_mode) = parsed.access.as_deref().map(str::trim)
    {
        let normalized = if raw_mode == "serve" {
            "tailscale-serve"
        } else {
            raw_mode
        };
        if crate::types::is_valid_access_mode(normalized) {
            return Some(normalized.to_string());
        }
    }
    if data_dir.join("serve-mount.json").is_file() {
        return Some("tailscale-serve".to_string());
    }
    None
}

/// Discovers the local Pi Pocket server of this user: the `url` of a `launcher-running.json`
/// whose launcher is alive and runs as this user, with `config.json`'s `ownerToken`.
///
/// Returns `None` when the file is missing, its process is gone or belongs to another user, its
/// `url` is empty (a socket-only server), or the token cannot be read. There is no guessed default
/// address: the owner token goes only where this user's own launcher says (SEC-02).
pub fn discover_local_server(data_dir: Option<&Path>) -> Option<LocalDiscovery> {
    let owned_dir;
    let dir = match data_dir {
        Some(path) => path,
        None => {
            owned_dir = default_data_dir();
            &owned_dir
        }
    };

    let running = read_running_server(dir)?;
    if !is_pid_of_current_user(running.pid) {
        return None;
    }
    let url = running
        .url
        .map(|u| u.trim().to_string())
        .filter(|u| is_launcher_url(u))?;
    let token = read_owner_token(dir).ok()?;
    let access_mode = if running.desktop {
        None
    } else {
        read_launcher_access_mode(dir)
    };
    Some(LocalDiscovery {
        url,
        token,
        pid: running.pid,
        access_mode,
    })
}

/// True for an address that a launcher on this machine writes (`localUrl` in the server's
/// `launcher/main.ts`): `http`, no user info, no path, and an IP literal or `localhost`. A name that
/// DNS resolves never gets the owner token (SEC-FIX-1). Loopback only is too narrow: the
/// `tailscale` mode and `--host` write the machine's own address.
pub(crate) fn is_launcher_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    url.scheme() == "http"
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<std::net::IpAddr>()
                    .is_ok()
        })
}

/// `false` when the process runs as another user. Checked where it is cheap (Linux `/proc`);
/// elsewhere `true`.
fn is_pid_of_current_user(pid: u32) -> bool {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::unix::fs::MetadataExt;
        match (
            std::fs::metadata(format!("/proc/{pid}")),
            std::fs::metadata("/proc/self"),
        ) {
            (Ok(proc_meta), Ok(self_meta)) => proc_meta.uid() == self_meta.uid(),
            _ => false,
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = pid;
        true
    }
}

/// `true` when `pid` is `ancestor` or a descendant of it, such as the `node` process that a
/// `pi-pocket.cmd` shim starts. A desktop app uses it to know that `launcher-running.json` was
/// written by the launcher it started.
pub fn is_pid_or_descendant(pid: u32, ancestor: u32) -> bool {
    if pid == 0 || ancestor == 0 {
        return false;
    }
    let mut current = pid;
    for _ in 0..32 {
        if current == ancestor {
            return true;
        }
        match parent_pid(current) {
            Some(parent) if parent != 0 && parent != current => current = parent,
            _ => return false,
        }
    }
    false
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn parent_pid(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Format: `pid (comm) state ppid ...`; `comm` can hold spaces and parentheses.
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn parent_pid(pid: u32) -> Option<u32> {
    let out = std::process::Command::new("ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(windows)]
fn parent_pid(pid: u32) -> Option<u32> {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const MAX_PATH: usize = 260;

    #[repr(C)]
    #[allow(dead_code)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; MAX_PATH],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> Handle;
        fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(object: Handle) -> i32;
    }

    // SAFETY: plain Win32 calls on a zeroed, correctly sized entry; the snapshot is closed before
    // return.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot as isize == -1 {
            return None;
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut found = None;
        let mut ok = Process32FirstW(snapshot, &mut entry) != 0;
        while ok {
            if entry.th32_process_id == pid {
                found = Some(entry.th32_parent_process_id);
                break;
            }
            ok = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        found
    }
}

#[cfg(not(any(unix, windows)))]
fn parent_pid(_pid: u32) -> Option<u32> {
    None
}

/// Returns the directory where `pi-pocket-desktop` stores its managed Node.js runtime.
///
/// Priority:
/// 1. `PI_POCKET_NODE_DIR` (if set and non-empty)
/// 2. `$XDG_DATA_HOME/pi-pocket-desktop/node` (if set and non-empty)
/// 3. `~/.local/share/pi-pocket-desktop/node`
pub fn managed_node_dir() -> PathBuf {
    managed_node_dir_from(
        std::env::var_os("PI_POCKET_NODE_DIR"),
        std::env::var_os("XDG_DATA_HOME"),
        dirs::home_dir(),
    )
}

/// Returns the directory where `pi-pocket-desktop` stores its managed Pi Pocket server runtime.
///
/// Priority:
/// 1. `PI_POCKET_SERVER_DIR` (if set and non-empty)
/// 2. `$XDG_DATA_HOME/pi-pocket-desktop/server` (if set and non-empty)
/// 3. `~/.local/share/pi-pocket-desktop/server`
pub fn managed_server_dir() -> PathBuf {
    managed_server_dir_from(
        std::env::var_os("PI_POCKET_SERVER_DIR"),
        std::env::var_os("XDG_DATA_HOME"),
        dirs::home_dir(),
    )
}

fn managed_node_dir_from(
    override_dir: Option<OsString>,
    xdg_data_home: Option<OsString>,
    home_dir: Option<PathBuf>,
) -> PathBuf {
    managed_subdir_from(override_dir, xdg_data_home, home_dir, "node")
}

fn managed_server_dir_from(
    override_dir: Option<OsString>,
    xdg_data_home: Option<OsString>,
    home_dir: Option<PathBuf>,
) -> PathBuf {
    managed_subdir_from(override_dir, xdg_data_home, home_dir, "server")
}

fn managed_subdir_from(
    override_dir: Option<OsString>,
    xdg_data_home: Option<OsString>,
    home_dir: Option<PathBuf>,
    subdir: &str,
) -> PathBuf {
    if let Some(dir) = override_dir
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }

    if let Some(xdg) = xdg_data_home
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg)
            .join("pi-pocket-desktop")
            .join(subdir);
    }

    home_dir
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".local")
        .join("share")
        .join("pi-pocket-desktop")
        .join(subdir)
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn node_exe_name() -> &'static str {
    #[cfg(windows)]
    {
        "node.exe"
    }
    #[cfg(not(windows))]
    {
        "node"
    }
}

fn locate_bundled_node(exe_dir: &Path) -> Option<PathBuf> {
    let bin = node_exe_name();
    #[cfg(windows)]
    let candidates = [
        exe_dir.join("node").join(bin),
        exe_dir.join("node").join("bin").join(bin),
        exe_dir
            .join("..")
            .join("share")
            .join("pi-pocket-desktop")
            .join("node")
            .join(bin),
        exe_dir
            .join("..")
            .join("share")
            .join("pi-pocket-desktop")
            .join("node")
            .join("bin")
            .join(bin),
    ];

    #[cfg(target_os = "macos")]
    let candidates = [
        exe_dir.join("node").join("bin").join(bin),
        exe_dir
            .join("..")
            .join("Resources")
            .join("node")
            .join("bin")
            .join(bin),
        exe_dir
            .join("..")
            .join("share")
            .join("pi-pocket-desktop")
            .join("node")
            .join("bin")
            .join(bin),
    ];

    #[cfg(all(not(windows), not(target_os = "macos")))]
    let candidates = [
        exe_dir.join("node").join("bin").join(bin),
        exe_dir
            .join("..")
            .join("share")
            .join("pi-pocket-desktop")
            .join("node")
            .join("bin")
            .join(bin),
    ];

    candidates.into_iter().find(|p| is_executable_file(p))
}

fn locate_managed_node(managed_dir: &Path) -> Option<PathBuf> {
    let bin = node_exe_name();
    #[cfg(windows)]
    let candidates = [managed_dir.join(bin), managed_dir.join("bin").join(bin)];
    #[cfg(not(windows))]
    let candidates = [managed_dir.join("bin").join(bin)];

    candidates.into_iter().find(|p| is_executable_file(p))
}

fn is_supported_node_binary(path: &Path) -> bool {
    let output = match no_console(&mut std::process::Command::new(path))
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        Ok(out) if out.status.success() => out,
        _ => return false,
    };

    let version_str = String::from_utf8_lossy(&output.stdout);
    parse_node_version(&version_str)
        .is_some_and(|(major, minor, _)| is_node_version_supported(major, minor))
}

fn locate_system_node_with<F>(path_env: Option<&OsStr>, is_valid: F) -> Option<PathBuf>
where
    F: Fn(&Path) -> bool,
{
    let path_env = path_env?;
    #[cfg(windows)]
    let bin_names = ["node.exe", "node.cmd", "node"];
    #[cfg(not(windows))]
    let bin_names = ["node"];

    for dir in std::env::split_paths(path_env) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for name in bin_names {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) && is_valid(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn locate_node_runtime_with<F>(
    exe_dir: Option<&Path>,
    managed_dir: &Path,
    path_env: Option<&OsStr>,
    is_valid_system_node: F,
) -> Option<NodeRuntimeSource>
where
    F: Fn(&Path) -> bool,
{
    if let Some(dir) = exe_dir
        && let Some(node) = locate_bundled_node(dir)
    {
        return Some(NodeRuntimeSource::Bundled(node));
    }

    if let Some(node) = locate_managed_node(managed_dir) {
        return Some(NodeRuntimeSource::Managed(node));
    }

    if let Some(node) = locate_system_node_with(path_env, is_valid_system_node) {
        return Some(NodeRuntimeSource::System(node));
    }

    None
}

/// Locates a usable Node.js runtime in strict priority order:
/// 1. Bundled alongside the current executable (`<exe_dir>/node/bin/node` or
///    `<exe_dir>/../share/pi-pocket-desktop/node/bin/node`)
/// 2. Managed install under `managed_node_dir()` (`<managed_node_dir>/bin/node`)
/// 3. System `node` on `PATH` validated to be `>= 22.19`
pub fn locate_node_runtime() -> Option<NodeRuntimeSource> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let managed_dir = managed_node_dir();
    let path_env = std::env::var_os("PATH");

    locate_node_runtime_with(
        exe_dir.as_deref(),
        &managed_dir,
        path_env.as_deref(),
        is_supported_node_binary,
    )
}

fn locate_bundled(exe_dir: &Path) -> Option<PathBuf> {
    let mut candidates = vec![
        exe_dir.join("server").join("bin").join("pi-pocket.js"),
        exe_dir
            .join("server")
            .join("lib")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js"),
        exe_dir
            .join("server")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js"),
    ];

    #[cfg(target_os = "macos")]
    {
        let resources_server = exe_dir.join("..").join("Resources").join("server");
        candidates.push(resources_server.join("bin").join("pi-pocket.js"));
        candidates.push(
            resources_server
                .join("lib")
                .join("node_modules")
                .join("pi-pocket")
                .join("bin")
                .join("pi-pocket.js"),
        );
        candidates.push(
            resources_server
                .join("node_modules")
                .join("pi-pocket")
                .join("bin")
                .join("pi-pocket.js"),
        );
    }

    let share_server = exe_dir
        .join("..")
        .join("share")
        .join("pi-pocket-desktop")
        .join("server");
    candidates.push(share_server.join("bin").join("pi-pocket.js"));
    candidates.push(
        share_server
            .join("lib")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js"),
    );
    candidates.push(
        share_server
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js"),
    );

    candidates.into_iter().find(|p| p.is_file())
}

fn locate_managed(managed_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        managed_dir.join("bin").join("pi-pocket.js"),
        managed_dir
            .join("lib")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js"),
        managed_dir
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js"),
        managed_dir.join("repo").join("bin").join("pi-pocket.js"),
    ];

    candidates.into_iter().find(|p| p.is_file())
}

fn locate_global_bin(path_env: Option<&OsStr>) -> Option<PathBuf> {
    let path_env = path_env?;
    #[cfg(windows)]
    let bin_names = ["pi-pocket.cmd", "pi-pocket.exe", "pi-pocket"];
    #[cfg(not(windows))]
    let bin_names = ["pi-pocket"];

    for dir in std::env::split_paths(path_env) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for name in bin_names {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn locate_dev_checkout(dev_repo_hint: Option<&Path>) -> Option<PathBuf> {
    let hint = dev_repo_hint.filter(|p| !p.as_os_str().is_empty())?;
    let candidate = if hint.is_file() && hint.file_name() == Some(OsStr::new("pi-pocket.js")) {
        hint.to_path_buf()
    } else {
        hint.join("bin").join("pi-pocket.js")
    };
    candidate.is_file().then_some(candidate)
}

fn locate_server_runtime_with(
    exe_dir: Option<&Path>,
    managed_dir: &Path,
    path_env: Option<&OsStr>,
    dev_repo_hint: Option<&Path>,
) -> Option<ServerInstallSource> {
    if let Some(dir) = exe_dir
        && let Some(entry) = locate_bundled(dir)
    {
        return Some(ServerInstallSource::Bundled(entry));
    }

    if let Some(entry) = locate_managed(managed_dir) {
        return Some(ServerInstallSource::Managed(entry));
    }

    if let Some(bin) = locate_global_bin(path_env) {
        return Some(ServerInstallSource::GlobalBin(bin));
    }

    if let Some(entry) = locate_dev_checkout(dev_repo_hint) {
        return Some(ServerInstallSource::DevCheckout(entry));
    }

    None
}

fn locate_existing_for_install_with(
    exe_dir: Option<&Path>,
    managed_dir: &Path,
    path_env: Option<&OsStr>,
    dev_repo_hint: Option<&Path>,
) -> Option<ServerInstallSource> {
    if let Some(entry) = locate_dev_checkout(dev_repo_hint) {
        return Some(ServerInstallSource::DevCheckout(entry));
    }

    locate_server_runtime_with(exe_dir, managed_dir, path_env, None)
}

/// Locates an installed Pi Pocket server runtime in strict priority order:
/// 1. Bundled alongside the current executable
/// 2. Managed install under `managed_server_dir()`
/// 3. Global `pi-pocket` executable on `PATH`
/// 4. Local development checkout, only when explicitly requested via `dev_repo_hint`
///    (`--dev-repo` or `PI_POCKET_REPO`)
pub fn locate_server_runtime(dev_repo_hint: Option<&Path>) -> Option<ServerInstallSource> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let managed_dir = managed_server_dir();
    let path_env = std::env::var_os("PATH");

    locate_server_runtime_with(
        exe_dir.as_deref(),
        &managed_dir,
        path_env.as_deref(),
        dev_repo_hint,
    )
}

fn parse_node_version(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts
        .next()
        .and_then(|s| {
            s.split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|d| d.parse::<u32>().ok())
        })
        .unwrap_or(0);
    Some((major, minor, patch))
}

fn is_node_version_supported(major: u32, minor: u32) -> bool {
    (major, minor) >= MIN_NODE_VERSION
}

fn format_cmd_failure(label: &str, output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!("exit status {}", output.status)
    };
    format!("{label} failed ({}): {detail}", output.status)
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeArchiveFormat {
    TarXz,
    TarGz,
    Zip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NodeDistTarget {
    platform: &'static str,
    arch: &'static str,
    format: NodeArchiveFormat,
    sha256: &'static str,
}

impl NodeDistTarget {
    fn for_target(os: &str, arch: &str) -> Option<Self> {
        match (os, arch) {
            ("linux", "x86_64") => Some(Self {
                platform: "linux",
                arch: "x64",
                format: NodeArchiveFormat::TarXz,
                sha256: BUNDLED_NODE_SHA256_LINUX_X64,
            }),
            ("linux", "aarch64") => Some(Self {
                platform: "linux",
                arch: "arm64",
                format: NodeArchiveFormat::TarXz,
                sha256: BUNDLED_NODE_SHA256_LINUX_ARM64,
            }),
            ("macos", "aarch64") => Some(Self {
                platform: "darwin",
                arch: "arm64",
                format: NodeArchiveFormat::TarGz,
                sha256: BUNDLED_NODE_SHA256_DARWIN_ARM64,
            }),
            ("macos", "x86_64") => Some(Self {
                platform: "darwin",
                arch: "x64",
                format: NodeArchiveFormat::TarGz,
                sha256: BUNDLED_NODE_SHA256_DARWIN_X64,
            }),
            ("windows", "x86_64") => Some(Self {
                platform: "win",
                arch: "x64",
                format: NodeArchiveFormat::Zip,
                sha256: BUNDLED_NODE_SHA256_WIN_X64,
            }),
            ("windows", "aarch64") => Some(Self {
                platform: "win",
                arch: "arm64",
                format: NodeArchiveFormat::Zip,
                sha256: BUNDLED_NODE_SHA256_WIN_ARM64,
            }),
            _ => None,
        }
    }

    fn current() -> Option<Self> {
        Self::for_target(std::env::consts::OS, std::env::consts::ARCH)
    }

    fn archive_stem(&self) -> String {
        format!("node-v{BUNDLED_NODE_VERSION}-{}-{}", self.platform, self.arch)
    }

    fn archive_filename(&self) -> String {
        let ext = match self.format {
            NodeArchiveFormat::TarXz => "tar.xz",
            NodeArchiveFormat::TarGz => "tar.gz",
            NodeArchiveFormat::Zip => "zip",
        };
        format!("{}.{ext}", self.archive_stem())
    }

    fn download_url(&self) -> String {
        format!(
            "https://nodejs.org/dist/v{BUNDLED_NODE_VERSION}/{}",
            self.archive_filename()
        )
    }
}

/// Windows PowerShell by its full path, never a `powershell.exe` from `PATH` (SEC-FIX-1). A path
/// goes to its script through an environment variable, never inside the script text.
fn windows_powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| std::ffi::OsString::from(r"C:\Windows"));
    PathBuf::from(root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

async fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), DiscoveryError> {
    #[cfg(windows)]
    let (label, output) = {
        let out = no_console_async(&mut tokio::process::Command::new(windows_powershell()))
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg("(Get-FileHash -LiteralPath $env:PPD_HASH_FILE -Algorithm SHA256).Hash")
            .env("PPD_HASH_FILE", path)
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|err| {
                DiscoveryError::Io(io::Error::other(format!(
                    "Unable to verify SHA-256 checksum via PowerShell Get-FileHash: {err}"
                )))
            })?;
        ("Get-FileHash", out)
    };

    #[cfg(target_os = "macos")]
    let (label, output) = {
        match tokio::process::Command::new("shasum")
            .arg("-a")
            .arg("256")
            .arg(path)
            .stdin(Stdio::null())
            .output()
            .await
        {
            Ok(out) => ("shasum -a 256", out),
            Err(_) => {
                let out = tokio::process::Command::new("sha256sum")
                    .arg(path)
                    .stdin(Stdio::null())
                    .output()
                    .await
                    .map_err(|err| {
                        DiscoveryError::Io(io::Error::other(format!(
                            "Unable to verify SHA-256 checksum (neither shasum nor sha256sum found): {err}"
                        )))
                    })?;
                ("sha256sum", out)
            }
        }
    };

    #[cfg(all(not(windows), not(target_os = "macos")))]
    let (label, output) = {
        match tokio::process::Command::new("sha256sum")
            .arg(path)
            .stdin(Stdio::null())
            .output()
            .await
        {
            Ok(out) => ("sha256sum", out),
            Err(_) => {
                let out = tokio::process::Command::new("shasum")
                    .arg("-a")
                    .arg("256")
                    .arg(path)
                    .stdin(Stdio::null())
                    .output()
                    .await
                    .map_err(|err| {
                        DiscoveryError::Io(io::Error::other(format!(
                            "Unable to verify SHA-256 checksum (neither sha256sum nor shasum found): {err}"
                        )))
                    })?;
                ("shasum -a 256", out)
            }
        }
    };

    if !output.status.success() {
        return Err(DiscoveryError::Io(io::Error::other(format_cmd_failure(
            label, &output,
        ))));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let actual = stdout.split_whitespace().next().unwrap_or("");
    if !actual.eq_ignore_ascii_case(expected_hex) {
        return Err(DiscoveryError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "SHA-256 mismatch for {}: expected {expected_hex}, got {actual}",
                path.display()
            ),
        )));
    }

    Ok(())
}

async fn extract_node_archive(
    archive_path: &Path,
    extract_dir: &Path,
    format: NodeArchiveFormat,
) -> Result<(), DiscoveryError> {
    let (label, output) = match format {
        NodeArchiveFormat::TarXz => {
            let out = no_console_async(&mut tokio::process::Command::new("tar"))
                .arg("-xJf")
                .arg(archive_path)
                .arg("-C")
                .arg(extract_dir)
                .stdin(Stdio::null())
                .output()
                .await
                .map_err(|err| {
                    DiscoveryError::Io(io::Error::other(format!(
                        "Failed to run tar -xJf to extract Node.js: {err}"
                    )))
                })?;
            ("tar -xJf", out)
        }
        NodeArchiveFormat::TarGz => {
            let out = no_console_async(&mut tokio::process::Command::new("tar"))
                .arg("-xzf")
                .arg(archive_path)
                .arg("-C")
                .arg(extract_dir)
                .stdin(Stdio::null())
                .output()
                .await
                .map_err(|err| {
                    DiscoveryError::Io(io::Error::other(format!(
                        "Failed to run tar -xzf to extract Node.js: {err}"
                    )))
                })?;
            ("tar -xzf", out)
        }
        NodeArchiveFormat::Zip => {
            let out = no_console_async(&mut tokio::process::Command::new(windows_powershell()))
                .arg("-NoProfile")
                .arg("-NonInteractive")
                .arg("-Command")
                .arg(
                    "Expand-Archive -LiteralPath $env:PPD_ZIP_SRC -DestinationPath $env:PPD_ZIP_DEST -Force",
                )
                .env("PPD_ZIP_SRC", archive_path)
                .env("PPD_ZIP_DEST", extract_dir)
                .stdin(Stdio::null())
                .output()
                .await
                .map_err(|err| {
                    DiscoveryError::Io(io::Error::other(format!(
                        "Failed to run PowerShell Expand-Archive to extract Node.js: {err}"
                    )))
                })?;
            ("Expand-Archive", out)
        }
    };

    if !output.status.success() {
        return Err(DiscoveryError::Io(io::Error::other(format_cmd_failure(
            label, &output,
        ))));
    }

    Ok(())
}

fn build_path_with_prefix_dirs(prefix_dirs: &[&Path]) -> OsString {
    let mut paths: Vec<PathBuf> = prefix_dirs.iter().map(|p| p.to_path_buf()).collect();
    let inherited = crate::login_env::inherited_path();
    if let Some(existing) = &inherited {
        paths.extend(std::env::split_paths(existing));
    }
    std::env::join_paths(paths).unwrap_or_else(|_| inherited.unwrap_or_default())
}

fn npm_command_for_node(node_bin: &Path) -> tokio::process::Command {
    let node_bin_dir = node_bin.parent();
    let npm_cli = node_bin_dir.and_then(|bin_dir| {
        let unix_cli = bin_dir.parent().map(|prefix| {
            prefix
                .join("lib")
                .join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js")
        });
        let win_cli = Some(
            bin_dir
                .join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js"),
        );
        unix_cli
            .filter(|p| p.is_file())
            .or_else(|| win_cli.filter(|p| p.is_file()))
    });

    #[cfg(windows)]
    let sibling_npm_names = ["npm.cmd", "npm"];
    #[cfg(not(windows))]
    let sibling_npm_names = ["npm"];

    let sibling_npm = node_bin_dir.and_then(|d| {
        sibling_npm_names
            .iter()
            .map(|name| d.join(name))
            .find(|p| is_executable_file(p))
    });

    let mut cmd = if let Some(cli) = npm_cli {
        let mut c = tokio::process::Command::new(node_bin);
        c.arg(cli);
        c
    } else if let Some(npm_path) = sibling_npm {
        tokio::process::Command::new(npm_path)
    } else {
        #[cfg(windows)]
        {
            tokio::process::Command::new("npm.cmd")
        }
        #[cfg(not(windows))]
        {
            tokio::process::Command::new("npm")
        }
    };

    if let Some(bin_dir) = node_bin_dir {
        cmd.env("PATH", build_path_with_prefix_dirs(&[bin_dir]));
    }
    cmd.env("NPM_CONFIG_UPDATE_NOTIFIER", "false")
        .env_remove("PI_POCKET_TOKEN")
        .env_remove("PI_POCKET_URL");
    no_console_async(&mut cmd);
    cmd
}

struct PartialArchiveGuard(Option<PathBuf>);

impl PartialArchiveGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for PartialArchiveGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn build_node_download_client(
    connect_timeout: Duration,
    read_timeout: Duration,
) -> Result<reqwest::Client, DiscoveryError> {
    Ok(reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .read_timeout(read_timeout)
        .build()?)
}

async fn download_node_archive_with(
    client: &reqwest::Client,
    url: &str,
    archive_path: &Path,
    max_bytes: usize,
) -> Result<u64, DiscoveryError> {
    let response = client.get(url).send().await?.error_for_status()?;
    let too_large = || ProtocolError::TooLarge { limit: max_bytes };
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(too_large());
    }

    let file = std::fs::File::create(archive_path)?;
    let mut guard = PartialArchiveGuard(Some(archive_path.to_path_buf()));
    let mut written: u64 = 0;
    {
        let mut writer = BufWriter::new(file);
        let limit_u64 = max_bytes as u64;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let bytes = chunk?;
            let len = bytes.len() as u64;
            if len > limit_u64.saturating_sub(written) {
                return Err(too_large());
            }
            writer.write_all(&bytes)?;
            written += len;
        }
        writer.flush()?;
    }
    guard.disarm();
    Ok(written)
}

/// Ensures a valid Node.js runtime (`>= 22.19`) is available and returns its executable path.
///
/// If [`locate_node_runtime`] already finds a bundled, managed, or compatible system `node`,
/// its path is returned immediately. Otherwise on supported platforms (Linux `x86_64`/`aarch64`,
/// macOS `aarch64`/`x86_64`, Windows `x86_64`/`aarch64`), downloads the pinned official Node.js
/// `v26.15.1` archive, verifies its SHA-256 checksum, extracts it atomically into
/// [`managed_node_dir`], and returns the managed `node` executable path.
pub async fn ensure_node_installed<F>(on_progress: F) -> Result<PathBuf, DiscoveryError>
where
    F: Fn(&str),
{
    if let Some(existing) = locate_node_runtime() {
        return Ok(existing.node_path().to_path_buf());
    }

    let Some(target) = NodeDistTarget::current() else {
        return Err(DiscoveryError::Io(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "Node.js >= 22.19 is required and automatic Node.js v{BUNDLED_NODE_VERSION} download is not supported on {}/{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        )));
    };

    let managed_dir = managed_node_dir();
    let parent_dir = managed_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&parent_dir)?;

    let staging_root = parent_dir.join(format!(".node-install-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&staging_root)?;
    let _staging_guard = TempDirGuard(staging_root.clone());

    let archive_stem = target.archive_stem();
    let url = target.download_url();
    let archive_path = staging_root.join(target.archive_filename());

    on_progress(&format!("Downloading Node.js v{BUNDLED_NODE_VERSION}…"));

    let client = build_node_download_client(
        NODE_DOWNLOAD_CONNECT_TIMEOUT,
        NODE_DOWNLOAD_READ_TIMEOUT,
    )?;
    download_node_archive_with(&client, &url, &archive_path, MAX_NODE_ARCHIVE_BYTES).await?;

    on_progress(&format!(
        "Verifying Node.js v{BUNDLED_NODE_VERSION} checksum…"
    ));
    verify_file_sha256(&archive_path, target.sha256).await?;

    on_progress(&format!("Extracting Node.js v{BUNDLED_NODE_VERSION}…"));
    let extract_dir = staging_root.join("extract");
    std::fs::create_dir_all(&extract_dir)?;

    extract_node_archive(&archive_path, &extract_dir, target.format).await?;

    let extracted_root = extract_dir.join(&archive_stem);
    if locate_managed_node(&extracted_root).is_none() {
        return Err(DiscoveryError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Extracted Node.js archive is missing {} binary inside {}",
                node_exe_name(),
                archive_stem
            ),
        )));
    }

    // Trim unneeded headers and docs to keep the managed runtime compact.
    let _ = std::fs::remove_dir_all(extracted_root.join("include"));
    let _ = std::fs::remove_dir_all(extracted_root.join("share").join("doc"));

    let backup_dir = staging_root.join("previous-node");
    let had_existing = managed_dir.exists() || managed_dir.symlink_metadata().is_ok();
    if had_existing {
        if managed_dir
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            std::fs::remove_file(&managed_dir)?;
        } else {
            std::fs::rename(&managed_dir, &backup_dir)?;
        }
    }

    if let Err(err) = std::fs::rename(&extracted_root, &managed_dir) {
        if backup_dir.exists() {
            let _ = std::fs::rename(&backup_dir, &managed_dir);
        }
        return Err(DiscoveryError::Io(err));
    }

    locate_managed_node(&managed_dir).ok_or_else(|| {
        DiscoveryError::Io(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "Managed Node.js binary not found in {}",
                managed_dir.display()
            ),
        ))
    })
}

/// Ensures a Pi Pocket server runtime is installed and ready to run.
///
/// Ensures a usable Node.js runtime is available first via [`ensure_node_installed`] (downloading
/// pinned Node.js `v26.15.1` automatically on Linux if needed). If an explicit `dev_repo_hint`
/// (`--dev-repo` or `PI_POCKET_REPO`) points to a valid checkout, that checkout is returned
/// immediately. Otherwise, if an existing server runtime is already found via
/// [`locate_server_runtime`] (without any dev checkout fallback), it is returned immediately,
/// except a managed install whose version is outside [`compat::SUPPORTED_SERVER_RANGE`]: that one
/// is replaced. Otherwise installs the tested release (`pi-pocket@<TESTED_SERVER_VERSION>`, never
/// `@latest`) into [`managed_server_dir`] using upstream's global npm prefix layout (`--global
/// --prefix`), falling back to cloning the matching `v<TESTED_SERVER_VERSION>` tag from GitHub if
/// `npm` fails.
pub async fn ensure_server_installed<F>(
    dev_repo_hint: Option<&Path>,
    on_status: F,
) -> Result<ServerInstallSource, ProtocolError>
where
    F: Fn(&str),
{
    let node_bin = ensure_node_installed(&on_status).await?;
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let managed_dir = managed_server_dir();
    let path_env = std::env::var_os("PATH");

    let mut stale_managed: Option<ServerInstallSource> = None;
    if let Some(src) = locate_existing_for_install_with(
        exe_dir.as_deref(),
        &managed_dir,
        path_env.as_deref(),
        dev_repo_hint,
    ) {
        match &src {
            ServerInstallSource::Managed(entry)
                if managed_install_is_stale(&managed_dir, entry) =>
            {
                let found = read_server_package_version(&src)
                    .unwrap_or_else(|| "of unknown version".to_string());
                on_status(&format!(
                    "Replacing Pi Pocket server {found} with tested version {}…",
                    compat::TESTED_SERVER_VERSION
                ));
                stale_managed = Some(src);
            }
            _ => return Ok(src),
        }
    }

    std::fs::create_dir_all(&managed_dir)?;

    let install_spec = compat::server_install_spec();
    on_status(&format!("Downloading Pi Pocket server ({install_spec})…"));

    let global_npm_entry = managed_dir
        .join("lib")
        .join("node_modules")
        .join("pi-pocket")
        .join("bin")
        .join("pi-pocket.js");
    let local_npm_entry = managed_dir
        .join("node_modules")
        .join("pi-pocket")
        .join("bin")
        .join("pi-pocket.js");

    let mut errors: Vec<String> = Vec::new();
    let npm_res = npm_command_for_node(&node_bin)
        .args(managed_npm_install_args(&managed_dir))
        .stdin(Stdio::null())
        .output()
        .await;

    let npm_ok = match npm_res {
        Ok(out)
            if out.status.success()
                && (global_npm_entry.is_file() || local_npm_entry.is_file()) =>
        {
            true
        }
        Ok(out) => {
            if out.status.success() {
                errors.push(format!(
                    "npm install succeeded but {} was not created",
                    global_npm_entry.display()
                ));
            } else {
                errors.push(format_cmd_failure(
                    &format!("npm install --global {install_spec}"),
                    &out,
                ));
            }
            false
        }
        Err(err) => {
            errors.push(format!("failed to run npm install: {err}"));
            false
        }
    };

    if !npm_ok {
        on_status("Cloning Pi Pocket server from GitHub…");
        let repo_dir = managed_dir.join("repo");
        if repo_dir.exists()
            && (!repo_dir.join("bin").join("pi-pocket.js").is_file()
                || !package_version_in_range(&repo_dir))
        {
            let _ = std::fs::remove_dir_all(&repo_dir);
        }

        let clone_ok = if repo_dir.join("bin").join("pi-pocket.js").is_file() {
            true
        } else {
            match no_console_async(&mut tokio::process::Command::new("git"))
                .args(pinned_git_clone_args(&repo_dir))
                .env_remove("PI_POCKET_TOKEN")
                .env_remove("PI_POCKET_URL")
                .stdin(Stdio::null())
                .output()
                .await
            {
                Ok(out) if out.status.success() => true,
                Ok(out) => {
                    errors.push(format_cmd_failure("git clone", &out));
                    false
                }
                Err(err) => {
                    errors.push(format!("failed to run git clone: {err}"));
                    false
                }
            }
        };

        if clone_ok {
            on_status("Installing Pi Pocket server dependencies…");
            let ci_res = npm_command_for_node(&node_bin)
                .arg("ci")
                .arg("--prefix")
                .arg(&repo_dir)
                .arg("--omit=dev")
                .arg("--ignore-scripts")
                .arg("--no-audit")
                .arg("--no-fund")
                .stdin(Stdio::null())
                .output()
                .await;

            let ci_ok = match ci_res {
                Ok(out) if out.status.success() => true,
                Ok(out) => {
                    errors.push(format_cmd_failure("npm ci", &out));
                    false
                }
                Err(err) => {
                    errors.push(format!("failed to run npm ci: {err}"));
                    false
                }
            };

            if !ci_ok {
                match npm_command_for_node(&node_bin)
                    .arg("install")
                    .arg("--prefix")
                    .arg(&repo_dir)
                    .arg("--omit=dev")
                    .arg("--ignore-scripts")
                    .arg("--no-audit")
                    .arg("--no-fund")
                    .stdin(Stdio::null())
                    .output()
                    .await
                {
                    Ok(out) if out.status.success() => {}
                    Ok(out) => {
                        errors.push(format_cmd_failure("npm install (repo fallback)", &out));
                    }
                    Err(err) => {
                        errors.push(format!("failed to run npm install in cloned repo: {err}"));
                    }
                }
            }
        }
    }

    if let Some(src) = locate_server_runtime(None) {
        if stale_managed.is_some() && managed_install_is_stale(&managed_dir, src.entry_path()) {
            let repo_dir = managed_dir.join("repo");
            let repo_entry = repo_dir.join("bin").join("pi-pocket.js");
            if repo_entry.is_file() && package_version_in_range(&repo_dir) {
                return Ok(ServerInstallSource::Managed(repo_entry));
            }
            let found = read_server_package_version(&src)
                .unwrap_or_else(|| "of unknown version".to_string());
            tracing::warn!(
                found = %found,
                tested = compat::TESTED_SERVER_VERSION,
                errors = %errors.join("; "),
                "could not replace the managed Pi Pocket server; using the installed one"
            );
            on_status(&format!(
                "Could not install Pi Pocket server {}; using installed server {found}",
                compat::TESTED_SERVER_VERSION
            ));
        }
        return Ok(src);
    }

    let detail = if errors.is_empty() {
        format!(
            "Pi Pocket server runtime could not be located in {} after installation",
            managed_dir.display()
        )
    } else {
        errors.join("; ")
    };

    Err(ProtocolError::Io(io::Error::other(format!(
        "Failed to install Pi Pocket server: {detail}"
    ))))
}

/// The npm arguments that install the tested server release into `managed_dir`.
fn managed_npm_install_args(managed_dir: &Path) -> Vec<OsString> {
    vec![
        OsString::from("install"),
        OsString::from("--global"),
        OsString::from("--prefix"),
        managed_dir.as_os_str().to_os_string(),
        OsString::from("--no-audit"),
        OsString::from("--no-fund"),
        OsString::from("--omit=dev"),
        OsString::from("--ignore-scripts"),
        OsString::from(compat::server_install_spec()),
    ]
}

/// The git arguments that clone the tag of the tested server release into `repo_dir`.
fn pinned_git_clone_args(repo_dir: &Path) -> Vec<OsString> {
    vec![
        OsString::from("clone"),
        OsString::from("--depth"),
        OsString::from("1"),
        OsString::from("--branch"),
        OsString::from(compat::server_git_tag()),
        OsString::from(GITHUB_REPO_URL),
        repo_dir.as_os_str().to_os_string(),
    ]
}

#[derive(Deserialize)]
struct ServerPackageJson {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
}

/// Reads the `version` of a `pi-pocket` package folder (`<dir>/package.json`).
fn read_package_dir_version(dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(dir.join("package.json")).ok()?;
    let parsed: ServerPackageJson = serde_json::from_str(&raw).ok()?;
    if parsed.name.as_deref() != Some(compat::SERVER_NPM_PACKAGE) {
        return None;
    }
    parsed
        .version
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn package_version_in_range(dir: &Path) -> bool {
    read_package_dir_version(dir).is_some_and(|v| compat::is_server_version_supported(&v))
}

/// Reads the version of the `pi-pocket` package that a server runtime runs, from its
/// `package.json`. Follows a global bin symlink and the Windows `.cmd` shim layout.
pub fn read_server_package_version(source: &ServerInstallSource) -> Option<String> {
    let entry = source.entry_path();
    if entry.is_dir() {
        return read_package_dir_version(entry);
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    for path in [std::fs::canonicalize(entry).ok(), Some(entry.to_path_buf())]
        .into_iter()
        .flatten()
    {
        if let Some(bin_dir) = path.parent() {
            if let Some(pkg_dir) = bin_dir.parent() {
                candidates.push(pkg_dir.to_path_buf());
                candidates.push(
                    pkg_dir
                        .join("lib")
                        .join("node_modules")
                        .join(compat::SERVER_NPM_PACKAGE),
                );
            }
            candidates.push(
                bin_dir
                    .join("node_modules")
                    .join(compat::SERVER_NPM_PACKAGE),
            );
        }
    }
    candidates
        .iter()
        .find_map(|dir| read_package_dir_version(dir))
}

/// `true` when the app-managed server install at `entry` runs a version outside the supported
/// range (or one that cannot be read), so [`ensure_server_installed`] must replace it. A managed
/// folder that links a local checkout (`install.sh --use-local-server`) is never replaced.
fn managed_install_is_stale(managed_dir: &Path, entry: &Path) -> bool {
    let linked = std::fs::symlink_metadata(managed_dir)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    if linked || entry == managed_dir.join("bin").join("pi-pocket.js") {
        return false;
    }
    // A newer one stays, with a warning: an older server must not open its data.
    !read_server_package_version(&ServerInstallSource::Managed(entry.to_path_buf()))
        .is_some_and(|v| compat::is_server_version_supported(&v) || compat::is_newer_than_tested(&v))
}

fn infer_global_npm_prefix(entry_script: &Path) -> Option<PathBuf> {
    let bin_dir = entry_script.parent()?;
    if bin_dir.file_name() != Some(OsStr::new("bin")) {
        return None;
    }
    let pkg_dir = bin_dir.parent()?;
    let node_modules = pkg_dir.parent()?;
    if node_modules.file_name() != Some(OsStr::new("node_modules")) {
        return None;
    }
    let parent = node_modules.parent()?;
    if parent.file_name() == Some(OsStr::new("lib")) {
        return parent.parent().map(Path::to_path_buf);
    }
    #[cfg(windows)]
    {
        Some(parent.to_path_buf())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Spawns a local Pi Pocket server in `--desktop` mode from a resolved [`ServerInstallSource`].
///
/// Resolves Node.js via [`locate_node_runtime`] (preferring Bundled > Managed > System) and
/// prepends `<node_bin_dir>` to the child process's `PATH` so both the server and any
/// `Menu -> Update Pi Pocket` npm invocations use the bundled/managed Node runtime.
///
/// The child's stdin is kept piped so the Pi Pocket launcher exits cleanly when the returned
/// [`tokio::process::Child`] handle is dropped.
pub fn spawn_server_from_source(
    source: &ServerInstallSource,
    data_dir: Option<&Path>,
    port: Option<u16>,
) -> Result<tokio::process::Child, ProtocolError> {
    spawn_server_from_source_with_access(source, data_dir, port, None)
}

/// Builds the CLI arguments passed after `--desktop` for [`spawn_server_from_source_with_access`].
pub(crate) fn server_launch_extra_args(
    data_dir: Option<&Path>,
    port: Option<u16>,
    access_mode: Option<&str>,
) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(mode) = access_mode
        && crate::types::is_valid_access_mode(mode)
    {
        args.push(OsString::from("--access"));
        args.push(OsString::from(mode));
    }
    if let Some(data) = data_dir {
        args.push(OsString::from("--data"));
        args.push(data.as_os_str().to_os_string());
    }
    if let Some(port) = port {
        args.push(OsString::from("--port"));
        args.push(OsString::from(port.to_string()));
    }
    args
}

/// Spawns a local Pi Pocket server in `--desktop` mode with an optional `--access <mode>` flag.
///
/// When `access_mode` is `Some(m)` and valid (`local`, `lan`, `cloudflare`, `tailscale`,
/// `tailscale-serve`), passes `--access <m>` alongside `--desktop`.
///
/// The child's stdin is kept piped so holding the returned [`tokio::process::Child`] keeps
/// the server alive and dropping `stdin` / the child cleanly shuts down the `--desktop` server.
pub fn spawn_server_from_source_with_access(
    source: &ServerInstallSource,
    data_dir: Option<&Path>,
    port: Option<u16>,
    access_mode: Option<&str>,
) -> Result<tokio::process::Child, ProtocolError> {
    let node_runtime = locate_node_runtime();
    let node_bin_dir = node_runtime
        .as_ref()
        .and_then(|r| r.bin_dir())
        .map(Path::to_path_buf);

    let mut path_prefixes: Vec<PathBuf> = Vec::new();
    if let Some(ref bin_dir) = node_bin_dir {
        path_prefixes.push(bin_dir.clone());
    }

    let mut inferred_npm_prefix: Option<PathBuf> = None;

    let mut cmd = match source {
        ServerInstallSource::GlobalBin(bin) => {
            let mut c = tokio::process::Command::new(bin);
            c.arg("--desktop");
            c
        }
        ServerInstallSource::Bundled(path)
        | ServerInstallSource::Managed(path)
        | ServerInstallSource::DevCheckout(path) => {
            let (entry_script, work_dir) = if path.is_dir() {
                (path.join("bin").join("pi-pocket.js"), path.to_path_buf())
            } else {
                let work_dir = path
                    .parent()
                    .and_then(|p| {
                        if p.file_name() == Some(OsStr::new("bin")) {
                            p.parent()
                        } else {
                            Some(p)
                        }
                    })
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf();
                (path.to_path_buf(), work_dir)
            };

            if let Some(prefix) = infer_global_npm_prefix(&entry_script) {
                let prefix_bin = prefix.join("bin");
                if prefix_bin.is_dir() {
                    path_prefixes.push(prefix_bin);
                }
                inferred_npm_prefix = Some(prefix);
            }

            let node_program = node_runtime
                .as_ref()
                .map(|r| r.node_path())
                .unwrap_or_else(|| Path::new(node_exe_name()));

            let mut c = tokio::process::Command::new(node_program);
            c.arg(&entry_script).arg("--desktop");
            if work_dir.is_dir() {
                c.current_dir(&work_dir);
            }
            c
        }
    };

    // macOS: the login shell's environment (Homebrew's PATH); the lines below still win.
    #[cfg(target_os = "macos")]
    cmd.envs(crate::login_env::login_env().iter().cloned());

    if !path_prefixes.is_empty() {
        let prefix_refs: Vec<&Path> = path_prefixes.iter().map(PathBuf::as_path).collect();
        cmd.env("PATH", build_path_with_prefix_dirs(&prefix_refs));
    }

    if let Some(prefix) = inferred_npm_prefix {
        if std::env::var_os("NPM_CONFIG_PREFIX").is_none() {
            cmd.env("NPM_CONFIG_PREFIX", prefix);
        }
        cmd.env("NPM_CONFIG_UPDATE_NOTIFIER", "false");
    }

    // Never pass the desktop app's token or target URL into the spawned server or its agent child
    // processes: the server reads its own `config.json` from `--data` (SEC-08).
    cmd.env_remove("PI_POCKET_TOKEN")
        .env_remove("PI_POCKET_URL");
    no_console_async(&mut cmd);

    for arg in server_launch_extra_args(data_dir, port, access_mode) {
        cmd.arg(arg);
    }

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(open_launcher_stderr(data_dir));

    Ok(cmd.spawn()?)
}

/// Opens `<data_dir>/launcher.log` for the managed launcher's stderr (TR-16), rotating a prior
/// log to `launcher.old.log`. Falls back to `Stdio::null()` if the log cannot be opened.
fn open_launcher_stderr(data_dir: Option<&Path>) -> Stdio {
    let dir = data_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(default_data_dir);
    if let Err(err) = std::fs::create_dir_all(&dir) {
        tracing::warn!(
            path = %dir.display(),
            error = %err,
            "Failed to create data folder for launcher.log"
        );
        return Stdio::null();
    }
    let log_path = dir.join("launcher.log");
    if log_path.exists() {
        let _ = std::fs::rename(&log_path, dir.join("launcher.old.log"));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(&log_path) {
        Ok(file) => Stdio::from(file),
        Err(err) => {
            tracing::warn!(
                path = %log_path.display(),
                error = %err,
                "Failed to open launcher.log"
            );
            Stdio::null()
        }
    }
}

/// Spawns `node <repo_dir>/bin/pi-pocket.js --desktop` with piped stdin (so the server stops
/// cleanly when the returned child handle is dropped) and optional `--data` / `--port` flags.
pub fn spawn_local_desktop_server(
    repo_dir: &Path,
    data_dir: Option<&Path>,
    port: Option<u16>,
) -> Result<tokio::process::Child, ProtocolError> {
    let source = ServerInstallSource::DevCheckout(repo_dir.join("bin").join("pi-pocket.js"));
    spawn_server_from_source(&source, data_dir, port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("pp-protocol-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_stub_file(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, "#!/usr/bin/env node\n").unwrap();
    }

    #[cfg(unix)]
    fn make_executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }

    /// Writes a temporary script cleanly (`File::create`, `write_all`, `sync_all`, drop handle)
    /// before marking it executable so no write handle stays open when a test spawns it (X-169).
    #[cfg(unix)]
    fn write_executable_script(path: &Path, body: &str) {
        use std::io::Write;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        {
            let mut file = fs::File::create(path).unwrap();
            file.write_all(body.as_bytes()).unwrap();
            file.sync_all().unwrap();
        }
        make_executable(path);
    }

    /// So a first managed install never downloads a server that the profile then refuses.
    #[test]
    fn the_server_that_the_app_installs_opens_every_profile() {
        for kind in [
            ProfileKind::New,
            ProfileKind::Legacy,
            ProfileKind::Bare,
            ProfileKind::Unknown,
        ] {
            assert!(!kind.refuses(Some(compat::TESTED_SERVER_VERSION)), "{kind:?}");
        }
    }

    #[test]
    fn an_older_server_does_not_open_a_clean_slate_profile() {
        let dir = TempDir::new();
        let refuses = |version| profile_kind(&dir.0).refuses(version);
        assert!(!refuses(Some("0.36.7")), "no profile yet");

        fs::write(dir.0.join("config.json"), r#"{"version":1,"ownerToken":"t"}"#).unwrap();
        assert!(!refuses(Some("0.36.7")), "a profile from before 0.37");

        fs::write(
            dir.0.join("config.json"),
            r#"{"version":1,"ownerToken":"t","cleanSlate":true}"#,
        )
        .unwrap();
        for version in [Some("0.36.7"), Some("0.37.0-beta.1"), Some("?"), None] {
            assert!(refuses(version), "{version:?}");
        }
        for version in ["0.37.0-beta.2", "0.37.0", "0.38.1"] {
            assert!(!refuses(Some(version)), "{version}");
        }
    }

    #[test]
    fn an_older_server_does_not_open_a_profile_that_cannot_be_read() {
        let dir = TempDir::new();
        let config = dir.0.join("config.json");
        let check = || {
            let kind = profile_kind(&dir.0);
            assert_eq!(kind, ProfileKind::Unknown);
            for version in [Some("0.36.7"), Some("?"), None] {
                assert!(kind.refuses(version), "{version:?}");
            }
            assert!(!kind.refuses(Some("0.37.0")));
        };
        for raw in [&b""[..], b"{\"cleanSlate\":tr", b"[]", b"\xff"] {
            fs::write(&config, raw).unwrap();
            check();
        }
        fs::remove_file(&config).unwrap();
        fs::create_dir(&config).unwrap();
        check();
        fs::remove_dir(&config).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.0.join("gone"), &config).unwrap();
            check();
        }

        let new = profile_kind(&dir.0.join("new"));
        assert_eq!(new, ProfileKind::New);
        assert!(!new.refuses(Some("0.36.7")) && !new.refuses(None));
    }

    #[test]
    fn data_without_its_config_is_not_a_new_profile() {
        let dir = TempDir::new();
        let refuses = |version| profile_kind(&dir.0).refuses(version);
        assert!(!refuses(Some("0.36.7")) && !refuses(None), "an empty folder");
        for name in ["launcher.log", "launcher.json", ".DS_Store"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        assert_eq!(profile_kind(&dir.0), ProfileKind::New);

        fs::write(dir.0.join("pocket.sqlite"), "").unwrap();
        assert_eq!(profile_kind(&dir.0), ProfileKind::Unknown);
        for version in [Some("0.36.7"), Some("0.37.0-beta.1"), Some("?"), None] {
            assert!(refuses(version), "{version:?}");
        }
        assert!(!refuses(Some(compat::TESTED_SERVER_VERSION)));
    }

    #[test]
    fn the_data_folder_is_absolute_and_as_node_resolves_it() {
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(resolve_data_dir(Some(Path::new("data"))), cwd.join("data"));
        assert_eq!(resolve_data_dir(Some(Path::new("./a/../data/"))), cwd.join("data"));
        assert_eq!(resolve_data_dir(Some(Path::new(""))), resolve_data_dir(None));
        assert!(resolve_data_dir(None).is_absolute());
    }

    #[test]
    fn parse_owner_token_and_running_json() {
        let token = parse_owner_token_json(
            r#"{"ownerToken":"tok_abc123","users":[{"id":"u1","name":"Owner"}]}"#,
        )
        .unwrap();
        assert_eq!(token, "tok_abc123");

        assert!(parse_owner_token_json(r#"{"ownerToken":"   "}"#).is_err());
        assert!(parse_owner_token_json(r#"{"other":1}"#).is_err());

        let running = parse_running_server_json(
            r#"{"version":1,"pid":4242,"url":"http://127.0.0.1:9999","desktop":true}"#,
        )
        .unwrap();
        assert_eq!(running.version, 1);
        assert_eq!(running.pid, 4242);
        assert_eq!(running.url.as_deref(), Some("http://127.0.0.1:9999"));
        assert!(running.desktop);

        let socket_running =
            parse_running_server_json(r#"{"version":1,"pid":123,"url":null,"desktop":false}"#)
                .unwrap();
        assert_eq!(socket_running.url, None);
        assert!(!socket_running.desktop);
    }

    /// SEC-FIX-1 (finding 6): PowerShell runs by its full path in `System32`, never from `PATH`.
    #[test]
    fn sec6_powershell_by_full_path() {
        let exe = windows_powershell();
        assert!(exe.is_absolute() || exe.starts_with(r"C:\Windows"), "{exe:?}");
        assert!(exe.ends_with("powershell.exe"));
        assert!(
            exe.components().any(|c| c.as_os_str() == "System32"),
            "{exe:?}"
        );
    }

    /// SEC-FIX-1 (finding 7): the owner token goes only to an address that a launcher writes.
    #[test]
    fn sec7_launcher_url_is_http_to_an_ip_or_localhost() {
        for good in [
            "http://127.0.0.1:8787",
            "http://localhost:8787",
            "http://[::1]:8787",
            "http://100.101.102.103:8787",
        ] {
            assert!(is_launcher_url(good), "{good}");
        }
        for bad in [
            "",
            "https://127.0.0.1:8787",
            "http://evil.example:8787",
            "http://u:p@127.0.0.1:8787",
            "http://127.0.0.1:8787/x",
            "http://127.0.0.1:8787/?a=1",
            "file:///tmp/x",
        ] {
            assert!(!is_launcher_url(bad), "{bad:?}");
        }
        let dir = TempDir::new();
        fs::write(dir.0.join("config.json"), r#"{"ownerToken":"t"}"#).unwrap();
        fs::write(
            dir.0.join("launcher-running.json"),
            format!(
                r#"{{"version":1,"pid":{},"url":"http://evil.example:80","desktop":false}}"#,
                std::process::id()
            ),
        )
        .unwrap();
        assert_eq!(discover_local_server(Some(&dir.0)), None);
    }

    #[test]
    fn t03_sec02_discover_local_server_needs_a_live_launcher_of_this_user() {
        let dir = TempDir::new();
        let my_pid = std::process::id();
        let write_running = |pid: u32, url: &str, desktop: bool| {
            fs::write(
                dir.0.join("launcher-running.json"),
                format!(r#"{{"version":1,"pid":{pid},"url":{url},"desktop":{desktop}}}"#),
            )
            .unwrap();
        };

        write_running(my_pid, r#""http://127.0.0.1:9876""#, false);
        assert!(
            discover_local_server(Some(&dir.0)).is_none(),
            "no config.json: no token"
        );

        fs::write(
            dir.0.join("config.json"),
            r#"{"ownerToken":"owner-secret-token"}"#,
        )
        .unwrap();
        fs::remove_file(dir.0.join("launcher-running.json")).unwrap();
        assert_eq!(
            discover_local_server(Some(&dir.0)),
            None,
            "no launcher-running.json: no guessed address for the owner token"
        );

        #[cfg(unix)]
        {
            write_running(u32::MAX - 1, r#""http://127.0.0.1:9876""#, false);
            assert_eq!(discover_local_server(Some(&dir.0)), None, "dead pid");
        }

        write_running(my_pid, "null", false);
        assert_eq!(
            discover_local_server(Some(&dir.0)),
            None,
            "socket-only launcher: no URL"
        );

        #[cfg(target_os = "linux")]
        {
            write_running(1, r#""http://127.0.0.1:9876""#, false);
            let init_is_ours =
                std::os::unix::fs::MetadataExt::uid(&fs::metadata("/proc/1").unwrap())
                    == std::os::unix::fs::MetadataExt::uid(&fs::metadata("/proc/self").unwrap());
            if !init_is_ours {
                assert_eq!(
                    discover_local_server(Some(&dir.0)),
                    None,
                    "a process of another user"
                );
            }
        }

        fs::write(dir.0.join("launcher.json"), r#"{"access":"lan"}"#).unwrap();
        write_running(my_pid, r#""http://127.0.0.1:9876""#, false);
        let console = discover_local_server(Some(&dir.0)).unwrap();
        assert_eq!(
            console,
            LocalDiscovery {
                url: "http://127.0.0.1:9876".into(),
                token: "owner-secret-token".into(),
                pid: my_pid,
                access_mode: Some("lan".into()),
            }
        );

        write_running(my_pid, r#""http://127.0.0.1:9876""#, true);
        let desktop = discover_local_server(Some(&dir.0)).unwrap();
        assert_eq!(
            desktop.access_mode, None,
            "the console's choice is not shown for a desktop-started server"
        );
    }

    #[test]
    fn t03_sec02_pid_or_descendant_follows_the_process_tree() {
        let my_pid = std::process::id();
        assert!(is_pid_or_descendant(my_pid, my_pid));
        assert!(!is_pid_or_descendant(0, my_pid));
        assert!(!is_pid_or_descendant(my_pid, 0));

        #[cfg(unix)]
        {
            let mut child = std::process::Command::new("sleep")
                .arg("30")
                .stdin(Stdio::null())
                .spawn()
                .unwrap();
            let child_pid = child.id();
            assert!(
                is_pid_or_descendant(child_pid, my_pid),
                "a child descends from us"
            );
            assert!(
                !is_pid_or_descendant(my_pid, child_pid),
                "we do not descend from our child"
            );
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    #[test]
    fn discover_local_server_live() {
        let dir = TempDir::new();
        fs::write(
            dir.0.join("config.json"),
            r#"{"ownerToken":"owner-secret-token"}"#,
        )
        .unwrap();

        // With live PID (our own PID) -> uses URL from launcher-running.json
        let my_pid = std::process::id();
        fs::write(
            dir.0.join("launcher-running.json"),
            format!(
                r#"{{"version":1,"pid":{my_pid},"url":"http://127.0.0.1:9876","desktop":true}}"#
            ),
        )
        .unwrap();

        let running = read_running_server(&dir.0).unwrap();
        assert_eq!(running.pid, my_pid);
        assert_eq!(running.url.as_deref(), Some("http://127.0.0.1:9876"));

        let discovered = discover_local_server(Some(&dir.0)).unwrap();
        assert_eq!(discovered.url, "http://127.0.0.1:9876");
        assert_eq!(discovered.token, "owner-secret-token");
        assert_eq!(discovered.pid, my_pid);

        // With a clearly dead PID -> read_running_server returns None
        let dead_pid = u32::MAX - 1;
        fs::write(
            dir.0.join("launcher-running.json"),
            format!(
                r#"{{"version":1,"pid":{dead_pid},"url":"http://127.0.0.1:9876","desktop":false}}"#
            ),
        )
        .unwrap();

        #[cfg(unix)]
        assert!(read_running_server(&dir.0).is_none());
    }

    #[test]
    fn managed_server_dir_respects_env_priority() {
        // 1. Explicit PI_POCKET_SERVER_DIR wins over XDG and home
        assert_eq!(
            managed_server_dir_from(
                Some(OsString::from("/custom/server")),
                Some(OsString::from("/xdg/data")),
                Some(PathBuf::from("/home/alice")),
            ),
            PathBuf::from("/custom/server")
        );

        // Empty PI_POCKET_SERVER_DIR falls through to XDG_DATA_HOME
        assert_eq!(
            managed_server_dir_from(
                Some(OsString::new()),
                Some(OsString::from("/xdg/data")),
                Some(PathBuf::from("/home/alice")),
            ),
            PathBuf::from("/xdg/data")
                .join("pi-pocket-desktop")
                .join("server")
        );

        // Missing/empty XDG_DATA_HOME falls back to ~/.local/share/pi-pocket-desktop/server
        assert_eq!(
            managed_server_dir_from(
                None,
                Some(OsString::new()),
                Some(PathBuf::from("/home/alice")),
            ),
            PathBuf::from("/home/alice")
                .join(".local")
                .join("share")
                .join("pi-pocket-desktop")
                .join("server")
        );

        // Public wrapper always returns a non-empty path
        assert!(!managed_server_dir().as_os_str().is_empty());
    }

    #[test]
    fn locate_server_runtime_strict_priority_order() {
        let root = TempDir::new();
        let exe_dir = root.0.join("app").join("bin");
        let managed_dir = root.0.join("managed");
        let path_bin_dir = root.0.join("path-bin");
        let dev_repo = root.0.join("dev-repo");
        let fake_cwd = root.0.join("workspace").join("pi-pocket-rune");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&managed_dir).unwrap();
        fs::create_dir_all(&path_bin_dir).unwrap();
        fs::create_dir_all(&fake_cwd).unwrap();

        let path_env = std::env::join_paths([&path_bin_dir]).unwrap();

        // Nothing present -> None
        assert!(
            locate_server_runtime_with(
                Some(&exe_dir),
                &managed_dir,
                Some(path_env.as_os_str()),
                Some(&dev_repo),
            )
            .is_none()
        );

        // Sibling ../pi-pocket/bin/pi-pocket.js present without an explicit hint -> None (SEC-04)
        let sibling_entry = root
            .0
            .join("workspace")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js");
        write_stub_file(&sibling_entry);
        assert!(
            locate_server_runtime_with(
                Some(&exe_dir),
                &managed_dir,
                Some(path_env.as_os_str()),
                None,
            )
            .is_none()
        );
        // Non-existent explicit hint also stays None (never falls back to sibling)
        assert!(
            locate_server_runtime_with(
                Some(&exe_dir),
                &managed_dir,
                Some(path_env.as_os_str()),
                Some(&dev_repo),
            )
            .is_none()
        );

        // Explicit dev_repo_hint -> DevCheckout
        let hint_entry = dev_repo.join("bin").join("pi-pocket.js");
        write_stub_file(&hint_entry);
        let found = locate_server_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            Some(&dev_repo),
        )
        .unwrap();
        assert_eq!(found, ServerInstallSource::DevCheckout(hint_entry.clone()));
        assert_eq!(found.entry_path(), hint_entry.as_path());
        assert_eq!(found.label(), "dev-checkout");

        // Add global CLI in PATH -> GlobalBin beats DevCheckout
        let global_bin = path_bin_dir.join("pi-pocket");
        write_stub_file(&global_bin);
        #[cfg(unix)]
        {
            // Non-executable file on PATH must be ignored
            let found = locate_server_runtime_with(
                Some(&exe_dir),
                &managed_dir,
                Some(path_env.as_os_str()),
                Some(&dev_repo),
            )
            .unwrap();
            assert_eq!(found.label(), "dev-checkout");

            make_executable(&global_bin);
        }
        let found = locate_server_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            Some(&dev_repo),
        )
        .unwrap();
        assert_eq!(found, ServerInstallSource::GlobalBin(global_bin.clone()));
        assert_eq!(found.entry_path(), global_bin.as_path());
        assert_eq!(found.label(), "global");

        // Add managed repo install -> Managed beats GlobalBin
        let managed_repo_entry = managed_dir.join("repo").join("bin").join("pi-pocket.js");
        write_stub_file(&managed_repo_entry);
        let found = locate_server_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            Some(&dev_repo),
        )
        .unwrap();
        assert_eq!(found, ServerInstallSource::Managed(managed_repo_entry));
        assert_eq!(found.label(), "managed");

        // Managed npm node_modules beats managed/repo
        let managed_npm_entry = managed_dir
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js");
        write_stub_file(&managed_npm_entry);
        let found = locate_server_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            Some(&dev_repo),
        )
        .unwrap();
        assert_eq!(found, ServerInstallSource::Managed(managed_npm_entry));

        // Add bundled ../share/pi-pocket-desktop/server/... -> Bundled beats Managed
        let bundled_share_entry = exe_dir
            .join("..")
            .join("share")
            .join("pi-pocket-desktop")
            .join("server")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js");
        write_stub_file(&bundled_share_entry);
        let found = locate_server_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            Some(&dev_repo),
        )
        .unwrap();
        assert_eq!(found, ServerInstallSource::Bundled(bundled_share_entry));
        assert_eq!(found.label(), "bundled");

        // Bundled alongside exe (<exe_dir>/server/bin/pi-pocket.js) is highest priority
        let bundled_direct_entry = exe_dir.join("server").join("bin").join("pi-pocket.js");
        write_stub_file(&bundled_direct_entry);
        let found = locate_server_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            Some(&dev_repo),
        )
        .unwrap();
        assert_eq!(
            found,
            ServerInstallSource::Bundled(bundled_direct_entry.clone())
        );
        assert_eq!(found.entry_path(), bundled_direct_entry.as_path());
    }

    #[test]
    fn node_version_parsing_and_minimum_check() {
        assert_eq!(parse_node_version("v22.19.0\n"), Some((22, 19, 0)));
        assert_eq!(parse_node_version("v26.12.1"), Some((26, 12, 1)));
        assert_eq!(parse_node_version("v26.13.1"), Some((26, 13, 1)));
        assert_eq!(parse_node_version("22.18.9-nightly"), Some((22, 18, 9)));
        assert!(parse_node_version("not-a-version").is_none());

        assert!(is_node_version_supported(22, 19));
        assert!(is_node_version_supported(24, 0));
        assert!(is_node_version_supported(26, 13));
        assert!(!is_node_version_supported(22, 18));
        assert!(!is_node_version_supported(20, 19));
    }

    #[test]
    fn managed_node_dir_respects_env_priority() {
        assert_eq!(
            managed_node_dir_from(
                Some(OsString::from("/custom/node")),
                Some(OsString::from("/xdg/data")),
                Some(PathBuf::from("/home/alice")),
            ),
            PathBuf::from("/custom/node")
        );

        assert_eq!(
            managed_node_dir_from(
                Some(OsString::new()),
                Some(OsString::from("/xdg/data")),
                Some(PathBuf::from("/home/alice")),
            ),
            PathBuf::from("/xdg/data")
                .join("pi-pocket-desktop")
                .join("node")
        );

        assert_eq!(
            managed_node_dir_from(
                None,
                Some(OsString::new()),
                Some(PathBuf::from("/home/alice")),
            ),
            PathBuf::from("/home/alice")
                .join(".local")
                .join("share")
                .join("pi-pocket-desktop")
                .join("node")
        );

        assert!(!managed_node_dir().as_os_str().is_empty());
    }

    /// Validates a temporary fake-node shell script through `sh <path> --version` on Unix so the
    /// test never directly `execve`s a newly written script (avoiding `ETXTBSY` under parallel
    /// `cargo test --workspace`, X-169).
    #[cfg(unix)]
    fn node_validator_for_test(path: &Path) -> bool {
        let output = match std::process::Command::new("sh")
            .arg(path)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            Ok(out) if out.status.success() => out,
            _ => return false,
        };

        let version_str = String::from_utf8_lossy(&output.stdout);
        parse_node_version(&version_str)
            .is_some_and(|(major, minor, _)| is_node_version_supported(major, minor))
    }

    #[cfg(unix)]
    fn run_locate_node_runtime_strict_priority_order() {
        let root = TempDir::new();
        let exe_dir = root.0.join("app").join("bin");
        let managed_dir = root.0.join("managed-node");
        let old_path_dir = root.0.join("path-old");
        let good_path_dir = root.0.join("path-good");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&managed_dir).unwrap();
        fs::create_dir_all(&old_path_dir).unwrap();
        fs::create_dir_all(&good_path_dir).unwrap();

        let path_env = std::env::join_paths([&old_path_dir, &good_path_dir]).unwrap();

        // Nothing present -> None
        assert!(
            locate_node_runtime_with(
                Some(&exe_dir),
                &managed_dir,
                Some(path_env.as_os_str()),
                node_validator_for_test,
            )
            .is_none()
        );

        // Old system node (< 22.19) on PATH must be rejected
        let old_node = old_path_dir.join(node_exe_name());
        write_executable_script(&old_node, "#!/bin/sh\necho v20.18.0\n");
        assert!(
            locate_node_runtime_with(
                Some(&exe_dir),
                &managed_dir,
                Some(path_env.as_os_str()),
                node_validator_for_test,
            )
            .is_none()
        );

        // Valid system node (>= 22.19) later in PATH is selected -> System
        let good_node = good_path_dir.join(node_exe_name());
        write_executable_script(&good_node, "#!/bin/sh\necho v26.13.1\n");
        let found = locate_node_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            node_validator_for_test,
        )
        .unwrap();
        assert_eq!(found, NodeRuntimeSource::System(good_node.clone()));
        assert_eq!(found.node_path(), good_node.as_path());
        assert_eq!(found.bin_dir(), Some(good_path_dir.as_path()));
        assert_eq!(found.label(), "system");

        // Managed node beats System node
        let managed_node = managed_dir.join("bin").join(node_exe_name());
        write_executable_script(&managed_node, "#!/bin/sh\necho v26.13.1\n");
        let found = locate_node_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            node_validator_for_test,
        )
        .unwrap();
        assert_eq!(found, NodeRuntimeSource::Managed(managed_node.clone()));
        assert_eq!(found.label(), "managed");

        // Bundled ../share/pi-pocket-desktop/node/bin/node beats Managed
        let bundled_share_node = exe_dir
            .join("..")
            .join("share")
            .join("pi-pocket-desktop")
            .join("node")
            .join("bin")
            .join(node_exe_name());
        write_executable_script(&bundled_share_node, "#!/bin/sh\necho v26.13.1\n");
        let found = locate_node_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            node_validator_for_test,
        )
        .unwrap();
        assert_eq!(found, NodeRuntimeSource::Bundled(bundled_share_node));
        assert_eq!(found.label(), "bundled");

        // Bundled alongside exe (<exe_dir>/node/bin/node) is highest priority
        let bundled_direct_node = exe_dir.join("node").join("bin").join(node_exe_name());
        write_executable_script(&bundled_direct_node, "#!/bin/sh\necho v26.13.1\n");
        let found = locate_node_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            node_validator_for_test,
        )
        .unwrap();
        assert_eq!(
            found,
            NodeRuntimeSource::Bundled(bundled_direct_node.clone())
        );
        assert_eq!(found.node_path(), bundled_direct_node.as_path());
    }

    #[cfg(unix)]
    #[test]
    fn locate_node_runtime_strict_priority_order() {
        run_locate_node_runtime_strict_priority_order();
    }

    #[test]
    fn locate_server_runtime_supports_global_npm_prefix_layout() {
        let root = TempDir::new();
        let exe_dir = root.0.join("app").join("bin");
        let managed_dir = root.0.join("managed");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&managed_dir).unwrap();

        // 1. Managed global npm prefix layout (<managed_dir>/lib/node_modules/pi-pocket/bin/pi-pocket.js)
        let managed_global_entry = managed_dir
            .join("lib")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js");
        write_stub_file(&managed_global_entry);
        let found = locate_server_runtime_with(Some(&exe_dir), &managed_dir, None, None).unwrap();
        assert_eq!(
            found,
            ServerInstallSource::Managed(managed_global_entry.clone())
        );
        assert_eq!(
            infer_global_npm_prefix(&managed_global_entry),
            Some(managed_dir.clone())
        );

        // 2. Bundled ../share/pi-pocket-desktop/server/lib/node_modules/pi-pocket/bin/pi-pocket.js
        let share_server_dir = exe_dir
            .join("..")
            .join("share")
            .join("pi-pocket-desktop")
            .join("server");
        let bundled_share_global_entry = share_server_dir
            .join("lib")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js");
        write_stub_file(&bundled_share_global_entry);
        let found = locate_server_runtime_with(Some(&exe_dir), &managed_dir, None, None).unwrap();
        assert_eq!(
            found,
            ServerInstallSource::Bundled(bundled_share_global_entry.clone())
        );
        assert_eq!(
            infer_global_npm_prefix(&bundled_share_global_entry),
            Some(share_server_dir)
        );

        // 3. Bundled alongside exe (<exe_dir>/server/lib/node_modules/pi-pocket/bin/pi-pocket.js)
        let direct_server_dir = exe_dir.join("server");
        let bundled_direct_global_entry = direct_server_dir
            .join("lib")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js");
        write_stub_file(&bundled_direct_global_entry);
        let found = locate_server_runtime_with(Some(&exe_dir), &managed_dir, None, None).unwrap();
        assert_eq!(
            found,
            ServerInstallSource::Bundled(bundled_direct_global_entry.clone())
        );
        assert_eq!(
            infer_global_npm_prefix(&bundled_direct_global_entry),
            Some(direct_server_dir)
        );
    }

    #[test]
    fn node_dist_targets_cover_all_six_platforms() {
        let cases = [
            (
                "linux",
                "x86_64",
                "node-v26.15.1-linux-x64.tar.xz",
                NodeArchiveFormat::TarXz,
                BUNDLED_NODE_SHA256_LINUX_X64,
            ),
            (
                "linux",
                "aarch64",
                "node-v26.15.1-linux-arm64.tar.xz",
                NodeArchiveFormat::TarXz,
                BUNDLED_NODE_SHA256_LINUX_ARM64,
            ),
            (
                "macos",
                "aarch64",
                "node-v26.15.1-darwin-arm64.tar.gz",
                NodeArchiveFormat::TarGz,
                BUNDLED_NODE_SHA256_DARWIN_ARM64,
            ),
            (
                "macos",
                "x86_64",
                "node-v26.15.1-darwin-x64.tar.gz",
                NodeArchiveFormat::TarGz,
                BUNDLED_NODE_SHA256_DARWIN_X64,
            ),
            (
                "windows",
                "x86_64",
                "node-v26.15.1-win-x64.zip",
                NodeArchiveFormat::Zip,
                BUNDLED_NODE_SHA256_WIN_X64,
            ),
            (
                "windows",
                "aarch64",
                "node-v26.15.1-win-arm64.zip",
                NodeArchiveFormat::Zip,
                BUNDLED_NODE_SHA256_WIN_ARM64,
            ),
        ];

        for (os, arch, expected_file, expected_fmt, expected_sha) in cases {
            let target = NodeDistTarget::for_target(os, arch).unwrap();
            assert_eq!(target.format, expected_fmt);
            assert_eq!(target.archive_filename(), expected_file);
            assert_eq!(
                target.download_url(),
                format!("https://nodejs.org/dist/v26.15.1/{expected_file}")
            );
            assert_eq!(target.sha256, expected_sha);
            assert_eq!(expected_sha.len(), 64);
        }

        assert!(NodeDistTarget::for_target("freebsd", "x86_64").is_none());
    }

    #[test]
    fn server_launch_extra_args_includes_valid_access_mode() {
        let data = Path::new("/tmp").join("pp-data");
        let data_str = data.to_string_lossy().into_owned();
        let args = server_launch_extra_args(Some(&data), Some(9000), Some("cloudflare"));
        let strs: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            strs,
            vec!["--access", "cloudflare", "--data", data_str.as_str(), "--port", "9000"]
        );

        let invalid = server_launch_extra_args(None, None, Some("bogus"));
        assert!(invalid.is_empty());

        let none = server_launch_extra_args(None, None, None);
        assert!(none.is_empty());
    }

    #[test]
    fn read_launcher_access_mode_reads_launcher_json_and_serve_mount() {
        let dir = std::env::temp_dir().join(format!("pp-launcher-access-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        assert_eq!(read_launcher_access_mode(&dir), None);

        std::fs::write(dir.join("serve-mount.json"), r#"{"port":8787}"#).unwrap();
        assert_eq!(
            read_launcher_access_mode(&dir).as_deref(),
            Some("tailscale-serve")
        );

        std::fs::write(dir.join("launcher.json"), r#"{"access":"serve"}"#).unwrap();
        assert_eq!(
            read_launcher_access_mode(&dir).as_deref(),
            Some("tailscale-serve")
        );

        std::fs::write(dir.join("launcher.json"), r#"{"access":"cloudflare"}"#).unwrap();
        assert_eq!(
            read_launcher_access_mode(&dir).as_deref(),
            Some("cloudflare")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_package_json(dir: &Path, name: &str, version: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("package.json"),
            format!(r#"{{"name":"{name}","version":"{version}"}}"#),
        )
        .unwrap();
    }

    #[test]
    fn managed_install_command_pins_the_tested_version() {
        let dir = Path::new("/managed").join("server");
        let dir_str = dir.to_string_lossy().into_owned();
        let args: Vec<String> = managed_npm_install_args(&dir)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "install",
                "--global",
                "--prefix",
                dir_str.as_str(),
                "--no-audit",
                "--no-fund",
                "--omit=dev",
                "--ignore-scripts",
                &format!("pi-pocket@{}", compat::TESTED_SERVER_VERSION),
            ]
        );
        assert!(!args.iter().any(|a| a.contains("latest")));

        let repo = dir.join("repo");
        let repo_str = repo.to_string_lossy().into_owned();
        let clone: Vec<String> = pinned_git_clone_args(&repo)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let tag = format!("v{}", compat::TESTED_SERVER_VERSION);
        assert_eq!(
            clone,
            [
                "clone",
                "--depth",
                "1",
                "--branch",
                tag.as_str(),
                GITHUB_REPO_URL,
                repo_str.as_str(),
            ]
        );
    }

    #[test]
    fn read_server_package_version_for_each_layout() {
        let dir = TempDir::new();
        let tested = compat::TESTED_SERVER_VERSION;

        // npm global prefix layout: <prefix>/lib/node_modules/pi-pocket/bin/pi-pocket.js
        let pkg = dir
            .0
            .join("g")
            .join("lib")
            .join("node_modules")
            .join("pi-pocket");
        let entry = pkg.join("bin").join("pi-pocket.js");
        write_stub_file(&entry);
        write_package_json(&pkg, "pi-pocket", tested);
        assert_eq!(
            read_server_package_version(&ServerInstallSource::Managed(entry.clone())).as_deref(),
            Some(tested)
        );

        // Checkout folder given as a directory.
        let repo = dir.0.join("repo");
        write_stub_file(&repo.join("bin").join("pi-pocket.js"));
        write_package_json(&repo, "pi-pocket", "0.35.0");
        assert_eq!(
            read_server_package_version(&ServerInstallSource::DevCheckout(repo.clone())).as_deref(),
            Some("0.35.0")
        );

        // A package.json of another package does not count.
        let other = dir.0.join("other");
        write_stub_file(&other.join("bin").join("pi-pocket.js"));
        write_package_json(&other, "not-pi-pocket", tested);
        assert_eq!(
            read_server_package_version(&ServerInstallSource::DevCheckout(
                other.join("bin").join("pi-pocket.js")
            )),
            None
        );

        // Windows shim layout: <prefix>/pi-pocket.cmd + <prefix>/node_modules/pi-pocket
        let win = dir.0.join("win");
        write_stub_file(&win.join("pi-pocket.cmd"));
        write_package_json(
            &win.join("node_modules").join("pi-pocket"),
            "pi-pocket",
            "0.36.2",
        );
        assert_eq!(
            read_server_package_version(&ServerInstallSource::GlobalBin(win.join("pi-pocket.cmd")))
                .as_deref(),
            Some("0.36.2")
        );

        // Unix global bin symlink: <prefix>/bin/pi-pocket -> ../lib/node_modules/pi-pocket/bin/pi-pocket.js
        #[cfg(unix)]
        {
            let bin = dir.0.join("g").join("bin");
            fs::create_dir_all(&bin).unwrap();
            std::os::unix::fs::symlink(&entry, bin.join("pi-pocket")).unwrap();
            assert_eq!(
                read_server_package_version(&ServerInstallSource::GlobalBin(bin.join("pi-pocket")))
                    .as_deref(),
                Some(tested)
            );
        }
    }

    #[test]
    fn managed_install_is_stale_only_outside_the_supported_range() {
        let dir = TempDir::new();
        let managed = dir.0.join("server");
        let pkg = managed.join("lib").join("node_modules").join("pi-pocket");
        let entry = pkg.join("bin").join("pi-pocket.js");
        write_stub_file(&entry);

        // No readable package.json: replace it.
        assert!(managed_install_is_stale(&managed, &entry));

        write_package_json(&pkg, "pi-pocket", compat::TESTED_SERVER_VERSION);
        assert!(!managed_install_is_stale(&managed, &entry));

        write_package_json(&pkg, "pi-pocket", "0.30.0");
        assert!(managed_install_is_stale(&managed, &entry));

        write_package_json(&pkg, "pi-pocket", "99.0.0");
        assert!(!managed_install_is_stale(&managed, &entry), "never a downgrade");

        // A cloned repo of a supported version is kept.
        let repo = managed.join("repo");
        let repo_entry = repo.join("bin").join("pi-pocket.js");
        write_stub_file(&repo_entry);
        write_package_json(&repo, "pi-pocket", compat::TESTED_SERVER_VERSION);
        assert!(!managed_install_is_stale(&managed, &repo_entry));
        assert!(package_version_in_range(&repo));

        // A linked local checkout (`install.sh --use-local-server`) is never replaced.
        let linked_layout = managed.join("bin").join("pi-pocket.js");
        write_stub_file(&linked_layout);
        assert!(!managed_install_is_stale(&managed, &linked_layout));
        #[cfg(unix)]
        {
            let checkout = dir.0.join("checkout");
            let checkout_pkg = checkout.join("lib").join("node_modules").join("pi-pocket");
            write_stub_file(&checkout_pkg.join("bin").join("pi-pocket.js"));
            write_package_json(&checkout_pkg, "pi-pocket", "0.1.0");
            let link = dir.0.join("linked-server");
            std::os::unix::fs::symlink(&checkout, &link).unwrap();
            let link_entry = link
                .join("lib")
                .join("node_modules")
                .join("pi-pocket")
                .join("bin")
                .join("pi-pocket.js");
            assert!(!managed_install_is_stale(&link, &link_entry));
        }
    }

    #[cfg(unix)]
    const LAUNCHER_SPAWN_ETXTBSY_RETRIES: usize = 3;

    /// Retries a spawn operation up to `max_retries` times on `ExecutableFileBusy` (`ETXTBSY`),
    /// which Linux can return when another test thread forks while a freshly written script's
    /// write fd is open and the child has not yet reached `execve` (X-169).
    #[cfg(unix)]
    async fn retry_on_executable_file_busy<T, F>(
        max_retries: usize,
        base_delay: std::time::Duration,
        mut op: F,
    ) -> Result<T, ProtocolError>
    where
        F: FnMut(usize) -> Result<T, ProtocolError>,
    {
        let mut attempt = 0usize;
        loop {
            match op(attempt) {
                Ok(val) => return Ok(val),
                Err(ProtocolError::Io(err))
                    if err.kind() == std::io::ErrorKind::ExecutableFileBusy
                        && attempt < max_retries =>
                {
                    attempt += 1;
                    if !base_delay.is_zero() {
                        tokio::time::sleep(base_delay.saturating_mul(attempt as u32)).await;
                    }
                }
                Err(err) => return Err(err),
            }
        }
    }

    #[cfg(unix)]
    async fn run_spawn_writes_stderr_to_launcher_log() {
        let dir = TempDir::new();
        let data_dir = dir.0.join("data");
        let script = dir.0.join("fake-launcher.sh");
        write_executable_script(
            &script,
            "#!/bin/sh\necho 'launcher diagnostic line' >&2\nexit 1\n",
        );

        let source = ServerInstallSource::GlobalBin(script);
        let mut child = retry_on_executable_file_busy(
            LAUNCHER_SPAWN_ETXTBSY_RETRIES,
            std::time::Duration::from_millis(10),
            |_| spawn_server_from_source_with_access(&source, Some(&data_dir), None, None),
        )
        .await
        .expect("spawn fake launcher");
        let status = child.wait().await.expect("wait for fake launcher");
        assert_eq!(status.code(), Some(1));

        let log = fs::read_to_string(data_dir.join("launcher.log"))
            .expect("launcher.log should be created in the data folder");
        assert!(
            log.contains("launcher diagnostic line"),
            "launcher.log did not capture stderr: {log:?}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn t09_tr16_spawn_writes_stderr_to_launcher_log() {
        run_spawn_writes_stderr_to_launcher_log().await;
    }

    #[test]
    fn t21_sec04_dev_checkout_requires_explicit_hint() {
        let root = TempDir::new();
        let dev_repo = root.0.join("my-dev-repo");
        let entry = dev_repo.join("bin").join("pi-pocket.js");

        assert_eq!(locate_dev_checkout(None), None);
        assert_eq!(locate_dev_checkout(Some(Path::new(""))), None);
        assert_eq!(locate_dev_checkout(Some(&dev_repo)), None);

        write_stub_file(&entry);
        assert_eq!(locate_dev_checkout(None), None);
        assert_eq!(locate_dev_checkout(Some(&dev_repo)), Some(entry.clone()));
        assert_eq!(locate_dev_checkout(Some(&entry)), Some(entry));
    }

    #[test]
    fn t21_sec04_ensure_server_installed_dev_checkout_wins_only_with_hint() {
        let root = TempDir::new();
        let exe_dir = root.0.join("app").join("bin");
        let managed_dir = root.0.join("managed");
        let dev_repo = root.0.join("dev-repo");
        let dev_entry = dev_repo.join("bin").join("pi-pocket.js");
        let missing_repo = root.0.join("does-not-exist");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&managed_dir).unwrap();
        write_stub_file(&dev_entry);

        // No bundled/managed/global and no hint -> None (installs managed server)
        assert_eq!(
            locate_existing_for_install_with(Some(&exe_dir), &managed_dir, None, None),
            None
        );

        // Explicit hint without managed install -> DevCheckout wins
        assert_eq!(
            locate_existing_for_install_with(Some(&exe_dir), &managed_dir, None, Some(&dev_repo)),
            Some(ServerInstallSource::DevCheckout(dev_entry.clone()))
        );

        // Add managed server install
        let managed_entry = managed_dir
            .join("lib")
            .join("node_modules")
            .join("pi-pocket")
            .join("bin")
            .join("pi-pocket.js");
        write_stub_file(&managed_entry);

        // Without hint -> Managed
        assert_eq!(
            locate_existing_for_install_with(Some(&exe_dir), &managed_dir, None, None),
            Some(ServerInstallSource::Managed(managed_entry.clone()))
        );

        // With explicit valid hint -> DevCheckout wins over Managed
        assert_eq!(
            locate_existing_for_install_with(Some(&exe_dir), &managed_dir, None, Some(&dev_repo)),
            Some(ServerInstallSource::DevCheckout(dev_entry))
        );

        // With nonexistent hint -> falls back to Managed
        assert_eq!(
            locate_existing_for_install_with(
                Some(&exe_dir),
                &managed_dir,
                None,
                Some(&missing_repo),
            ),
            Some(ServerInstallSource::Managed(managed_entry))
        );
    }

    #[cfg(unix)]
    #[test]
    fn t73_x169_locate_node_validator_survives_open_write_handle() {
        let root = TempDir::new();
        let exe_dir = root.0.join("app").join("bin");
        let managed_dir = root.0.join("managed-node");
        let path_dir = root.0.join("path-good");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&managed_dir).unwrap();
        fs::create_dir_all(&path_dir).unwrap();

        let good_node = path_dir.join(node_exe_name());
        write_executable_script(&good_node, "#!/bin/sh\necho v26.13.1\n");

        // Hold an open writable fd to simulate a concurrent fork inheriting the write handle
        // before the child calls execve (the kernel condition behind ETXTBSY).
        let _open_write = fs::OpenOptions::new().write(true).open(&good_node).unwrap();

        let path_env = std::env::join_paths([&path_dir]).unwrap();
        let found = locate_node_runtime_with(
            Some(&exe_dir),
            &managed_dir,
            Some(path_env.as_os_str()),
            node_validator_for_test,
        );
        assert_eq!(
            found,
            Some(NodeRuntimeSource::System(good_node)),
            "test validator must not fail with ETXTBSY when a write fd is open"
        );
    }

    // Linux only: the kernel gives `ETXTBSY` for an `execve` of a file that is open for
    // writing. macOS runs the file (CI run 3: the first try succeeds), Windows has no `execve`.
    // The retry logic stays covered on every Unix by the injected-error test below.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[tokio::test]
    async fn t73_x169_spawn_recovers_from_real_executable_file_busy() {
        let dir = TempDir::new();
        let data_dir = dir.0.join("data");
        let script = dir.0.join("fake-launcher.sh");
        write_executable_script(
            &script,
            "#!/bin/sh\necho 'launcher diagnostic line' >&2\nexit 1\n",
        );

        // Hold an open writable fd on attempt 0 so the real kernel returns ETXTBSY, then release
        // it on attempt 1 (simulating a concurrent forked child calling execve and closing the
        // inherited O_CLOEXEC fd).
        let mut busy_write_handle = Some(fs::OpenOptions::new().write(true).open(&script).unwrap());
        let mut attempts = 0usize;
        let source = ServerInstallSource::GlobalBin(script);

        let mut child = retry_on_executable_file_busy(
            LAUNCHER_SPAWN_ETXTBSY_RETRIES,
            std::time::Duration::from_millis(10),
            |attempt| {
                attempts += 1;
                if attempt > 0 {
                    busy_write_handle.take();
                }
                spawn_server_from_source_with_access(&source, Some(&data_dir), None, None)
            },
        )
        .await
        .expect("spawn must retry and recover from transient ETXTBSY");

        assert_eq!(
            attempts, 2,
            "expected 1 ETXTBSY failure followed by 1 successful retry"
        );
        let status = child.wait().await.expect("wait for fake launcher");
        assert_eq!(status.code(), Some(1));

        let log = fs::read_to_string(data_dir.join("launcher.log"))
            .expect("launcher.log should be created in the data folder");
        assert!(
            log.contains("launcher diagnostic line"),
            "launcher.log did not capture stderr after ETXTBSY retry: {log:?}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn t73_x169_retry_on_executable_file_busy_caps_retries_and_skips_other_errors() {
        // Succeeds on the 4th attempt (after 3 ETXTBSY retries).
        let mut calls = 0usize;
        let ok = retry_on_executable_file_busy(
            LAUNCHER_SPAWN_ETXTBSY_RETRIES,
            std::time::Duration::ZERO,
            |attempt| {
                calls += 1;
                if attempt < LAUNCHER_SPAWN_ETXTBSY_RETRIES {
                    Err(ProtocolError::Io(std::io::Error::new(
                        std::io::ErrorKind::ExecutableFileBusy,
                        "Text file busy",
                    )))
                } else {
                    Ok(42usize)
                }
            },
        )
        .await
        .expect("should succeed on the 3rd retry (4th attempt)");
        assert_eq!(ok, 42);
        assert_eq!(calls, LAUNCHER_SPAWN_ETXTBSY_RETRIES + 1);

        // Stops after 3 retries when ETXTBSY persists.
        let mut busy_calls = 0usize;
        let err = retry_on_executable_file_busy(
            LAUNCHER_SPAWN_ETXTBSY_RETRIES,
            std::time::Duration::ZERO,
            |_| -> Result<(), ProtocolError> {
                busy_calls += 1;
                Err(ProtocolError::Io(std::io::Error::new(
                    std::io::ErrorKind::ExecutableFileBusy,
                    "Text file busy",
                )))
            },
        )
        .await
        .expect_err("persistent ETXTBSY must fail after exhausting retries");
        assert_eq!(busy_calls, LAUNCHER_SPAWN_ETXTBSY_RETRIES + 1);
        assert!(matches!(
            err,
            ProtocolError::Io(io_err) if io_err.kind() == std::io::ErrorKind::ExecutableFileBusy
        ));

        // Non-ETXTBSY errors are returned immediately without retrying.
        let mut other_calls = 0usize;
        let err = retry_on_executable_file_busy(
            LAUNCHER_SPAWN_ETXTBSY_RETRIES,
            std::time::Duration::ZERO,
            |_| -> Result<(), ProtocolError> {
                other_calls += 1;
                Err(ProtocolError::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "missing",
                )))
            },
        )
        .await
        .expect_err("non-ETXTBSY error must fail immediately");
        assert_eq!(other_calls, 1);
        assert!(matches!(
            err,
            ProtocolError::Io(io_err) if io_err.kind() == std::io::ErrorKind::NotFound
        ));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "X-169 stress test: runs spawn_writes_stderr_to_launcher_log 50 times"]
    async fn t73_x169_spawn_writes_stderr_to_launcher_log_50x() {
        let mut set = tokio::task::JoinSet::new();
        for _ in 0..50 {
            set.spawn(run_spawn_writes_stderr_to_launcher_log());
            if set.len() >= 8 {
                set.join_next()
                    .await
                    .expect("join set non-empty")
                    .expect("spawn_writes_stderr_to_launcher_log iteration panicked");
            }
        }
        while let Some(res) = set.join_next().await {
            res.expect("spawn_writes_stderr_to_launcher_log iteration panicked");
        }
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "X-169 stress test: runs locate_node_runtime_strict_priority_order 50 times"]
    fn t73_x169_locate_node_runtime_strict_priority_order_50x() {
        let mut handles = Vec::new();
        for _ in 0..50 {
            handles.push(std::thread::spawn(run_locate_node_runtime_strict_priority_order));
            if handles.len() >= 8 {
                handles
                    .remove(0)
                    .join()
                    .expect("locate_node_runtime_strict_priority_order iteration panicked");
            }
        }
        for handle in handles {
            handle
                .join()
                .expect("locate_node_runtime_strict_priority_order iteration panicked");
        }
    }

    #[test]
    fn t23_sec08_debug_redacts_local_discovery_token() {
        let secret = "t23-discovery-secret-token";
        let disc = LocalDiscovery {
            url: "http://127.0.0.1:8787".to_string(),
            token: secret.to_string(),
            pid: 1234,
            access_mode: Some("local".to_string()),
        };
        let dbg = format!("{disc:?}");
        assert!(
            !dbg.contains(secret),
            "LocalDiscovery Debug leaked token: {dbg}"
        );
        assert!(
            dbg.contains("***"),
            "LocalDiscovery Debug should print redacted marker: {dbg}"
        );
        assert!(
            dbg.contains("http://127.0.0.1:8787"),
            "LocalDiscovery Debug should preserve url: {dbg}"
        );
    }

    #[tokio::test]
    async fn t23_sec08_spawn_has_no_token_in_args_or_env() {
        // Extra CLI args passed to the spawned launcher must never include `--token`.
        let extra = server_launch_extra_args(
            Some(Path::new("/tmp/pp-t23-data")),
            Some(8787),
            Some("local"),
        );
        let extra_strs: Vec<String> = extra
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            !extra_strs.iter().any(|a| a.contains("--token")),
            "spawn extra args must not contain --token: {extra_strs:?}"
        );

        #[cfg(unix)]
        {
            const SECRET_TOKEN: &str = "t23-env-secret-owner-token";
            const SECRET_URL: &str = "http://127.0.0.1:19876";
            // Re-exec this single test in an isolated child process with PI_POCKET_TOKEN and
            // PI_POCKET_URL set in its OS environment (no unsafe process-global env mutation).
            if std::env::var_os("PPD_T23_SPAWN_CHILD").is_none() {
                let exe = std::env::current_exe().expect("current test executable");
                let out = std::process::Command::new(exe)
                    .args([
                        "--exact",
                        "discovery::tests::t23_sec08_spawn_has_no_token_in_args_or_env",
                        "--test-threads=1",
                        "--nocapture",
                    ])
                    .env("PPD_T23_SPAWN_CHILD", "1")
                    .env("PI_POCKET_TOKEN", SECRET_TOKEN)
                    .env("PI_POCKET_URL", SECRET_URL)
                    .output()
                    .expect("re-exec isolated test child");
                assert!(
                    out.status.success(),
                    "isolated spawn child failed (status={:?}):\nstdout:\n{}\nstderr:\n{}",
                    out.status,
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr),
                );
                return;
            }

            // 1. GlobalBin launcher script: verify argv and env passed to the spawned child.
            let dir = TempDir::new();
            let data_dir = dir.0.join("data");
            let script = dir.0.join("fake-launcher-t23.sh");
            write_executable_script(
                &script,
                "#!/bin/sh\nprintf 'ARGS=%s\\nTOKEN=%s\\nURL=%s\\n' \"$*\" \"${PI_POCKET_TOKEN-__UNSET__}\" \"${PI_POCKET_URL-__UNSET__}\" >&2\nexit 0\n",
            );
            let source = ServerInstallSource::GlobalBin(script);
            let mut child = retry_on_executable_file_busy(
                LAUNCHER_SPAWN_ETXTBSY_RETRIES,
                std::time::Duration::from_millis(10),
                |_| {
                    spawn_server_from_source_with_access(
                        &source,
                        Some(&data_dir),
                        Some(8787),
                        Some("local"),
                    )
                },
            )
            .await
            .expect("spawn fake global launcher");
            let status = child.wait().await.expect("wait for fake global launcher");
            assert!(status.success(), "fake global launcher exited {status:?}");

            let log = fs::read_to_string(data_dir.join("launcher.log"))
                .expect("launcher.log should exist");
            assert!(
                !log.contains("--token"),
                "spawned launcher args must not include --token: {log:?}"
            );
            assert!(
                !log.contains(SECRET_TOKEN),
                "spawned launcher received PI_POCKET_TOKEN: {log:?}"
            );
            assert!(
                !log.contains(SECRET_URL),
                "spawned launcher received PI_POCKET_URL: {log:?}"
            );
            assert!(
                log.contains("TOKEN=__UNSET__"),
                "PI_POCKET_TOKEN must be unset in spawned child: {log:?}"
            );
            assert!(
                log.contains("URL=__UNSET__"),
                "PI_POCKET_URL must be unset in spawned child: {log:?}"
            );

            // 2. DevCheckout (`node bin/pi-pocket.js --desktop ...`) if a Node runtime is present.
            if locate_node_runtime().is_some() {
                let dev_dir = dir.0.join("dev-repo");
                let dev_data = dir.0.join("dev-data");
                let entry = dev_dir.join("bin").join("pi-pocket.js");
                fs::create_dir_all(entry.parent().unwrap()).unwrap();
                fs::write(
                    &entry,
                    "process.stderr.write(JSON.stringify({ argv: process.argv.slice(2), token: process.env.PI_POCKET_TOKEN ?? null, url: process.env.PI_POCKET_URL ?? null }) + '\\n');\n",
                )
                .unwrap();

                let dev_source = ServerInstallSource::DevCheckout(entry);
                let mut dev_child = retry_on_executable_file_busy(
                    LAUNCHER_SPAWN_ETXTBSY_RETRIES,
                    std::time::Duration::from_millis(10),
                    |_| {
                        spawn_server_from_source_with_access(
                            &dev_source,
                            Some(&dev_data),
                            Some(8787),
                            Some("local"),
                        )
                    },
                )
                .await
                .expect("spawn fake dev checkout");
                let dev_status = dev_child.wait().await.expect("wait for fake dev checkout");
                assert!(dev_status.success(), "fake dev checkout exited {dev_status:?}");

                let dev_log = fs::read_to_string(dev_data.join("launcher.log"))
                    .expect("dev launcher.log should exist");
                let parsed: serde_json::Value =
                    serde_json::from_str(dev_log.trim()).expect("json from fake pi-pocket.js");
                let argv = parsed["argv"].as_array().expect("argv array");
                assert!(
                    !argv.iter().any(|v| {
                        v.as_str()
                            .is_some_and(|s| s.contains("--token") || s.contains(SECRET_TOKEN))
                    }),
                    "node pi-pocket.js argv must not include --token or secret: {argv:?}"
                );
                assert!(
                    parsed["token"].is_null(),
                    "node pi-pocket.js must not receive PI_POCKET_TOKEN: {parsed}"
                );
                assert!(
                    parsed["url"].is_null(),
                    "node pi-pocket.js must not receive PI_POCKET_URL: {parsed}"
                );
            }
        }
    }

    #[tokio::test]
    async fn t119_x264_node_download_over_cap_fails() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        assert_eq!(NODE_DOWNLOAD_CONNECT_TIMEOUT, Duration::from_secs(10));
        assert_eq!(NODE_DOWNLOAD_READ_TIMEOUT, Duration::from_secs(60));
        assert_eq!(MAX_NODE_ARCHIVE_BYTES, 200 * 1024 * 1024);

        async fn spawn_once(payload: Vec<u8>) -> (String, tokio::task::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let handle = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let _ = sock.write_all(&payload).await;
                let _ = sock.flush().await;
                drop(sock);
            });
            (format!("http://{addr}/node.tar.xz"), handle)
        }

        let dir = TempDir::new();
        let client = build_node_download_client(
            NODE_DOWNLOAD_CONNECT_TIMEOUT,
            NODE_DOWNLOAD_READ_TIMEOUT,
        )
        .expect("node download client");

        // 1. Declared Content-Length above the 200 MB cap fails before creating the archive file.
        let over_200mb = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\nDATA",
            MAX_NODE_ARCHIVE_BYTES + 1
        );
        let (url, server) = spawn_once(over_200mb.into_bytes()).await;
        let archive_path = dir.0.join("over-declared.tar.xz");
        let err = download_node_archive_with(&client, &url, &archive_path, MAX_NODE_ARCHIVE_BYTES)
            .await
            .expect_err("archive over 200 MB must fail");
        match &err {
            ProtocolError::TooLarge { limit } => assert_eq!(*limit, MAX_NODE_ARCHIVE_BYTES),
            other => panic!("expected TooLarge(200 MB), got {other:?}"),
        }
        assert!(
            err.to_string().contains("larger than 200 MB"),
            "got {err}"
        );
        assert!(
            !archive_path.exists(),
            "over-cap Content-Length must not leave an archive file"
        );
        let _ = server.await;

        // 2. Chunked stream with no Content-Length exceeding the cap fails while reading and
        //    removes the partial file.
        let mut chunked = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        for _ in 0..4 {
            chunked.extend_from_slice(b"200\r\n");
            chunked.extend(std::iter::repeat_n(b'n', 512));
            chunked.extend_from_slice(b"\r\n");
        }
        chunked.extend_from_slice(b"0\r\n\r\n");
        let (url, server) = spawn_once(chunked.clone()).await;
        let streamed_path = dir.0.join("over-streamed.tar.xz");
        let err = download_node_archive_with(&client, &url, &streamed_path, 1024)
            .await
            .expect_err("chunked archive over cap must fail");
        match err {
            ProtocolError::TooLarge { limit } => assert_eq!(limit, 1024),
            other => panic!("expected TooLarge(1024), got {other:?}"),
        }
        assert!(
            !streamed_path.exists(),
            "over-cap streamed download must remove partial archive"
        );
        let _ = server.await;

        // 3. Same 2048-byte chunked stream fits a 2048-byte cap and writes the full file.
        let (url, server) = spawn_once(chunked).await;
        let ok_path = dir.0.join("ok.tar.xz");
        let written = download_node_archive_with(&client, &url, &ok_path, 2048)
            .await
            .expect("2048-byte archive must fit 2048-byte cap");
        assert_eq!(written, 2048);
        assert_eq!(fs::read(&ok_path).unwrap(), vec![b'n'; 2048]);
        let _ = server.await;

        // 4. Read timeout aborts a stalled download and removes the partial file.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stall_server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let head = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 4096\r\nConnection: close\r\n\r\nPART";
            let _ = sock.write_all(head).await;
            let _ = sock.flush().await;
            // Hold the socket open without sending the rest so the client read_timeout fires.
            std::future::pending::<()>().await;
        });
        let short_client = build_node_download_client(
            NODE_DOWNLOAD_CONNECT_TIMEOUT,
            Duration::from_millis(100),
        )
        .expect("short-timeout client");
        let stalled_path = dir.0.join("stalled.tar.xz");
        let err = download_node_archive_with(
            &short_client,
            &format!("http://{addr}/node.tar.xz"),
            &stalled_path,
            MAX_NODE_ARCHIVE_BYTES,
        )
        .await
        .expect_err("stalled Node download must time out");
        stall_server.abort();
        assert!(
            matches!(err, ProtocolError::Http(ref req_err) if req_err.is_timeout()),
            "expected reqwest read timeout, got {err:?}"
        );
        assert!(
            !stalled_path.exists(),
            "timed-out Node download must remove partial archive"
        );
    }
}
