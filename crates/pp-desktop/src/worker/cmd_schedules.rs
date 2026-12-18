#[cfg(test)]
use std::path::Path;
use std::sync::{Arc, OnceLock};

use pp_protocol::PocketClient;

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the `tools.memory_schedules` lane (`AddSchedule`, `UpdateSchedule`).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::AddSchedule {
            conv_id,
            mut schedule,
        } => {
            if schedule.zone.is_none() {
                schedule.zone = device_iana_zone();
            }
            match client.add_schedule(conv_id, &schedule).await {
                Ok(item) => {
                    emit(BackendEvent::ScheduleSaved { conv_id, item });
                    Ok(())
                }
                Err(err) => {
                    emit(BackendEvent::ScheduleSaveFailed {
                        conv_id,
                        error: super::user_facing_error(&err),
                    });
                    Err(err)
                }
            }
        }
        BackendCommand::UpdateSchedule {
            conv_id,
            schedule_id,
            change,
        } => match client.update_schedule(conv_id, &schedule_id, &change).await {
            Ok(item) => {
                emit(BackendEvent::ScheduleSaved { conv_id, item });
                Ok(())
            }
            Err(err) => {
                emit(BackendEvent::ScheduleSaveFailed {
                    conv_id,
                    error: super::user_facing_error(&err),
                });
                Err(err)
            }
        },
        other => unreachable!("cmd_schedules got a command of another area: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Device IANA time zone detection & pure-Rust TZif / local calendar math
// ---------------------------------------------------------------------------

/// Returns the device's IANA time zone name (e.g. `"America/Chicago"`, `"Europe/Berlin"`, `"UTC"`),
/// checking `TZ` first, then `iana_time_zone::get_timezone()`, and finally `/etc/localtime` and
/// `/etc/timezone` on Unix.
pub(crate) fn device_iana_zone() -> Option<String> {
    resolve_iana_zone_lazy(
        || std::env::var("TZ").ok(),
        || iana_time_zone::get_timezone().ok(),
        || {
            #[cfg(unix)]
            {
                std::fs::read_link("/etc/localtime")
                    .ok()
                    .or_else(|| std::fs::canonicalize("/etc/localtime").ok())
            }
            #[cfg(not(unix))]
            {
                None
            }
        },
        || {
            #[cfg(unix)]
            {
                std::fs::read_to_string("/etc/timezone").ok()
            }
            #[cfg(not(unix))]
            {
                None
            }
        },
    )
}

/// Pure, testable resolver for the device IANA zone from `TZ`, `/etc/localtime` target, and `/etc/timezone`.
#[cfg(test)]
pub(crate) fn detect_iana_zone(
    tz_env: Option<&str>,
    localtime_link: Option<&Path>,
    etc_timezone: Option<&str>,
) -> Option<String> {
    detect_iana_zone_with_system(tz_env, None, localtime_link, etc_timezone)
}

/// Pure, testable resolver for the device IANA zone in priority order:
/// `TZ`, system zone (`iana-time-zone`), `/etc/localtime` target, and `/etc/timezone`.
#[cfg(test)]
pub(crate) fn detect_iana_zone_with_system(
    tz_env: Option<&str>,
    system_zone: Option<&str>,
    localtime_link: Option<&Path>,
    etc_timezone: Option<&str>,
) -> Option<String> {
    resolve_iana_zone_lazy(
        || tz_env.map(str::to_owned),
        || system_zone.map(str::to_owned),
        || localtime_link.map(Path::to_path_buf),
        || etc_timezone.map(str::to_owned),
    )
}

fn resolve_iana_zone_lazy(
    tz_env: impl FnOnce() -> Option<String>,
    system_zone: impl FnOnce() -> Option<String>,
    localtime_link: impl FnOnce() -> Option<std::path::PathBuf>,
    etc_timezone: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if let Some(raw) = tz_env()
        && let Some(zone) = extract_iana_zone_from_str(&raw)
    {
        return Some(zone);
    }
    if let Some(raw) = system_zone()
        && let Some(zone) = extract_iana_zone_from_str(&raw)
    {
        return Some(zone);
    }
    if let Some(link) = localtime_link()
        && let Some(s) = link.to_str()
        && let Some(zone) = extract_zoneinfo_suffix(s)
    {
        return Some(zone);
    }
    if let Some(contents) = etc_timezone() {
        for line in contents.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with('#')
                && let Some(zone) = extract_iana_zone_from_str(trimmed)
            {
                return Some(zone);
            }
        }
    }
    None
}

fn extract_iana_zone_from_str(raw: &str) -> Option<String> {
    let trimmed = raw.trim().strip_prefix(':').unwrap_or(raw.trim()).trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(suffix) = extract_zoneinfo_suffix(trimmed) {
        return Some(suffix);
    }
    if is_valid_iana_zone(trimmed) {
        return Some(trimmed.to_string());
    }
    None
}

fn extract_zoneinfo_suffix(path: &str) -> Option<String> {
    let (_, after) = path.rsplit_once("zoneinfo/")?;
    // Some distros nest under `zoneinfo/posix/` or `zoneinfo/right/`.
    let cleaned = after
        .strip_prefix("posix/")
        .or_else(|| after.strip_prefix("right/"))
        .unwrap_or(after)
        .trim_end_matches('/');
    if is_valid_iana_zone(cleaned) {
        Some(cleaned.to_string())
    } else {
        None
    }
}

fn is_valid_iana_zone(s: &str) -> bool {
    if s.is_empty()
        || s.starts_with('/')
        || s.ends_with('/')
        || s.contains("..")
        || s.contains("//")
    {
        return false;
    }
    let valid_chars = s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'));
    if !valid_chars {
        return false;
    }
    // Accept standard `Area/Location` names plus top-level `UTC`/`GMT`.
    s.contains('/') || matches!(s, "UTC" | "GMT" | "Etc/UTC" | "Etc/GMT")
}

/// Local calendar date and wall-clock time (24h, `weekday`: 0 = Sun ..= 6 = Sat).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub weekday: u8,
}

#[derive(Debug, Clone, Copy)]
struct PosixRuleDate {
    month: u8,
    week: u8,
    weekday: u8,
    secs_of_day: i64,
}

#[derive(Debug, Clone, Copy)]
struct PosixTz {
    std_offset_secs: i64,
    dst: Option<(i64, PosixRuleDate, PosixRuleDate)>,
}

