//! Server compatibility and process checks.
//!
//! The desktop app speaks the wire protocol of one Pi Pocket server release. This module holds the
//! one place that says which server versions the app supports ([`SUPPORTED_SERVER_RANGE`]), the
//! version it installs ([`TESTED_SERVER_VERSION`]), and the check that classifies the version a
//! running server reports. It also holds the cross-platform process liveness check.
//!
//! This file uses only `std`, so it compiles for every target without extra crates.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

// ── Server version ──────────────────────────────────────────────────────────────────────────────

/// The server release that this app was tested with. Managed installs and release bundles install
/// exactly this version (never `@latest`). `SERVER_VERSION` in the repository root is the one place
/// that names it: the scripts and the release workflow read the same file.
pub const TESTED_SERVER_VERSION: &str = include_str!("../../../SERVER_VERSION").trim_ascii();

/// The server versions this app accepts without a warning.
///
/// An exact pin is `"=0.36.1"`. The range covers each minor release that the app was checked
/// against (patch releases of the same minor keep the wire format).
/// Syntax: comparators (`=`, `>=`, `>`, `<=`, `<`, or a bare version for `=`) separated by commas
/// or spaces; all of them must match.
pub const SUPPORTED_SERVER_RANGE: &str = ">=0.36.1, <0.38.0";

/// The pre-releases this app accepts without a warning. A range has none of its own (npm's rule).
const SUPPORTED_BETA_RANGE: &str = ">=0.37.0-beta.1, <0.37.0";

/// The npm package name of the Pi Pocket server.
pub const SERVER_NPM_PACKAGE: &str = "pi-pocket";

/// The npm spec that installs the tested server release, for example `pi-pocket@0.37.0`.
pub fn server_install_spec() -> String {
    format!("{SERVER_NPM_PACKAGE}@{TESTED_SERVER_VERSION}")
}

/// The npm spec that updates the server to the newest release inside the supported range, for
/// example `pi-pocket@>=0.37.0 <0.38.0`. Pass it to npm as one argument.
///
/// It never goes below the tested version or `floors` (the installed version, and what the profile
/// needs). `None`: a floor is above the range, so no supported release is an update.
pub fn server_update_spec(floors: impl IntoIterator<Item = Version>) -> Option<String> {
    let tested: Version = TESTED_SERVER_VERSION.parse().ok()?;
    let floor = floors.into_iter().fold(tested, Version::max);
    let mut range = supported_range().clone();
    for part in &mut range.comparators {
        match part.op {
            Op::Ge if floor > part.version => part.version = floor.clone(),
            Op::Lt if floor >= part.version => return None,
            _ => {}
        }
    }
    Some(format!("{SERVER_NPM_PACKAGE}@{}", range.npm_range()))
}

/// Whether `version` is newer than the server release that this app installs.
pub fn is_newer_than_tested(version: &str) -> bool {
    let parse = |version: &str| version.parse::<Version>().ok();
    parse(version) > parse(TESTED_SERVER_VERSION)
}

/// The git tag of the tested server release in the Pi Pocket repository, for example `v0.37.0`.
pub fn server_git_tag() -> String {
    format!("v{TESTED_SERVER_VERSION}")
}

/// The parsed [`SUPPORTED_SERVER_RANGE`].
pub fn supported_range() -> &'static VersionRange {
    static RANGE: OnceLock<VersionRange> = OnceLock::new();
    RANGE.get_or_init(|| {
        SUPPORTED_SERVER_RANGE
            .parse()
            .expect("SUPPORTED_SERVER_RANGE must be a valid version range")
    })
}

/// The parsed [`SUPPORTED_BETA_RANGE`].
fn supported_betas() -> &'static VersionRange {
    static RANGE: OnceLock<VersionRange> = OnceLock::new();
    RANGE.get_or_init(|| {
        SUPPORTED_BETA_RANGE
            .parse()
            .expect("SUPPORTED_BETA_RANGE must be a valid version range")
    })
}

/// A short human label of the supported versions, for example `0.36.x` or `0.36.1`.
pub fn supported_label() -> String {
    supported_range().label()
}

/// Returns `true` when `version` (as a server reports it) is inside the supported range.
pub fn is_server_version_supported(version: &str) -> bool {
    matches!(
        check_server_version(Some(version)),
        ServerCompat::Supported { .. }
    )
}

/// Classifies the version that a server reports (`server.pocketVersion` of `GET /api/me`).
pub fn check_server_version(reported: Option<&str>) -> ServerCompat {
    match check_server_version_in(supported_range(), reported) {
        ServerCompat::Newer { version } if supported_betas().matches(&version) => {
            ServerCompat::Supported { version }
        }
        other => other,
    }
}

/// As [`check_server_version`], against any range.
pub fn check_server_version_in(range: &VersionRange, reported: Option<&str>) -> ServerCompat {
    let raw = reported.map(str::trim).filter(|s| !s.is_empty());
    let Some(raw) = raw else {
        return ServerCompat::Unknown { reported: None };
    };
    let Ok(version) = raw.parse::<Version>() else {
        return ServerCompat::Unknown {
            reported: Some(raw.to_string()),
        };
    };
    match range.classify(&version) {
        RangeFit::Inside => ServerCompat::Supported { version },
        RangeFit::Below => ServerCompat::Older { version },
        RangeFit::Above => ServerCompat::Newer { version },
    }
}

/// How a server version relates to the supported range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerCompat {
    /// Inside the supported range: no warning.
    Supported { version: Version },
    /// Newer than the range (or an untested pre-release above its lower bound).
    Newer { version: Version },
    /// Older than the range: routes that the app needs can be missing.
    Older { version: Version },
    /// The server reported no version, or one that does not parse.
    Unknown { reported: Option<String> },
}

impl ServerCompat {
    pub fn is_supported(&self) -> bool {
        matches!(self, Self::Supported { .. })
    }

    /// The parsed server version, when there is one.
    pub fn version(&self) -> Option<&Version> {
        match self {
            Self::Supported { version } | Self::Newer { version } | Self::Older { version } => {
                Some(version)
            }
            Self::Unknown { .. } => None,
        }
    }

    /// A persistent warning for the user, or `None` when the server is supported.
    pub fn warning(&self) -> Option<String> {
        let label = supported_label();
        match self {
            Self::Supported { .. } => None,
            Self::Newer { version } => Some(format!(
                "Pi Pocket server {version} is newer than this app supports ({label}). \
                 Some features may not work. Update Pi Pocket Desktop."
            )),
            Self::Older { version } => Some(format!(
                "Pi Pocket server {version} is older than this app supports ({label}). \
                 Some features may not work. Update the server."
            )),
            Self::Unknown {
                reported: Some(raw),
            } => Some(format!(
                "Pi Pocket server reports an unknown version \"{raw}\". \
                 This app supports {label}."
            )),
            Self::Unknown { reported: None } => Some(format!(
                "Pi Pocket server did not report its version. This app supports {label}."
            )),
        }
    }
}

/// A semantic version (`MAJOR.MINOR.PATCH[-PRE][+BUILD]`). Build metadata is dropped. Ordering
/// follows SemVer 2.0: a pre-release is lower than its release.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PreId>,
}

/// One dot-separated pre-release identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PreId {
    Numeric(u64),
    Alpha(String),
}

/// Why a version or range does not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionError(String);

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VersionError {}

impl Version {
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            pre: Vec::new(),
        }
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    fn core(&self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

fn parse_number(part: &str, what: &str, input: &str) -> Result<u64, VersionError> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(VersionError(format!(
            "invalid {what} in version \"{input}\""
        )));
    }
    if part.len() > 1 && part.starts_with('0') {
        return Err(VersionError(format!(
            "leading zero in {what} of version \"{input}\""
        )));
    }
    part.parse()
        .map_err(|_| VersionError(format!("{what} too large in version \"{input}\"")))
}

impl FromStr for Version {
    type Err = VersionError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let trimmed = input.trim();
        let s = trimmed.strip_prefix(['v', 'V']).unwrap_or(trimmed);
        let s = s.split_once('+').map_or(s, |(head, _build)| head);
        let (core, pre) = match s.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (s, None),
        };
        let mut parts = core.split('.');
        let major = parse_number(parts.next().unwrap_or(""), "major", input)?;
        let minor = parse_number(parts.next().unwrap_or(""), "minor", input)?;
        let patch = parse_number(parts.next().unwrap_or(""), "patch", input)?;
        if parts.next().is_some() {
            return Err(VersionError(format!(
                "too many parts in version \"{input}\""
            )));
        }
        let mut ids = Vec::new();
        if let Some(pre) = pre {
            for id in pre.split('.') {
                if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                    return Err(VersionError(format!(
                        "invalid pre-release \"{pre}\" in version \"{input}\""
                    )));
                }
                if id.bytes().all(|b| b.is_ascii_digit()) {
                    ids.push(PreId::Numeric(parse_number(id, "pre-release", input)?));
                } else {
                    ids.push(PreId::Alpha(id.to_string()));
                }
            }
        }
        Ok(Self {
            major,
            minor,
            patch,
            pre: ids,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (i, id) in self.pre.iter().enumerate() {
            f.write_str(if i == 0 { "-" } else { "." })?;
            match id {
                PreId::Numeric(n) => write!(f, "{n}")?,
                PreId::Alpha(s) => f.write_str(s)?,
            }
        }
        Ok(())
    }
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core().cmp(&other.core()).then_with(|| {
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            }
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A comparison operator of a range comparator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Self::Eq => "=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Lt => "<",
            Self::Le => "<=",
        }
    }
}