/// Parsed TZif / POSIX time-zone rules for converting UTC epoch timestamps to/from local wall time.
#[derive(Debug, Clone)]
pub(crate) struct TzData {
    transitions: Vec<i64>,
    type_indices: Vec<u8>,
    ut_offsets: Vec<i64>,
    is_dst: Vec<bool>,
    posix_footer: Option<PosixTz>,
}

impl TzData {
    /// Fixed UTC offset in seconds (e.g. `-6 * 3600` for UTC-6). Useful for fallback and tests.
    pub(crate) fn from_fixed_offset(offset_secs: i64) -> Self {
        Self {
            transitions: Vec::new(),
            type_indices: Vec::new(),
            ut_offsets: vec![offset_secs],
            is_dst: vec![false],
            posix_footer: None,
        }
    }

    fn from_posix(posix: PosixTz) -> Self {
        Self {
            transitions: Vec::new(),
            type_indices: Vec::new(),
            ut_offsets: vec![posix.std_offset_secs],
            is_dst: vec![false],
            posix_footer: Some(posix),
        }
    }

    /// Parses a TZif v1/v2/v3 file (such as `/etc/localtime` or `/usr/share/zoneinfo/...`).
    pub(crate) fn parse_tzif(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
            return None;
        }
        let version = bytes[4];
        let v1 = parse_tzif_header(&bytes[20..44])?;
        if matches!(version, b'2' | b'3') {
            let v1_body = v1
                .timecnt
                .checked_mul(4)?
                .checked_add(v1.timecnt)?
                .checked_add(v1.typecnt.checked_mul(6)?)?
                .checked_add(v1.charcnt)?
                .checked_add(v1.leapcnt.checked_mul(8)?)?
                .checked_add(v1.isstdcnt)?
                .checked_add(v1.isutcnt)?;
            let v2_start = 44usize.checked_add(v1_body)?;
            if bytes.len() < v2_start + 44 || &bytes[v2_start..v2_start + 4] != b"TZif" {
                return None;
            }
            let v2 = parse_tzif_header(&bytes[v2_start + 20..v2_start + 44])?;
            let mut pos = v2_start + 44;
            let mut transitions = Vec::with_capacity(v2.timecnt);
            for _ in 0..v2.timecnt {
                let slice = bytes.get(pos..pos + 8)?;
                transitions.push(i64::from_be_bytes(slice.try_into().ok()?));
                pos += 8;
            }
            let type_indices = bytes.get(pos..pos + v2.timecnt)?.to_vec();
            pos += v2.timecnt;

            let mut ut_offsets = Vec::with_capacity(v2.typecnt);
            let mut is_dst = Vec::with_capacity(v2.typecnt);
            for _ in 0..v2.typecnt {
                let off = i32::from_be_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?);
                let dst = *bytes.get(pos + 4)? != 0;
                ut_offsets.push(i64::from(off));
                is_dst.push(dst);
                pos += 6;
            }
            pos = pos
                .checked_add(v2.charcnt)?
                .checked_add(v2.leapcnt.checked_mul(12)?)?
                .checked_add(v2.isstdcnt)?
                .checked_add(v2.isutcnt)?;

            let posix_footer = bytes
                .get(pos..)
                .and_then(|tail| std::str::from_utf8(tail).ok())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .and_then(parse_posix_tz);

            if ut_offsets.is_empty() && posix_footer.is_none() {
                return None;
            }
            Some(Self {
                transitions,
                type_indices,
                ut_offsets,
                is_dst,
                posix_footer,
            })
        } else {
            let mut pos = 44usize;
            let mut transitions = Vec::with_capacity(v1.timecnt);
            for _ in 0..v1.timecnt {
                let slice = bytes.get(pos..pos + 4)?;
                transitions.push(i64::from(i32::from_be_bytes(slice.try_into().ok()?)));
                pos += 4;
            }
            let type_indices = bytes.get(pos..pos + v1.timecnt)?.to_vec();
            pos += v1.timecnt;
            let mut ut_offsets = Vec::with_capacity(v1.typecnt);
            let mut is_dst = Vec::with_capacity(v1.typecnt);
            for _ in 0..v1.typecnt {
                let off = i32::from_be_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?);
                let dst = *bytes.get(pos + 4)? != 0;
                ut_offsets.push(i64::from(off));
                is_dst.push(dst);
                pos += 6;
            }
            if ut_offsets.is_empty() {
                return None;
            }
            Some(Self {
                transitions,
                type_indices,
                ut_offsets,
                is_dst,
                posix_footer: None,
            })
        }
    }

    /// UTC offset in seconds at `unix_secs` (positive east of UTC, negative west of UTC).
    pub(crate) fn offset_secs(&self, unix_secs: i64) -> i64 {
        let idx = self.transitions.partition_point(|&t| t <= unix_secs);
        if idx >= self.transitions.len()
            && let Some(posix) = self.posix_footer
        {
            return posix.offset_secs(unix_secs);
        }
        if idx == 0 {
            if let Some(pos) = self.is_dst.iter().position(|&d| !d) {
                return self.ut_offsets[pos];
            }
            return self
                .ut_offsets
                .first()
                .copied()
                .unwrap_or(0);
        }
        let type_idx = self.type_indices.get(idx - 1).copied().unwrap_or(0) as usize;
        self.ut_offsets.get(type_idx).copied().unwrap_or(0)
    }
}

struct TzifHeader {
    isutcnt: usize,
    isstdcnt: usize,
    leapcnt: usize,
    timecnt: usize,
    typecnt: usize,
    charcnt: usize,
}

fn parse_tzif_header(hdr: &[u8]) -> Option<TzifHeader> {
    if hdr.len() < 24 {
        return None;
    }
    let read_u32 = |off: usize| -> Option<usize> {
        let v = u32::from_be_bytes(hdr.get(off..off + 4)?.try_into().ok()?);
        usize::try_from(v).ok()
    };
    Some(TzifHeader {
        isutcnt: read_u32(0)?,
        isstdcnt: read_u32(4)?,
        leapcnt: read_u32(8)?,
        timecnt: read_u32(12)?,
        typecnt: read_u32(16)?,
        charcnt: read_u32(20)?,
    })
}

fn parse_posix_tz(spec: &str) -> Option<PosixTz> {
    let mut rest = spec.trim();
    rest = skip_posix_abbr(rest)?;
    let (std_west_secs, after_std) = parse_posix_offset(rest)?;
    let std_offset_secs = -std_west_secs;
    if after_std.is_empty() {
        return Some(PosixTz {
            std_offset_secs,
            dst: None,
        });
    }
    let after_dst_abbr = skip_posix_abbr(after_std)?;
    let (dst_offset_secs, after_dst_off) = if after_dst_abbr.starts_with(',') {
        (std_offset_secs + 3600, after_dst_abbr)
    } else if let Some((dst_west, rem)) = parse_posix_offset(after_dst_abbr) {
        (-dst_west, rem)
    } else {
        (std_offset_secs + 3600, after_dst_abbr)
    };
    let rules = after_dst_off.strip_prefix(',')?;
    let (start_s, end_s) = rules.split_once(',')?;
    let start = parse_posix_rule_date(start_s)?;
    let end = parse_posix_rule_date(end_s)?;
    Some(PosixTz {
        std_offset_secs,
        dst: Some((dst_offset_secs, start, end)),
    })
}

fn skip_posix_abbr(s: &str) -> Option<&str> {
    if let Some(after_lt) = s.strip_prefix('<') {
        let (_, rest) = after_lt.split_once('>')?;
        Some(rest)
    } else {
        let len = s.bytes().take_while(|b| b.is_ascii_alphabetic()).count();
        if len == 0 { None } else { Some(&s[len..]) }
    }
}

fn parse_posix_offset(s: &str) -> Option<(i64, &str)> {
    let mut rest = s;
    let sign = if let Some(r) = rest.strip_prefix('-') {
        rest = r;
        -1i64
    } else if let Some(r) = rest.strip_prefix('+') {
        rest = r;
        1i64
    } else {
        1i64
    };
    let (h, mut rest) = take_digits(rest)?;
    let mut secs = h * 3600;
    if let Some(r) = rest.strip_prefix(':') {
        let (m, r2) = take_digits(r)?;
        secs += m * 60;
        rest = r2;
        if let Some(r3) = rest.strip_prefix(':') {
            let (sec, r4) = take_digits(r3)?;
            secs += sec;
            rest = r4;
        }
    }
    Some((sign * secs, rest))
}

fn take_digits(s: &str) -> Option<(i64, &str)> {
    let len = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if len == 0 {
        return None;
    }
    let val = s[..len].parse::<i64>().ok()?;
    Some((val, &s[len..]))
}

fn parse_posix_rule_date(s: &str) -> Option<PosixRuleDate> {
    let (date_part, time_part) = match s.split_once('/') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let rest = date_part.strip_prefix('M')?;
    let mut parts = rest.split('.');
    let month: u8 = parts.next()?.parse().ok()?;
    let week: u8 = parts.next()?.parse().ok()?;
    let weekday: u8 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=5).contains(&week) || weekday > 6 {
        return None;
    }
    let secs_of_day = match time_part {
        Some(t) => parse_posix_offset(t)?.0,
        None => 2 * 3600,
    };
    Some(PosixRuleDate {
        month,
        week,
        weekday,
        secs_of_day,
    })
}

impl PosixTz {
    fn offset_secs(&self, unix_secs: i64) -> i64 {
        let Some((dst_off, start_rule, end_rule)) = self.dst else {
            return self.std_offset_secs;
        };
        let approx_days = (unix_secs + self.std_offset_secs).div_euclid(86_400);
        let (year, _, _) = civil_from_days(approx_days);
        let start_utc = rule_to_unix_secs(year, start_rule, self.std_offset_secs);
        let end_utc = rule_to_unix_secs(year, end_rule, dst_off);
        let in_dst = if start_utc <= end_utc {
            unix_secs >= start_utc && unix_secs < end_utc
        } else {
            // Southern hemisphere: DST wraps across Jan 1.
            unix_secs >= start_utc || unix_secs < end_utc
        };
        if in_dst { dst_off } else { self.std_offset_secs }
    }
}

fn rule_to_unix_secs(year: i32, rule: PosixRuleDate, active_offset_secs: i64) -> i64 {
    let first_days = days_from_civil(year, rule.month, 1);
    let first_wday = weekday_from_days(first_days);
    let delta = (i64::from(rule.weekday) - i64::from(first_wday)).rem_euclid(7);
    let mut day = 1 + delta + i64::from(rule.week - 1) * 7;
    let max_day = i64::from(days_in_month(year, rule.month));
    while day > max_day {
        day -= 7;
    }
    let local_secs = days_from_civil(year, rule.month, day as u8) * 86_400 + rule.secs_of_day;
    local_secs - active_offset_secs
}

/// Cached local system timezone loaded once on demand (never in `init` or non-schedule scenes).
pub(crate) fn local_tz() -> &'static TzData {
    static LOCAL: OnceLock<TzData> = OnceLock::new();
    LOCAL.get_or_init(load_local_tz_uncached)
}

fn read_zoneinfo_file(zone: &str) -> Option<Vec<u8>> {
    const DIRS: &[&str] = &[
        "/usr/share/zoneinfo",
        "/var/db/timezone/zoneinfo",
        "/etc/zoneinfo",
    ];
    for dir in DIRS {
        if let Ok(bytes) = std::fs::read(format!("{dir}/{zone}")) {
            return Some(bytes);
        }
    }
    None
}

#[cfg(any(windows, test))]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(any(windows, test))]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct WinTimeZoneInformation {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: WinSystemTime,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: WinSystemTime,
    daylight_bias: i32,
}

#[cfg(any(windows, test))]
const WIN_TIME_ZONE_ID_STANDARD: u32 = 1;
#[cfg(any(windows, test))]
const WIN_TIME_ZONE_ID_DAYLIGHT: u32 = 2;
#[cfg(any(windows, test))]
const WIN_TIME_ZONE_ID_INVALID: u32 = u32::MAX;

#[cfg(any(windows, test))]
fn win_system_time_to_rule(st: WinSystemTime) -> Option<PosixRuleDate> {
    if st.year != 0
        || !(1..=12).contains(&st.month)
        || !(1..=5).contains(&st.day)
        || st.day_of_week > 6
        || st.hour > 23
        || st.minute > 59
        || st.second > 59
    {
        return None;
    }
    let secs_of_day =
        i64::from(st.hour) * 3600 + i64::from(st.minute) * 60 + i64::from(st.second);
    Some(PosixRuleDate {
        month: st.month as u8,
        week: st.day as u8,
        weekday: st.day_of_week as u8,
        secs_of_day,
    })
}