/// One `op version` part of a range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparator {
    pub op: Op,
    pub version: Version,
}

impl Comparator {
    fn matches(&self, v: &Version) -> bool {
        let ord = v.cmp(&self.version);
        match self.op {
            Op::Eq => ord == Ordering::Equal,
            Op::Gt => ord == Ordering::Greater,
            Op::Ge => ord != Ordering::Less,
            Op::Lt => ord == Ordering::Less,
            Op::Le => ord != Ordering::Greater,
        }
    }

    /// `true` when `v` fails this comparator because it is too low.
    fn is_too_low(&self, v: &Version) -> bool {
        matches!(self.op, Op::Eq | Op::Gt | Op::Ge) && !self.matches(v) && *v <= self.version
    }
}

/// Where a version falls relative to a range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeFit {
    Below,
    Inside,
    Above,
}

/// A set of comparators that must all match (an npm-style AND range).
///
/// A pre-release version matches only when a comparator names a pre-release of the same
/// `MAJOR.MINOR.PATCH` (the npm rule), so `0.37.0-beta.1` is not inside `>=0.36.1, <0.37.0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRange {
    pub comparators: Vec<Comparator>,
}

impl VersionRange {
    pub fn matches(&self, v: &Version) -> bool {
        self.comparators.iter().all(|c| c.matches(v))
            && (!v.is_prerelease()
                || self
                    .comparators
                    .iter()
                    .any(|c| c.version.is_prerelease() && c.version.core() == v.core()))
    }

    pub fn classify(&self, v: &Version) -> RangeFit {
        if self.matches(v) {
            RangeFit::Inside
        } else if self.comparators.iter().any(|c| c.is_too_low(v)) {
            RangeFit::Below
        } else {
            RangeFit::Above
        }
    }

    /// The range in npm syntax (comparators separated by one space).
    pub fn npm_range(&self) -> String {
        self.comparators
            .iter()
            .map(|c| match c.op {
                Op::Eq => c.version.to_string(),
                op => format!("{}{}", op.as_str(), c.version),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A short human label: `0.36.1` for an exact pin, `0.36.x` for a whole minor line,
    /// `0.36.1 to 0.37.x` for minor lines from a patch, else the npm range.
    pub fn label(&self) -> String {
        match self.comparators.as_slice() {
            [only] if only.op == Op::Eq => only.version.to_string(),
            [low, high]
                if low.op == Op::Ge
                    && high.op == Op::Lt
                    && !low.version.is_prerelease()
                    && low.version.minor < high.version.minor
                    && high.version == Version::new(low.version.major, high.version.minor, 0) =>
            {
                let line = format!("{}.{}.x", high.version.major, high.version.minor - 1);
                if low.version.patch == 0 && low.version.minor + 1 == high.version.minor {
                    line
                } else {
                    format!("{} to {line}", low.version)
                }
            }
            _ => self.npm_range(),
        }
    }
}

impl FromStr for VersionRange {
    type Err = VersionError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let mut comparators = Vec::new();
        let mut pending_op: Option<&str> = None;
        for token in input
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|t| !t.is_empty())
        {
            let token_owned;
            let token = match pending_op.take() {
                Some(op) => {
                    token_owned = format!("{op}{token}");
                    token_owned.as_str()
                }
                None => token,
            };
            let (op, rest) = if let Some(rest) = token.strip_prefix(">=") {
                (Op::Ge, rest)
            } else if let Some(rest) = token.strip_prefix("<=") {
                (Op::Le, rest)
            } else if let Some(rest) = token.strip_prefix('>') {
                (Op::Gt, rest)
            } else if let Some(rest) = token.strip_prefix('<') {
                (Op::Lt, rest)
            } else if let Some(rest) = token.strip_prefix('=') {
                (Op::Eq, rest)
            } else {
                (Op::Eq, token)
            };
            if rest.is_empty() {
                pending_op = Some(op.as_str());
                continue;
            }
            comparators.push(Comparator {
                op,
                version: rest.parse()?,
            });
        }
        if pending_op.is_some() {
            return Err(VersionError(format!(
                "range \"{input}\" ends with an operator"
            )));
        }
        if comparators.is_empty() {
            return Err(VersionError(format!("range \"{input}\" is empty")));
        }
        Ok(Self { comparators })
    }
}

impl fmt::Display for VersionRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.npm_range())
    }
}