#[cfg(any(windows, test))]
fn tz_data_from_windows_tzi(tz_id: u32, tzi: &WinTimeZoneInformation) -> Option<TzData> {
    if tz_id == WIN_TIME_ZONE_ID_INVALID {
        return None;
    }
    let base_offset_secs = -i64::from(tzi.bias) * 60;
    let std_offset_secs = -(i64::from(tzi.bias) + i64::from(tzi.standard_bias)) * 60;
    let dst_offset_secs = -(i64::from(tzi.bias) + i64::from(tzi.daylight_bias)) * 60;

    if tzi.standard_date.month != 0
        && tzi.daylight_date.month != 0
        && let (Some(start_rule), Some(end_rule)) = (
            win_system_time_to_rule(tzi.daylight_date),
            win_system_time_to_rule(tzi.standard_date),
        )
    {
        return Some(TzData::from_posix(PosixTz {
            std_offset_secs,
            dst: Some((dst_offset_secs, start_rule, end_rule)),
        }));
    }

    let offset_secs = match tz_id {
        WIN_TIME_ZONE_ID_DAYLIGHT => dst_offset_secs,
        WIN_TIME_ZONE_ID_STANDARD => std_offset_secs,
        _ => base_offset_secs,
    };
    Some(TzData::from_fixed_offset(offset_secs))
}

#[cfg(windows)]
fn windows_local_tz() -> Option<TzData> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(lp_time_zone_information: *mut WinTimeZoneInformation) -> u32;
    }
    let mut tzi = WinTimeZoneInformation::default();
    // SAFETY: `GetTimeZoneInformation` writes into `tzi`, whose `#[repr(C)]` layout matches
    // Win32 `TIME_ZONE_INFORMATION`.
    let tz_id = unsafe { GetTimeZoneInformation(&mut tzi) };
    tz_data_from_windows_tzi(tz_id, &tzi)
}

fn resolve_local_tz(
    tz_env: impl FnOnce() -> Option<String>,
    system_zone: impl FnOnce() -> Option<String>,
    mut read_file: impl FnMut(&str) -> Option<Vec<u8>>,
    mut read_zoneinfo: impl FnMut(&str) -> Option<Vec<u8>>,
    read_localtime: impl FnOnce() -> Option<Vec<u8>>,
    platform_fallback: impl FnOnce() -> Option<TzData>,
) -> TzData {
    if let Some(tz_env) = tz_env() {
        let trimmed = tz_env.trim();
        let stripped = trimmed.strip_prefix(':').unwrap_or(trimmed).trim();
        if matches!(stripped, "UTC" | "GMT" | "Etc/UTC" | "Etc/GMT") {
            return TzData::from_fixed_offset(0);
        }
        if stripped.starts_with('/')
            && let Some(bytes) = read_file(stripped)
            && let Some(tz) = TzData::parse_tzif(&bytes)
        {
            return tz;
        }
        if is_valid_iana_zone(stripped)
            && let Some(bytes) = read_zoneinfo(stripped)
            && let Some(tz) = TzData::parse_tzif(&bytes)
        {
            return tz;
        }
        if let Some(posix) = parse_posix_tz(stripped) {
            return TzData::from_posix(posix);
        }
    }

    if let Some(sys_raw) = system_zone()
        && let Some(zone) = extract_iana_zone_from_str(&sys_raw)
    {
        if matches!(zone.as_str(), "UTC" | "GMT" | "Etc/UTC" | "Etc/GMT") {
            return TzData::from_fixed_offset(0);
        }
        if let Some(bytes) = read_zoneinfo(&zone)
            && let Some(tz) = TzData::parse_tzif(&bytes)
        {
            return tz;
        }
    }

    if let Some(bytes) = read_localtime()
        && let Some(tz) = TzData::parse_tzif(&bytes)
    {
        return tz;
    }

    if let Some(tz) = platform_fallback() {
        return tz;
    }

    TzData::from_fixed_offset(0)
}

fn load_local_tz_uncached() -> TzData {
    resolve_local_tz(
        || std::env::var("TZ").ok(),
        || iana_time_zone::get_timezone().ok(),
        |path| std::fs::read(path).ok(),
        read_zoneinfo_file,
        || {
            #[cfg(unix)]
            {
                std::fs::read("/etc/localtime").ok()
            }
            #[cfg(not(unix))]
            {
                None
            }
        },
        || {
            #[cfg(windows)]
            {
                windows_local_tz()
            }
            #[cfg(not(windows))]
            {
                None
            }
        },
    )
}

/// Howard Hinnant's civil date to days since 1970-01-01 (exact for Gregorian calendar).
pub(crate) fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Howard Hinnant's days since 1970-01-01 to civil `(year, month, day)`.
pub(crate) fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year as i32, m as u8, d as u8)
}

/// Weekday for days since 1970-01-01: `0 = Sun, 1 = Mon, …, 6 = Sat`.
pub(crate) fn weekday_from_days(days: i64) -> u8 {
    // 1970-01-01 was Thursday (4).
    (days + 4).rem_euclid(7) as u8
}

pub(crate) fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub(crate) fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Converts a Unix epoch timestamp in ms to local wall-clock date/time in `tz`.
pub(crate) fn local_datetime(unix_ms: u64, tz: &TzData) -> LocalDateTime {
    let unix_secs = (unix_ms / 1000) as i64;
    let local_secs = unix_secs + tz.offset_secs(unix_secs);
    let days = local_secs.div_euclid(86_400);
    let rem = local_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    LocalDateTime {
        year,
        month,
        day,
        hour: (rem / 3600) as u8,
        minute: ((rem % 3600) / 60) as u8,
        weekday: weekday_from_days(days),
    }
}

/// Converts a local wall-clock date and time in `tz` to Unix epoch milliseconds,
/// reading the offset twice to handle DST transitions (matches web `zoned`).
pub(crate) fn zoned_to_unix_ms(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    tz: &TzData,
) -> Option<u64> {
    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
    {
        return None;
    }
    let target =
        days_from_civil(year, month, day) * 86_400 + i64::from(hour) * 3600 + i64::from(minute) * 60;
    let at = target - tz.offset_secs(target);
    let utc_secs = target - tz.offset_secs(at);
    u64::try_from(utc_secs).ok().map(|s| s * 1000)
}

pub(crate) fn parse_date_ymd(s: &str) -> Option<(i32, u8, u8)> {
    let trimmed = s.trim();
    let mut parts = trimmed.split('-');
    let y_s = parts.next()?;
    let m_s = parts.next()?;
    let d_s = parts.next()?;
    if parts.next().is_some() || y_s.len() != 4 || m_s.len() != 2 || d_s.len() != 2 {
        return None;
    }
    let year: i32 = y_s.parse().ok()?;
    let month: u8 = m_s.parse().ok()?;
    let day: u8 = d_s.parse().ok()?;
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

pub(crate) fn parse_time_hm(s: &str) -> Option<(u8, u8)> {
    let trimmed = s.trim();
    let (h_s, m_s) = trimmed.split_once(':')?;
    if h_s.len() != 2 || m_s.len() != 2 {
        return None;
    }
    let hour: u8 = h_s.parse().ok()?;
    let minute: u8 = m_s.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}

pub(crate) fn format_date_ymd(dt: LocalDateTime) -> String {
    format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day)
}

pub(crate) fn format_time_hm(dt: LocalDateTime) -> String {
    format!("{:02}:{:02}", dt.hour, dt.minute)
}

const SHORT_WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Formats a schedule's next run timestamp in local time:
/// `"next: today 14:00"`, `"next: tomorrow 09:00"`, `"next: Mon 09:00"`, `"next: Dec 20 09:00"`.
pub(crate) fn format_next_run(next_ms: u64, now_ms: u64, tz: &TzData) -> String {
    let at = local_datetime(next_ms, tz);
    let now = local_datetime(now_ms, tz);
    let at_days = days_from_civil(at.year, at.month, at.day);
    let now_days = days_from_civil(now.year, now.month, now.day);
    let diff = at_days - now_days;
    let time = format_time_hm(at);

    if diff == 0 {
        format!("next: today {time}")
    } else if diff == 1 {
        format!("next: tomorrow {time}")
    } else if (2..=6).contains(&diff) {
        let wd = SHORT_WEEKDAYS[at.weekday as usize];
        format!("next: {wd} {time}")
    } else {
        let mon = SHORT_MONTHS[(at.month.saturating_sub(1) as usize).min(11)];
        if at.year != now.year {
            format!("next: {mon} {}, {} {time}", at.day, at.year)
        } else {
            format!("next: {mon} {} {time}", at.day)
        }
    }
}

/// Formats a compact countdown label to `next_ms` (`"due now"`, `"in 12m"`, `"in 2h 15m"`, `"in 1d 3h"`).
pub(crate) fn format_countdown(next_ms: u64, now_ms: u64) -> String {
    if next_ms <= now_ms {
        return "due now".to_string();
    }
    let secs = (next_ms - now_ms) / 1000;
    if secs < 60 {
        return "in <1m".to_string();
    }
    if secs < 3600 {
        return format!("in {}m", secs / 60);
    }
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        if hours > 0 {
            format!("in {days}d {hours}h")
        } else {
            format!("in {days}d")
        }
    } else if mins > 0 {
        format!("in {hours}h {mins}m")
    } else {
        format!("in {hours}h")
    }
}

/// Preview of the next occurrence after `now_ms` of a clock time `hour:minute` on any enabled day (`days[0..=6]`).
pub(crate) fn next_clock_ms(
    hour: u8,
    minute: u8,
    days: &[bool; 7],
    now_ms: u64,
    tz: &TzData,
) -> Option<u64> {
    if !days.iter().any(|&on| on) {
        return None;
    }
    let now_dt = local_datetime(now_ms, tz);
    let base_days = days_from_civil(now_dt.year, now_dt.month, now_dt.day);
    for ahead in 0..=8i64 {
        let (y, m, d) = civil_from_days(base_days + ahead);
        if let Some(moment) = zoned_to_unix_ms(y, m, d, hour, minute, tz)
            && moment > now_ms
            && days[local_datetime(moment, tz).weekday as usize]
        {
            return Some(moment);
        }
    }
    None
}

/// Preview of the next occurrence after `now_ms` of a repeat every `minutes` inside a daily window (`from..to`) on `days`.
pub(crate) fn next_in_window_ms(
    minutes: u32,
    from: (u8, u8),
    to: (u8, u8),
    days: &[bool; 7],
    now_ms: u64,
    tz: &TzData,
) -> Option<u64> {
    if minutes == 0 || from == to || !days.iter().any(|&on| on) {
        return None;
    }
    let step = u64::from(minutes) * 60_000;
    let now_dt = local_datetime(now_ms, tz);
    let base_days = days_from_civil(now_dt.year, now_dt.month, now_dt.day);
    let wraps_midnight = to <= from;
    let mut best: Option<u64> = None;

    for ahead in -1..=8i64 {
        let d_idx = base_days + ahead;
        let wd = weekday_from_days(d_idx);
        if !days[wd as usize] {
            continue;
        }
        let (sy, sm, sd) = civil_from_days(d_idx);
        let Some(start) = zoned_to_unix_ms(sy, sm, sd, from.0, from.1, tz) else {
            continue;
        };
        if best.is_some_and(|b| start >= b) {
            break;
        }
        let end_d_idx = d_idx + i64::from(wraps_midnight);
        let (ey, em, ed) = civil_from_days(end_d_idx);
        let Some(end) = zoned_to_unix_ms(ey, em, ed, to.0, to.1, tz) else {
            continue;
        };
        let run = if start > now_ms {
            start
        } else {
            start + ((now_ms - start) / step + 1) * step
        };
        if run < end && best.is_none_or(|b| run < b) {
            best = Some(run);
        }
    }
    best
}

#[cfg(test)]
mod b227b_worker_tests {
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use pp_protocol::types::{NewSchedule, RepeatWindow, ScheduleChange, ScheduleRepeat};
    use pp_protocol::{PocketClient, ServerEvent};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::worker::dispatch::execute_command;

    async fn spawn_capture_server(
        status_line: &'static str,
        response_body: String,
    ) -> (
        String,
        Arc<Mutex<Vec<(String, String, Value)>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback server");
        let addr = listener.local_addr().unwrap();
        let captured: Arc<Mutex<Vec<(String, String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_task = captured.clone();

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let captured_conn = captured_task.clone();
                let body_resp = response_body.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end;
                    loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_len: usize = headers_str
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    while buf.len() < header_end + content_len {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let first = headers_str.lines().next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let req_body: Value =
                        serde_json::from_slice(&buf[header_end..header_end + content_len])
                            .unwrap_or(Value::Null);
                    captured_conn.lock().unwrap().push((method, path, req_body));

                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body_resp.len(),
                        body_resp
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), captured, handle)
    }