// ── Process checks ──────────────────────────────────────────────────────────────────────────────

/// Checks whether a process with the given PID is alive.
///
/// - Unix (Linux, macOS, BSD): `kill(pid, 0)`. Success or `EPERM` (the process exists but belongs
///   to another user) means alive; `ESRCH` means gone. On Linux a zombie (`Z` in
///   `/proc/<pid>/stat`) counts as gone.
/// - Windows: `OpenProcess` + `GetExitCodeProcess == STILL_ACTIVE`; access denied means alive.
///
/// PID 0 and PIDs that do not fit the platform type are never alive (on Unix, `kill` with 0 or a
/// negative PID addresses a process group, never one process).
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    platform::is_pid_alive(pid)
}

#[cfg(unix)]
mod platform {
    use std::ffi::c_int;

    // `EPERM` is 1 on every Unix that Rust supports (Linux, macOS, the BSDs, illumos).
    const EPERM: c_int = 1;

    unsafe extern "C" {
        fn kill(pid: c_int, sig: c_int) -> c_int;
    }

    pub(super) fn is_pid_alive(pid: u32) -> bool {
        let Ok(raw) = c_int::try_from(pid) else {
            return false;
        };
        if raw <= 0 {
            return false;
        }
        // SAFETY: signal 0 performs only the existence and permission check; it sends nothing.
        let rc = unsafe { kill(raw, 0) };
        let exists = rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(EPERM);
        exists && !is_zombie(pid)
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn is_zombie(pid: u32) -> bool {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        // Format: `pid (comm) state ...`; `comm` can hold spaces and parentheses.
        stat.rsplit_once(')')
            .and_then(|(_, rest)| rest.trim_start().chars().next())
            == Some('Z')
    }

    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    fn is_zombie(_pid: u32) -> bool {
        false
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED: i32 = 5;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> Handle;
        fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> i32;
        fn CloseHandle(object: Handle) -> i32;
    }

    pub(super) fn is_pid_alive(pid: u32) -> bool {
        // SAFETY: plain Win32 calls; the handle is closed before return.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED);
            }
            let mut code: u32 = 0;
            let ok = GetExitCodeProcess(handle, &mut code) != 0;
            CloseHandle(handle);
            ok && code == STILL_ACTIVE
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    pub(super) fn is_pid_alive(_pid: u32) -> bool {
        // No process API: assume alive so the caller probes the URL instead.
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    fn r(s: &str) -> VersionRange {
        s.parse().unwrap()
    }

    #[test]
    fn version_parse_accepts_semver_forms() {
        assert_eq!(v("0.36.1"), Version::new(0, 36, 1));
        assert_eq!(v(" v0.36.1\n"), Version::new(0, 36, 1));
        assert_eq!(v("0.36.1+build.7"), Version::new(0, 36, 1));
        let beta = v("0.36.0-beta.3");
        assert_eq!(beta.core(), (0, 36, 0));
        assert_eq!(
            beta.pre,
            vec![PreId::Alpha("beta".into()), PreId::Numeric(3)]
        );
        assert_eq!(beta.to_string(), "0.36.0-beta.3");
        assert_eq!(v("1.2.3-x-y.0").to_string(), "1.2.3-x-y.0");
    }

    #[test]
    fn version_parse_rejects_bad_input() {
        for bad in [
            "",
            "0.36",
            "0.36.1.2",
            "a.b.c",
            "0.36.x",
            "00.36.1",
            "0.36.1-",
            "0.36.1-beta..1",
            "0.36.1-be ta",
            "-1.0.0",
            "0.36.01-beta",
        ] {
            assert!(bad.parse::<Version>().is_err(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn version_order_follows_semver() {
        let ordered = [
            "0.35.9",
            "0.36.0-beta.1",
            "0.36.0-beta.2",
            "0.36.0-beta.11",
            "0.36.0-rc.1",
            "0.36.0",
            "0.36.1",
            "0.36.10",
            "0.37.0-beta.1",
            "0.37.0",
            "1.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert!(v("1.0.0-alpha") < v("1.0.0-alpha.1"));
        assert!(v("1.0.0-1") < v("1.0.0-alpha"));
        assert_eq!(v("1.0.0+a").cmp(&v("1.0.0+b")), Ordering::Equal);
    }

    #[test]
    fn range_parse_forms() {
        let expected = vec![
            Comparator {
                op: Op::Ge,
                version: Version::new(0, 36, 1),
            },
            Comparator {
                op: Op::Lt,
                version: Version::new(0, 37, 0),
            },
        ];
        assert_eq!(r(">=0.36.1, <0.37.0").comparators, expected);
        assert_eq!(r(">=0.36.1 <0.37.0").comparators, expected);
        assert_eq!(r(">= 0.36.1 , < 0.37.0").comparators, expected);
        assert_eq!(r("0.36.1"), r("=0.36.1"));
        assert!("".parse::<VersionRange>().is_err());
        assert!(">=".parse::<VersionRange>().is_err());
        assert!(">=0.36".parse::<VersionRange>().is_err());
        assert!("~0.36.1".parse::<VersionRange>().is_err());
    }

    #[test]
    fn minor_range_classifies_in_below_above_and_prerelease() {
        let range = r(">=0.36.1, <0.37.0");
        let fit = |s: &str| range.classify(&v(s));
        // Inside.
        assert_eq!(fit("0.36.1"), RangeFit::Inside);
        assert_eq!(fit("0.36.2"), RangeFit::Inside);
        assert_eq!(fit("0.36.99"), RangeFit::Inside);
        // Below.
        assert_eq!(fit("0.36.0"), RangeFit::Below);
        assert_eq!(fit("0.35.9"), RangeFit::Below);
        assert_eq!(fit("0.1.0"), RangeFit::Below);
        // Above.
        assert_eq!(fit("0.37.0"), RangeFit::Above);
        assert_eq!(fit("1.0.0"), RangeFit::Above);
        // Pre-releases: never inside unless the range names one of the same core.
        assert_eq!(fit("0.36.1-beta.1"), RangeFit::Below);
        assert_eq!(fit("0.36.0-beta.3"), RangeFit::Below);
        assert_eq!(fit("0.36.2-beta.1"), RangeFit::Above);
        assert_eq!(fit("0.37.0-beta.1"), RangeFit::Above);
        let pre_range = r(">=0.37.0-beta.1, <0.38.0");
        assert!(pre_range.matches(&v("0.37.0-beta.2")));
        assert!(!pre_range.matches(&v("0.37.1-beta.1")));
        assert!(pre_range.matches(&v("0.37.1")));
    }

    #[test]
    fn exact_pin_classifies_in_below_above() {
        let range = r("=0.36.1");
        assert_eq!(range.classify(&v("0.36.1")), RangeFit::Inside);
        assert_eq!(range.classify(&v("0.36.0")), RangeFit::Below);
        assert_eq!(range.classify(&v("0.36.1-rc.1")), RangeFit::Below);
        assert_eq!(range.classify(&v("0.36.2")), RangeFit::Above);
        assert_eq!(range.label(), "0.36.1");
        assert_eq!(range.npm_range(), "0.36.1");
    }

    #[test]
    fn range_labels_and_npm_syntax() {
        assert_eq!(r(">=0.36.0, <0.37.0").label(), "0.36.x");
        assert_eq!(r(">=0.36.1, <0.37.0").label(), "0.36.1 to 0.36.x");
        assert_eq!(r(">=0.36.1, <0.38.0").label(), "0.36.1 to 0.37.x");
        assert_eq!(r(">=0.36.0, <0.38.0").label(), "0.36.0 to 0.37.x");
        assert_eq!(r(">=0.36.1, <1.0.0").label(), ">=0.36.1 <1.0.0");
        assert_eq!(r(">=0.36.1, <0.37.0").npm_range(), ">=0.36.1 <0.37.0");
    }

    #[test]
    fn supported_constants_are_consistent() {
        assert_eq!(v(TESTED_SERVER_VERSION).to_string(), TESTED_SERVER_VERSION);
        assert!(is_server_version_supported(TESTED_SERVER_VERSION));
        assert_eq!(
            server_install_spec(),
            format!("pi-pocket@{TESTED_SERVER_VERSION}")
        );
        assert_eq!(server_git_tag(), format!("v{TESTED_SERVER_VERSION}"));
        assert!(!server_install_spec().contains("latest"));
    }

    #[test]
    fn check_server_version_reports_each_case() {
        let range = r(">=0.36.1, <0.37.0");
        let check = |s: Option<&str>| check_server_version_in(&range, s);
        assert!(check(Some("0.36.1")).is_supported());
        assert_eq!(check(Some("0.36.1")).warning(), None);
        assert!(matches!(check(Some("0.37.0")), ServerCompat::Newer { .. }));
        assert!(matches!(check(Some("0.35.0")), ServerCompat::Older { .. }));
        assert_eq!(check(None), ServerCompat::Unknown { reported: None });
        assert_eq!(check(Some("  ")), ServerCompat::Unknown { reported: None });
        assert_eq!(
            check(Some("dev")),
            ServerCompat::Unknown {
                reported: Some("dev".into())
            }
        );
        assert_eq!(
            check(Some("0.37.2")).version(),
            Some(&Version::new(0, 37, 2))
        );

        let newer = check_server_version(Some("9.0.0")).warning().unwrap();
        assert!(
            newer.contains("9.0.0") && newer.contains("newer"),
            "{newer}"
        );
        assert!(newer.contains(&supported_label()), "{newer}");
        let older = check_server_version(Some("0.1.0")).warning().unwrap();
        assert!(
            older.contains("0.1.0") && older.contains("older"),
            "{older}"
        );
        assert!(check_server_version(None).warning().is_some());
    }

    #[test]
    fn server_pin_keeps_compatible_patch_releases() {
        let spec = |floor: &str| server_update_spec([floor.parse().unwrap()]);
        let tested = format!("pi-pocket@>={TESTED_SERVER_VERSION} <0.38.0");
        assert_eq!(server_update_spec([]), Some(tested.clone()));
        assert_eq!(spec("0.36.1"), Some(tested.clone()), "never below the tested version");
        assert_eq!(spec("0.37.0-beta.99"), Some(tested));
        assert_eq!(
            spec("0.37.99").as_deref(),
            Some("pi-pocket@>=0.37.99 <0.38.0"),
            "never downgrade a newer patch release"
        );
        assert_eq!(spec("0.38.0"), None);
        for version in ["0.36.1", "0.36.7", "0.36.99", "0.37.0-beta.2", "0.37.0", "0.37.4"] {
            let status = check_server_version(Some(version));
            assert_eq!(status.warning(), None, "{version}");
        }
        for version in ["0.36.0", "0.36.8-beta.1", "0.37.1-beta.1", "0.38.0-beta.1", "0.38.0"] {
            assert!(!is_server_version_supported(version), "{version}");
        }
    }

    #[test]
    fn scripts_read_the_tested_server_version() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for name in [
            "scripts/bundle.sh",
            "scripts/install.sh",
            ".github/workflows/release.yml",
        ] {
            let text = std::fs::read_to_string(root.join(name)).unwrap();
            assert!(
                text.contains("SERVER_VERSION\")") && !text.contains("pi-pocket@latest"),
                "{name} must install the version in SERVER_VERSION"
            );
        }
    }

    #[test]
    fn pid_alive_for_own_process() {
        assert!(is_pid_alive(std::process::id()));
    }

    #[test]
    fn pid_zero_and_out_of_range_are_dead() {
        assert!(!is_pid_alive(0));
        // Above `i32::MAX`: on Unix this must never become a negative process-group id.
        assert!(!is_pid_alive(u32::MAX));
        assert!(!is_pid_alive(u32::MAX - 1));
    }

    #[cfg(unix)]
    #[test]
    fn pid_of_exited_child_is_dead() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!is_pid_alive(pid));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pid_of_unreaped_child_is_dead() {
        let child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        // Wait until the child is a zombie (exited, not yet reaped).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !platform_is_zombie(pid) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!is_pid_alive(pid));
        drop(child);
    }

    #[cfg(target_os = "linux")]
    fn platform_is_zombie(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| {
                s.rsplit_once(')')
                    .map(|(_, rest)| rest.trim().starts_with('Z'))
            })
            .unwrap_or(false)
    }

    #[cfg(windows)]
    #[test]
    fn pid_of_exited_child_is_dead() {
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!is_pid_alive(pid));
    }
}