    #[test]
    fn b227b_p177_device_zone_detection_tz_symlink_and_etc_timezone() {
        assert_eq!(
            detect_iana_zone(Some("Europe/Berlin"), None, None).as_deref(),
            Some("Europe/Berlin")
        );
        assert_eq!(
            detect_iana_zone(Some(":America/New_York"), None, None).as_deref(),
            Some("America/New_York")
        );
        assert_eq!(
            detect_iana_zone(
                None,
                Some(Path::new("/usr/share/zoneinfo/America/Chicago")),
                None
            )
            .as_deref(),
            Some("America/Chicago")
        );
        assert_eq!(
            detect_iana_zone(
                None,
                Some(Path::new("../usr/share/zoneinfo/posix/Asia/Tokyo")),
                None
            )
            .as_deref(),
            Some("Asia/Tokyo")
        );
        assert_eq!(
            detect_iana_zone(None, None, Some("Pacific/Auckland\n")).as_deref(),
            Some("Pacific/Auckland")
        );
        // POSIX TZ strings without an IANA name fall through to /etc/localtime.
        assert_eq!(
            detect_iana_zone(
                Some("CST6CDT,M3.2.0,M11.1.0"),
                Some(Path::new("/usr/share/zoneinfo/America/Chicago")),
                None
            )
            .as_deref(),
            Some("America/Chicago")
        );
    }

    #[test]
    fn b227b_p176_format_next_run_local_time_today_tomorrow_week_and_later() {
        // UTC-6 fixed offset (like CST).
        let tz = TzData::from_fixed_offset(-6 * 3600);
        // 2026-12-17 10:00 local = 2026-12-17 16:00 UTC (Thursday).
        let now = zoned_to_unix_ms(2026, 12, 17, 10, 0, &tz).expect("now");
        let same_day = zoned_to_unix_ms(2026, 12, 17, 14, 0, &tz).expect("same_day");
        let tomorrow = zoned_to_unix_ms(2026, 12, 18, 9, 30, &tz).expect("tomorrow");
        let next_mon = zoned_to_unix_ms(2026, 12, 21, 8, 15, &tz).expect("next_mon");
        let later_same_yr = zoned_to_unix_ms(2026, 12, 28, 16, 45, &tz).expect("later");
        let next_yr = zoned_to_unix_ms(2027, 1, 5, 9, 0, &tz).expect("next_yr");

        assert_eq!(format_next_run(same_day, now, &tz), "next: today 14:00");
        assert_eq!(format_next_run(tomorrow, now, &tz), "next: tomorrow 09:30");
        assert_eq!(format_next_run(next_mon, now, &tz), "next: Mon 08:15");
        assert_eq!(
            format_next_run(later_same_yr, now, &tz),
            "next: Dec 28 16:45"
        );
        assert_eq!(format_next_run(next_yr, now, &tz), "next: Jan 5, 2027 09:00");
    }

    #[test]
    fn b227b_p177_tzif_roundtrip_and_posix_dst() {
        let posix = parse_posix_tz("CST6CDT,M3.2.0,M11.1.0").expect("posix CST6CDT");
        let tz = TzData {
            transitions: Vec::new(),
            type_indices: Vec::new(),
            ut_offsets: vec![posix.std_offset_secs],
            is_dst: vec![false],
            posix_footer: Some(posix),
        };
        // Winter (Jan 15 2026 12:00 CST = 18:00 UTC).
        let winter = zoned_to_unix_ms(2026, 1, 15, 12, 0, &tz).unwrap();
        assert_eq!(local_datetime(winter, &TzData::from_fixed_offset(0)).hour, 18);
        let winter_local = local_datetime(winter, &tz);
        assert_eq!((winter_local.year, winter_local.month, winter_local.day, winter_local.hour), (2026, 1, 15, 12));

        // Summer (Jul 15 2026 12:00 CDT = 17:00 UTC).
        let summer = zoned_to_unix_ms(2026, 7, 15, 12, 0, &tz).unwrap();
        assert_eq!(local_datetime(summer, &TzData::from_fixed_offset(0)).hour, 17);
        let summer_local = local_datetime(summer, &tz);
        assert_eq!((summer_local.year, summer_local.month, summer_local.day, summer_local.hour), (2026, 7, 15, 12));

        // If /etc/localtime is present on Unix, TZif v2/v3 parsing must succeed and round-trip.
        #[cfg(unix)]
        if let Ok(bytes) = std::fs::read("/etc/localtime") {
            let sys_tz = TzData::parse_tzif(&bytes).expect("parse /etc/localtime TZif");
            let ts = zoned_to_unix_ms(2026, 12, 17, 14, 30, &sys_tz).expect("zoned");
            let back = local_datetime(ts, &sys_tz);
            assert_eq!(
                (back.year, back.month, back.day, back.hour, back.minute),
                (2026, 12, 17, 14, 30)
            );
        }
    }

    #[tokio::test]
    async fn b227b_p177_worker_quick_add_sends_zone_in_post_body() {
        let resp = json!({
            "id": "s1",
            "version": "1",
            "text": "check the deploy",
            "next": 1_800_000_000_000_u64,
            "zone": "America/Chicago",
            "runs": 0
        })
        .to_string();
        let (base_url, captured, server_task) = spawn_capture_server("200 OK", resp).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };

        let cmd = BackendCommand::AddSchedule {
            conv_id: 42,
            schedule: NewSchedule {
                when: Some("in 2h check the deploy".into()),
                zone: Some("America/Chicago".into()),
                compact_before: Some(true),
                ..NewSchedule::default()
            },
        };
        assert!(!cmd.is_passive());

        execute_command(
            client,
            Some("conn-1".into()),
            1,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;

        let calls = captured.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "POST");
        assert_eq!(
            calls[0].1.split('/').collect::<Vec<_>>(),
            ["", "api", "c", "42", "schedules"]
        );
        assert_eq!(calls[0].2["when"], "in 2h check the deploy");
        assert_eq!(calls[0].2["zone"], "America/Chicago");
        assert_eq!(calls[0].2["compactBefore"], true);

        let evs = events.lock().unwrap().clone();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::ScheduleSaved { conv_id: 42, item } if item.id == "s1"
        )));

        server_task.abort();
    }

    #[tokio::test]
    async fn b227b_p179_worker_edit_sends_put_with_changed_fields() {
        let resp = json!({
            "id": "s1",
            "version": "4",
            "text": "updated check",
            "next": 1_800_000_600_000_u64,
            "repeat": "every 30 minutes, 09:00 to 17:00 on weekdays",
            "every": {"minutes": 30, "window": {"from": "09:00", "to": "17:00", "days": [1, 2, 3, 4, 5]}},
            "zone": "Europe/Berlin",
            "runs": 2,
            "compactBefore": true
        })
        .to_string();
        let (base_url, captured, server_task) = spawn_capture_server("200 OK", resp).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };

        let change = ScheduleChange {
            text: "updated check".into(),
            next: None,
            every: Some(ScheduleRepeat::Every {
                minutes: 30,
                window: Some(RepeatWindow {
                    from: "09:00".into(),
                    to: "17:00".into(),
                    days: Some(vec![1, 2, 3, 4, 5]),
                }),
            }),
            zone: Some("Europe/Berlin".into()),
            version: Some("3".into()),
            compact_before: Some(true),
        };
        let cmd = BackendCommand::UpdateSchedule {
            conv_id: 42,
            schedule_id: "s1".into(),
            change,
        };
        assert!(!cmd.is_passive());

        execute_command(
            client,
            Some("conn-1".into()),
            2,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;

        let calls = captured.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "PUT");
        assert_eq!(
            calls[0].1.split('/').collect::<Vec<_>>(),
            ["", "api", "c", "42", "schedules", "s1"]
        );
        assert_eq!(calls[0].2["text"], "updated check");
        assert_eq!(calls[0].2["zone"], "Europe/Berlin");
        assert_eq!(calls[0].2["version"], "3");
        assert_eq!(calls[0].2["compactBefore"], true);
        assert_eq!(calls[0].2["every"]["minutes"], 30);
        assert_eq!(calls[0].2["every"]["window"]["from"], "09:00");
        assert_eq!(calls[0].2["every"]["window"]["to"], "17:00");
        assert_eq!(calls[0].2["every"]["window"]["days"], json!([1, 2, 3, 4, 5]));

        let evs = events.lock().unwrap().clone();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::ScheduleSaved { conv_id: 42, item }
                if item.id == "s1" && item.version.as_deref() == Some("4")
        )));

        server_task.abort();
    }

    #[tokio::test]
    async fn b227b_p179_worker_save_failure_emits_user_facing_error() {
        let resp = json!({"error": "Someone changed this schedule while you edited it."}).to_string();
        let (base_url, _captured, server_task) = spawn_capture_server("409 Conflict", resp).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };

        execute_command(
            client,
            Some("conn-1".into()),
            3,
            Arc::new(Mutex::new(HashMap::new())),
            BackendCommand::UpdateSchedule {
                conv_id: 42,
                schedule_id: "s1".into(),
                change: ScheduleChange {
                    text: "stale".into(),
                    version: Some("1".into()),
                    ..ScheduleChange::default()
                },
            },
            &emit,
            &emit_srv,
        )
        .await;

        let evs = events.lock().unwrap().clone();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::ScheduleSaveFailed { conv_id: 42, error }
                if error == "Someone changed this schedule while you edited it."
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::ActionError(msg))
                if msg == "Someone changed this schedule while you edited it."
        )));

        server_task.abort();
    }

    fn minimal_tzif_fixed_offset(offset_secs: i32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(50);
        bytes.extend_from_slice(b"TZif");
        bytes.push(0); // v1
        bytes.extend_from_slice(&[0; 15]);
        // Header: isutcnt, isstdcnt, leapcnt, timecnt, typecnt=1, charcnt=0
        for &count in &[0u32, 0, 0, 0, 1, 0] {
            bytes.extend_from_slice(&count.to_be_bytes());
        }
        // One ttinfo entry: utoff (i32 BE), dst (u8), idx (u8)
        bytes.extend_from_slice(&offset_secs.to_be_bytes());
        bytes.push(0);
        bytes.push(0);
        bytes
    }

    #[test]
    fn t66_x155_zone_prefers_tz_then_system_then_files() {
        // 1. TZ wins over system zone (iana-time-zone), /etc/localtime, and /etc/timezone.
        assert_eq!(
            detect_iana_zone_with_system(
                Some("Europe/Berlin"),
                Some("America/New_York"),
                Some(Path::new("/usr/share/zoneinfo/America/Chicago")),
                Some("Asia/Tokyo\n"),
            )
            .as_deref(),
            Some("Europe/Berlin")
        );

        // 2. When TZ is absent (or POSIX-only without IANA name), system zone wins over files.
        assert_eq!(
            detect_iana_zone_with_system(
                None,
                Some("America/New_York"),
                Some(Path::new("/usr/share/zoneinfo/America/Chicago")),
                Some("Asia/Tokyo\n"),
            )
            .as_deref(),
            Some("America/New_York")
        );
        assert_eq!(
            detect_iana_zone_with_system(
                Some("CST6CDT,M3.2.0,M11.1.0"),
                Some("America/Denver"),
                Some(Path::new("/usr/share/zoneinfo/America/Chicago")),
                Some("Asia/Tokyo\n"),
            )
            .as_deref(),
            Some("America/Denver")
        );

        // 3. When TZ and system zone are absent/invalid, /etc/localtime wins over /etc/timezone.
        assert_eq!(
            detect_iana_zone_with_system(
                None,
                Some(""),
                Some(Path::new("/usr/share/zoneinfo/America/Chicago")),
                Some("Asia/Tokyo\n"),
            )
            .as_deref(),
            Some("America/Chicago")
        );

        // 4. When TZ, system zone, and /etc/localtime fail, /etc/timezone is used.
        assert_eq!(
            detect_iana_zone_with_system(None, None, None, Some("# comment\nAsia/Tokyo\n"))
                .as_deref(),
            Some("Asia/Tokyo")
        );

        // 5. Nothing works -> None.
        assert_eq!(detect_iana_zone_with_system(None, None, None, None), None);

        // 6. Lazy short-circuit: later sources are not invoked once an earlier source succeeds.
        let mut system_called = false;
        let mut localtime_called = false;
        let mut etc_tz_called = false;
        let from_tz = resolve_iana_zone_lazy(
            || Some("Europe/Paris".into()),
            || {
                system_called = true;
                Some("America/Chicago".into())
            },
            || {
                localtime_called = true;
                None
            },
            || {
                etc_tz_called = true;
                None
            },
        );
        assert_eq!(from_tz.as_deref(), Some("Europe/Paris"));
        assert!(!system_called);
        assert!(!localtime_called);
        assert!(!etc_tz_called);

        let from_sys = resolve_iana_zone_lazy(
            || None,
            || Some("America/Los_Angeles".into()),
            || {
                localtime_called = true;
                None
            },
            || {
                etc_tz_called = true;
                None
            },
        );
        assert_eq!(from_sys.as_deref(), Some("America/Los_Angeles"));
        assert!(!localtime_called);
        assert!(!etc_tz_called);

        // 7. local_tz fallback chain: TZ > system zoneinfo > /etc/localtime > platform fallback > UTC.
        let tz_env_bytes = minimal_tzif_fixed_offset(2 * 3600);
        let sys_bytes = minimal_tzif_fixed_offset(-5 * 3600);
        let localtime_bytes = minimal_tzif_fixed_offset(-6 * 3600);
        let probe_secs = 1_700_000_000;

        let from_tz_env = resolve_local_tz(
            || Some("Europe/Berlin".into()),
            || Some("America/New_York".into()),
            |_| None,
            |z| match z {
                "Europe/Berlin" => Some(tz_env_bytes.clone()),
                "America/New_York" => Some(sys_bytes.clone()),
                _ => None,
            },
            || Some(localtime_bytes.clone()),
            || Some(TzData::from_fixed_offset(9 * 3600)),
        );
        assert_eq!(from_tz_env.offset_secs(probe_secs), 2 * 3600);

        let from_sys_zone = resolve_local_tz(
            || None,
            || Some("America/New_York".into()),
            |_| None,
            |z| (z == "America/New_York").then(|| sys_bytes.clone()),
            || Some(localtime_bytes.clone()),
            || Some(TzData::from_fixed_offset(9 * 3600)),
        );
        assert_eq!(from_sys_zone.offset_secs(probe_secs), -5 * 3600);

        let from_localtime = resolve_local_tz(
            || None,
            || Some("America/New_York".into()),
            |_| None,
            |_| None,
            || Some(localtime_bytes.clone()),
            || Some(TzData::from_fixed_offset(9 * 3600)),
        );
        assert_eq!(from_localtime.offset_secs(probe_secs), -6 * 3600);

        // Simulated Windows host: no TZ, no zoneinfo files, no /etc/localtime -> platform fallback.
        let from_platform = resolve_local_tz(
            || None,
            || Some("Asia/Tokyo".into()),
            |_| None,
            |_| None,
            || None,
            || Some(TzData::from_fixed_offset(9 * 3600)),
        );
        assert_eq!(from_platform.offset_secs(probe_secs), 9 * 3600);

        // Nothing works -> UTC (0).
        let fallback_utc = resolve_local_tz(
            || None,
            || None,
            |_| None,
            |_| None,
            || None,
            || None,
        );
        assert_eq!(fallback_utc.offset_secs(probe_secs), 0);
    }

    #[test]
    fn t66_x155_windows_tzi_converts_dst_and_fixed_offsets() {
        // US Central (CST = UTC-6, CDT = UTC-5; 2nd Sun Mar 02:00 -> 1st Sun Nov 02:00).
        let us_central = WinTimeZoneInformation {
            bias: 360,
            standard_bias: 0,
            daylight_bias: -60,
            daylight_date: WinSystemTime {
                year: 0,
                month: 3,
                day_of_week: 0,
                day: 2,
                hour: 2,
                ..WinSystemTime::default()
            },
            standard_date: WinSystemTime {
                year: 0,
                month: 11,
                day_of_week: 0,
                day: 1,
                hour: 2,
                ..WinSystemTime::default()
            },
            ..WinTimeZoneInformation::default()
        };
        let tz = tz_data_from_windows_tzi(WIN_TIME_ZONE_ID_STANDARD, &us_central)
            .expect("US Central TZI");
        let winter = zoned_to_unix_ms(2026, 1, 15, 12, 0, &tz).unwrap();
        assert_eq!(local_datetime(winter, &TzData::from_fixed_offset(0)).hour, 18);
        let summer = zoned_to_unix_ms(2026, 7, 15, 12, 0, &tz).unwrap();
        assert_eq!(local_datetime(summer, &TzData::from_fixed_offset(0)).hour, 17);

        // Southern Hemisphere: Australia/Sydney (AEST = UTC+10, AEDT = UTC+11;
        // DST starts 1st Sun Oct 02:00, ends 1st Sun Apr 03:00).
        let sydney = WinTimeZoneInformation {
            bias: -600,
            standard_bias: 0,
            daylight_bias: -60,
            daylight_date: WinSystemTime {
                year: 0,
                month: 10,
                day_of_week: 0,
                day: 1,
                hour: 2,
                ..WinSystemTime::default()
            },
            standard_date: WinSystemTime {
                year: 0,
                month: 4,
                day_of_week: 0,
                day: 1,
                hour: 3,
                ..WinSystemTime::default()
            },
            ..WinTimeZoneInformation::default()
        };
        let sydney_tz =
            tz_data_from_windows_tzi(WIN_TIME_ZONE_ID_DAYLIGHT, &sydney).expect("Sydney TZI");
        // Jan is southern summer (+11h); Jul is southern winter (+10h).
        let jan = zoned_to_unix_ms(2026, 1, 15, 12, 0, &sydney_tz).unwrap();
        assert_eq!(local_datetime(jan, &TzData::from_fixed_offset(0)).hour, 1);
        let jul = zoned_to_unix_ms(2026, 7, 15, 12, 0, &sydney_tz).unwrap();
        assert_eq!(local_datetime(jul, &TzData::from_fixed_offset(0)).hour, 2);

        // Fixed offset with no DST: Asia/Kolkata (UTC+5:30 -> bias = -330).
        let kolkata = WinTimeZoneInformation {
            bias: -330,
            ..WinTimeZoneInformation::default()
        };
        let kolkata_tz = tz_data_from_windows_tzi(0, &kolkata).expect("Kolkata TZI");
        assert_eq!(kolkata_tz.offset_secs(1_700_000_000), 5 * 3600 + 30 * 60);

        // Invalid return code -> None.
        assert!(tz_data_from_windows_tzi(WIN_TIME_ZONE_ID_INVALID, &kolkata).is_none());
    }
}
