//! Shared provider-usage interpretation and formatting helpers mirroring `web/usage.js`.
//!
//! Used by the Usage & Spend modal (`ui/sheets_settings/usage.rs`), the status-line usage pill
//! (`ui/status_line.rs`), and the model picker usage row (`ui/overlays/model_picker.rs`) so all
//! three surfaces compute identical window states, holds, model-tier selection, and wording.

use std::cmp::Ordering;

use pp_protocol::types::{UsageHold, UsageModelHold, UsageProvider, UsageSnapshot, UsageWindow};

use crate::app_state::DesktopState;

/// A window is `Low` under this many percent remaining (`LOW_AT` in `src/server/usage.ts`).
pub const LOW_AT: u32 = 15;

/// Effective state of a single [`UsageWindow`] at a given server timestamp (`web/usage.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Limited,
    Low,
    Ok,
    Reset,
}

/// Effective state of a [`UsageProvider`] at a given server timestamp (`web/usage.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderUsageState {
    Limited,
    Low,
    Ok,
    Reset,
    NoData,
    NotReported,
}

impl ProviderUsageState {
    fn rank(self) -> u8 {
        match self {
            Self::Limited => 0,
            Self::Low => 1,
            Self::Ok => 2,
            Self::Reset => 3,
            Self::NoData | Self::NotReported => 4,
        }
    }
}

/// Resolved view of one provider at a point in time, mirroring `providerView()` in `web/usage.js`.
#[derive(Debug, Clone)]
pub struct ProviderUsageView<'a> {
    pub provider: &'a UsageProvider,
    pub state: ProviderUsageState,
    pub window: Option<&'a UsageWindow>,
    /// Epoch ms on the server's clock when a `Limited` provider clears, if known.
    pub until: Option<u64>,
    /// Active whole-provider limit-gate hold, if any.
    pub held: Option<&'a UsageHold>,
    /// Active single-model limit-gate holds.
    pub holds: Vec<&'a UsageModelHold>,
}

/// Short label + screen-reader summary for a provider view (`summary()` in `web/usage.js`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageSummary {
    pub text: String,
    pub aria: String,
}

/// Server clock "now" in epoch milliseconds corresponding to `snap`, advancing cleanly with the
/// quantized frame clock (`now_secs.floor()`) since the snapshot arrived.
///
/// Never calls `SystemTime::now()` during rendering so mid-second pointer moves never drift.
/// When `snap.at == 0` (synthetic fixtures without timestamps), returns `0`.
pub fn usage_server_now_ms(s: &DesktopState, snap: &UsageSnapshot) -> u64 {
    if snap.at == 0 {
        return 0;
    }
    let Some(received) = s.usage_spend_ui.snapshot_received_secs else {
        return snap.at;
    };
    if !s.now_secs.is_finite() || !received.is_finite() {
        return snap.at;
    }
    let delta_secs = (s.now_secs.floor() - received.floor()).max(0.0);
    snap.at.saturating_add((delta_secs * 1000.0).round() as u64)
}

/// Whether `win`'s reset timestamp has passed (`windowState === "reset"` in `web/usage.js`).
pub fn is_window_reset(win: &UsageWindow, now_ms: u64) -> bool {
    now_ms > 0 && win.reset_at.is_some_and(|reset| now_ms >= reset)
}

/// Effective state of a window at `now_ms`.
pub fn window_state(win: &UsageWindow, now_ms: u64) -> WindowState {
    if is_window_reset(win, now_ms) {
        return WindowState::Reset;
    }
    match win.state.trim().to_ascii_lowercase().as_str() {
        "limited" | "exhausted" | "critical" | "err" | "error" | "red" => WindowState::Limited,
        "low" | "warn" | "warning" | "yellow" => WindowState::Low,
        "ok" | "good" | "green" => WindowState::Ok,
        "reset" => WindowState::Reset,
        _ => {
            if win.tiny == Some(true) {
                WindowState::Low
            } else {
                match win.left {
                    Some(0) => WindowState::Limited,
                    Some(l) if l < LOW_AT => WindowState::Low,
                    _ => WindowState::Ok,
                }
            }
        }
    }
}

/// Whether a window applies to the active model (shared windows always apply; model-tiered
/// windows match by case-insensitive substring, mirroring `appliesToModel` in `web/usage.js`).
pub fn applies_to_model(win: &UsageWindow, model_id: Option<&str>) -> bool {
    let Some(target) = win.model.as_deref().filter(|m| !m.trim().is_empty()) else {
        return true;
    };
    model_id.is_some_and(|mid| {
        mid.to_ascii_lowercase()
            .contains(&target.to_ascii_lowercase())
    })
}

/// The window that holds a person back: a limited one (the one that clears last), else the one
/// with least left (`tightestWindow` in `web/usage.js`).
pub fn tightest_window<'a>(
    prov: &'a UsageProvider,
    now_ms: u64,
    model_id: Option<&str>,
) -> Option<&'a UsageWindow> {
    let live: Vec<&UsageWindow> = prov
        .windows
        .iter()
        .filter(|w| window_state(w, now_ms) != WindowState::Reset)
        .collect();
    if live.is_empty() {
        return None;
    }
    let matching: Vec<&UsageWindow> = live
        .iter()
        .copied()
        .filter(|w| applies_to_model(w, model_id))
        .collect();
    let pool = if matching.is_empty() {
        &live
    } else {
        &matching
    };

    let mut limited_best: Option<&UsageWindow> = None;
    for &w in pool {
        if window_state(w, now_ms) == WindowState::Limited {
            let replace = match limited_best {
                None => true,
                Some(best) => w.reset_at.unwrap_or(0) > best.reset_at.unwrap_or(0),
            };
            if replace {
                limited_best = Some(w);
            }
        }
    }
    if limited_best.is_some() {
        return limited_best;
    }

    let mut best: Option<&UsageWindow> = None;
    for &w in pool {
        let replace = match best {
            None => true,
            Some(cur) => w.left.unwrap_or(101) < cur.left.unwrap_or(101),
        };
        if replace {
            best = Some(w);
        }
    }
    best
}

/// Percent used as displayed: `"59%"`, or `">99%"` when `tiny` is true (`percent()` in `web/usage.js`).
pub fn window_percent_used(win: &UsageWindow) -> Option<String> {
    if win.tiny == Some(true) {
        return Some(">99%".to_string());
    }
    let left = win.left?;
    let used = 100u32.saturating_sub(left.min(100));
    Some(format!("{used}%"))
}

/// Fraction of a window used in `0.0..=1.0`, for a meter (`usedShare()` in `web/usage.js`).
pub fn window_used_share(win: &UsageWindow) -> Option<f32> {
    if win.tiny == Some(true) {
        return Some(1.0);
    }
    let left = win.left?;
    let used = 100u32.saturating_sub(left.min(100));
    Some((used as f32) / 100.0)
}

/// First `" · "`-separated segment of a window's `detail` text (e.g. `"$9.25 left"` from
/// `"$9.25 left · available"`), matching `window.detail.split(" · ")[0]` in `web/usage.js` and
/// `web/sheets/usage.js`. Returns `None` when `detail` is absent or blank.
pub fn window_detail_short(win: &UsageWindow) -> Option<&str> {
    let detail = win.detail.as_deref()?.trim();
    if detail.is_empty() {
        return None;
    }
    let short = detail.split(" · ").next().unwrap_or(detail).trim();
    if short.is_empty() { None } else { Some(short) }
}

fn hold_active(until: u64, now_ms: u64) -> bool {
    if now_ms == 0 {
        until > 0
    } else {
        until > now_ms
    }
}

/// Resolves a provider's live view at `now_ms` for an optional active `model_id`, mirroring
/// `providerView()` in `web/usage.js`.
pub fn provider_view<'a>(
    prov: &'a UsageProvider,
    now_ms: u64,
    model_id: Option<&str>,
) -> ProviderUsageView<'a> {
    let held = prov.held.as_ref().filter(|h| hold_active(h.until, now_ms));
    let holds: Vec<&UsageModelHold> = prov
        .model_holds
        .iter()
        .filter(|h| hold_active(h.until, now_ms))
        .collect();
    let mine_until = model_id.and_then(|mid| {
        holds
            .iter()
            .filter(|h| h.model_id == mid)
            .map(|h| h.until)
            .max()
    });
    let active_hold_until = match (held.map(|h| h.until), mine_until) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    };

    let status_lower = prov.status.trim().to_ascii_lowercase();
    if (status_lower == "no-data" || status_lower == "not-reported") && active_hold_until.is_none()
    {
        return ProviderUsageView {
            provider: prov,
            state: if status_lower == "no-data" {
                ProviderUsageState::NoData
            } else {
                ProviderUsageState::NotReported
            },
            window: None,
            until: None,
            held: None,
            holds,
        };
    }

    let window = tightest_window(prov, now_ms, model_id);
    let win_state = window.map(|w| window_state(w, now_ms));

    if win_state == Some(WindowState::Limited) || active_hold_until.is_some() {
        let win_reset = if win_state == Some(WindowState::Limited) {
            window.and_then(|w| w.reset_at).unwrap_or(0)
        } else {
            0
        };
        let hold_until = active_hold_until.unwrap_or(0);
        let max_until = win_reset.max(hold_until);
        let until = if hold_active(max_until, now_ms) {
            Some(max_until)
        } else {
            None
        };
        return ProviderUsageView {
            provider: prov,
            state: ProviderUsageState::Limited,
            window,
            until,
            held,
            holds,
        };
    }

    let Some(win) = window else {
        let state = if !prov.windows.is_empty() {
            ProviderUsageState::Reset
        } else if status_lower == "ok" {
            ProviderUsageState::Ok
        } else {
            ProviderUsageState::NoData
        };
        return ProviderUsageView {
            provider: prov,
            state,
            window: None,
            until: None,
            held,
            holds,
        };
    };

    let state = match win_state.unwrap_or(WindowState::Ok) {
        WindowState::Limited => ProviderUsageState::Limited,
        WindowState::Low => ProviderUsageState::Low,
        WindowState::Ok => ProviderUsageState::Ok,
        WindowState::Reset => ProviderUsageState::Reset,
    };
    ProviderUsageView {
        provider: prov,
        state,
        window: Some(win),
        until: None,
        held,
        holds,
    }
}

/// Human-readable display name for a provider (falls back to `id`).
pub fn provider_display_name(prov: &UsageProvider) -> &str {
    let trimmed = prov.name.trim();
    if trimmed.is_empty() {
        prov.id.as_str()
    } else {
        trimmed
    }
}

/// Human-readable kind label (`"Subscription"` / `"API key"`), matching `KIND` in `web/sheets/usage.js`.
pub fn provider_kind_label(kind: &str) -> &str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "subscription" | "oauth" | "sub" => "Subscription",
        "api_key" | "apikey" | "key" => "API key",
        "" => "",
        _ => kind.trim(),
    }
}

/// `1:12` for 1 hour 12 minutes, rounded up to the minute (`hoursMinutes()` in `web/usage.js`).
pub fn hours_minutes(ms: u64) -> String {
    let minutes = ms.div_ceil(60_000);
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

/// `2 h 5 min`, `3 d 18 h`, `40 s` (`inWords()` in `web/usage.js`).
pub fn in_words(ms: u64) -> String {
    let seconds = (ms as f64 / 1000.0).round() as u64;
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = (seconds as f64 / 60.0).round() as u64;
    if minutes < 60 {
        return format!("{minutes} min");
    }
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours < 24 {
        return if rest > 0 {
            format!("{hours} h {rest} min")
        } else {
            format!("{hours} h")
        };
    }
    let days = hours / 24;
    let more = hours % 24;
    if more > 0 {
        format!("{days} d {more} h")
    } else {
        format!("{days} d")
    }
}

/// `just now`, `3 min ago`, `2 h ago` (`agoWords()` in `web/usage.js`).
pub fn ago_words(ms: u64) -> String {
    let seconds = (ms as f64 / 1000.0).round() as u64;
    if seconds < 5 {
        return "just now".to_string();
    }
    if seconds < 60 {
        return format!("{seconds} s ago");
    }
    let minutes = (seconds as f64 / 60.0).round() as u64;
    if minutes < 60 {
        format!("{minutes} min ago")
    } else {
        format!("{} h ago", (minutes as f64 / 60.0).round() as u64)
    }
}

/// Single-model hold descriptions (`claude-fable limited · 1:12`, `modelHoldWords()` in `web/usage.js`).
pub fn model_hold_words(view: &ProviderUsageView<'_>, now_ms: u64) -> Vec<String> {
    view.holds
        .iter()
        .map(|h| {
            let rem = if now_ms > 0 {
                h.until.saturating_sub(now_ms)
            } else {
                0
            };
            format!("{} limited · {}", h.model_id, hours_minutes(rem))
        })
        .collect()
}

/// What the status line and model picker say of a provider view (`summary()` in `web/usage.js`).
/// Returns `None` when the provider has no live numbers or active limit.
pub fn usage_summary(view: &ProviderUsageView<'_>, now_ms: u64) -> Option<UsageSummary> {
    let name = provider_display_name(view.provider);

    if view.state == ProviderUsageState::Limited {
        let rem = view
            .until
            .filter(|&u| now_ms > 0 && u > now_ms)
            .map(|u| u - now_ms);
        let text = match rem {
            Some(ms) => format!("Limited {}", hours_minutes(ms)),
            None => "Limited".to_string(),
        };
        let back = match rem {
            Some(ms) => format!(" Back in {}.", in_words(ms)),
            None => String::new(),
        };
        return Some(UsageSummary {
            text,
            aria: format!("{name} usage: limit reached.{back}"),
        });
    }

    if matches!(view.state, ProviderUsageState::Low | ProviderUsageState::Ok)
        && let Some(win) = view.window
    {
        let tag = win.tag.trim();
        let label = if !win.label.trim().is_empty() {
            win.label.trim().to_ascii_lowercase()
        } else if !tag.is_empty() {
            tag.to_ascii_lowercase()
        } else {
            "window".to_string()
        };

        if let Some(pct) = window_percent_used(win) {
            let text = if tag.is_empty() {
                format!("{pct} used")
            } else {
                format!("{tag} {pct} used")
            };
            let reset = match win.reset_at {
                Some(r) if now_ms > 0 && r > now_ms => {
                    format!(". It resets in {}", in_words(r - now_ms))
                }
                _ => String::new(),
            };
            let low = if view.state == ProviderUsageState::Low {
                "low, "
            } else {
                ""
            };
            return Some(UsageSummary {
                text,
                aria: format!("{name} usage: {low}{pct} used in the {label}{reset}."),
            });
        }

        if let Some(detail) = win
            .detail
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            let short = window_detail_short(win).unwrap_or(detail);
            return Some(UsageSummary {
                text: short.to_string(),
                aria: format!("{name} usage: {label}, {detail}."),
            });
        }
    }

    None
}

/// Whether the active session's provider should render in the status line (`canShowUsage` in
/// `web/status-line.js`): live numbers/limit, or a refreshable subscription awaiting check.
pub fn can_show_in_status_line(view: &ProviderUsageView<'_>, now_ms: u64) -> bool {
    if usage_summary(view, now_ms).is_some() {
        return true;
    }
    view.provider.refreshable == Some(true)
        && matches!(
            view.state,
            ProviderUsageState::NoData | ProviderUsageState::Reset
        )
}

/// Model-picker usage row wording (`usageWords()` in `web/sheets/model.js`).
pub fn model_row_words(view: &ProviderUsageView<'_>, now_ms: u64) -> String {
    if let Some(sum) = usage_summary(view, now_ms) {
        return sum.text;
    }
    match view.state {
        ProviderUsageState::NoData => "no usage yet".to_string(),
        ProviderUsageState::NotReported => "does not report usage".to_string(),
        ProviderUsageState::Ok => "limits open".to_string(),
        _ => "reset".to_string(),
    }
}

/// Sorts provider views by urgency: limited (soonest back first), low, ok (least left first),
/// reset, then silent, breaking ties by display name (`sortProviders()` in `web/usage.js`).
pub fn sort_provider_views(views: &mut [ProviderUsageView<'_>]) {
    views.sort_by(|a, b| {
        let by_rank = a.state.rank().cmp(&b.state.rank());
        if by_rank != Ordering::Equal {
            return by_rank;
        }
        let by_name = provider_display_name(a.provider)
            .to_ascii_lowercase()
            .cmp(&provider_display_name(b.provider).to_ascii_lowercase());
        if a.state == ProviderUsageState::Limited {
            return a
                .until
                .unwrap_or(u64::MAX)
                .cmp(&b.until.unwrap_or(u64::MAX))
                .then(by_name);
        }
        let left_a = a.window.and_then(|w| w.left).unwrap_or(101);
        let left_b = b.window.and_then(|w| w.left).unwrap_or(101);
        left_a.cmp(&left_b).then(by_name)
    });
}

/// Text shown for a provider without windows (`Silent` in `web/sheets/usage.js`).
pub fn silent_provider_note(status: &str, refreshable: bool, refreshing: bool) -> &'static str {
    match status.trim().to_ascii_lowercase().as_str() {
        "no-data" => {
            if refreshable && refreshing {
                "Checking latest usage…"
            } else if refreshable {
                "No usage yet. Refresh or send a message."
            } else {
                "No usage yet. Updates after next request."
            }
        }
        "not-reported" => "This provider does not report usage.",
        _ => {
            if refreshable && refreshing {
                "Checking latest usage…"
            } else {
                "No active rate-limit windows reported."
            }
        }
    }
}

/// Fallback suffix used in refresh error messages (`fallback()` in `web/sheets/usage.js`).
pub fn refresh_error_fallback(providers: &[UsageProvider]) -> &'static str {
    if providers.iter().any(|p| !p.windows.is_empty()) {
        "showing last known usage"
    } else {
        "no usage known yet"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::{UsageHold, UsageModelHold, UsageProvider, UsageWindow};

    fn win(
        id: &str,
        tag: &str,
        left: Option<u32>,
        state: &str,
        reset_at: Option<u64>,
    ) -> UsageWindow {
        UsageWindow {
            id: id.into(),
            tag: tag.into(),
            label: format!("{tag} window"),
            left,
            tiny: None,
            detail: None,
            reset_at,
            model: None,
            state: state.into(),
        }
    }

    #[test]
    fn formatting_matches_web_usage_js() {
        assert_eq!(hours_minutes(72 * 60_000), "1:12");
        assert_eq!(hours_minutes(60_001), "0:02");
        assert_eq!(in_words(40_000), "40 s");
        assert_eq!(in_words(5 * 60_000), "5 min");
        assert_eq!(in_words((2 * 60 + 5) * 60_000), "2 h 5 min");
        assert_eq!(in_words((3 * 24 + 18) * 3_600_000), "3 d 18 h");
        assert_eq!(ago_words(2_000), "just now");
        assert_eq!(ago_words(35_000), "35 s ago");
        assert_eq!(ago_words(3 * 60_000), "3 min ago");
        assert_eq!(ago_words(2 * 3_600_000), "2 h ago");
    }

    #[test]
    fn provider_view_filters_model_tiers_and_expired_windows() {
        let now = 1_797_500_000_000;
        let mut sonnet = win("7d_sonnet", "7d", Some(12), "low", Some(now + 3_600_000));
        sonnet.model = Some("sonnet".into());
        let mut opus = win("7d_opus", "7d", Some(2), "low", Some(now + 3_600_000));
        opus.model = Some("opus".into());
        let expired = win("5h", "5h", Some(0), "limited", Some(now - 1_000));

        let prov = UsageProvider {
            id: "anthropic".into(),
            name: "Anthropic".into(),
            kind: "subscription".into(),
            status: "reported".into(),
            as_of: Some(now),
            refreshable: Some(true),
            windows: vec![expired, sonnet, opus],
            ..Default::default()
        };

        let view_sonnet = provider_view(&prov, now, Some("claude-sonnet-4-6"));
        assert_eq!(view_sonnet.state, ProviderUsageState::Low);
        assert_eq!(view_sonnet.window.map(|w| w.id.as_str()), Some("7d_sonnet"));
        assert_eq!(
            usage_summary(&view_sonnet, now).map(|s| s.text),
            Some("7d 88% used".into())
        );

        let view_opus = provider_view(&prov, now, Some("claude-opus-4-6"));
        assert_eq!(view_opus.window.map(|w| w.id.as_str()), Some("7d_opus"));
        assert_eq!(
            usage_summary(&view_opus, now).map(|s| s.text),
            Some("7d 98% used".into())
        );
    }

    #[test]
    fn holds_override_no_data_and_tiny_formats_over_99_percent() {
        let now = 1_797_500_000_000;
        let held_prov = UsageProvider {
            id: "anthropic".into(),
            name: "Anthropic".into(),
            kind: "subscription".into(),
            status: "no-data".into(),
            refreshable: Some(true),
            held: Some(UsageHold {
                until: now + 72 * 60_000,
                reason: "Account rate limit".into(),
            }),
            model_holds: vec![UsageModelHold {
                model_id: "claude-opus-4-6".into(),
                until: now + 90 * 60_000,
                reason: "Opus cooldown".into(),
            }],
            ..Default::default()
        };

        let view = provider_view(&held_prov, now, Some("claude-sonnet-4-6"));
        assert_eq!(view.state, ProviderUsageState::Limited);
        assert_eq!(
            usage_summary(&view, now).map(|s| s.text),
            Some("Limited 1:12".into())
        );
        assert_eq!(
            model_hold_words(&view, now),
            vec!["claude-opus-4-6 limited · 1:30"]
        );

        let mut tiny_win = win("5h", "5h", Some(0), "low", Some(now + 600_000));
        tiny_win.tiny = Some(true);
        assert_eq!(window_percent_used(&tiny_win).as_deref(), Some(">99%"));
        assert_eq!(window_used_share(&tiny_win), Some(1.0));
        assert_eq!(window_state(&tiny_win, now), WindowState::Low);
    }

    #[test]
    fn status_line_eligibility_shows_refreshable_no_data_and_reset_only() {
        let now = 1_797_500_000_000;
        let sub_no_data = UsageProvider {
            id: "anthropic".into(),
            name: "Anthropic".into(),
            kind: "subscription".into(),
            status: "no-data".into(),
            refreshable: Some(true),
            ..Default::default()
        };
        let key_no_data = UsageProvider {
            id: "openrouter".into(),
            name: "OpenRouter".into(),
            kind: "key".into(),
            status: "no-data".into(),
            refreshable: None,
            ..Default::default()
        };
        let sub_reset = UsageProvider {
            id: "openai-codex".into(),
            name: "Codex".into(),
            kind: "subscription".into(),
            status: "reported".into(),
            refreshable: Some(true),
            windows: vec![win("5h", "5h", Some(40), "ok", Some(now - 5_000))],
            ..Default::default()
        };

        assert!(can_show_in_status_line(
            &provider_view(&sub_no_data, now, None),
            now
        ));
        assert!(!can_show_in_status_line(
            &provider_view(&key_no_data, now, None),
            now
        ));
        let reset_view = provider_view(&sub_reset, now, None);
        assert_eq!(reset_view.state, ProviderUsageState::Reset);
        assert!(can_show_in_status_line(&reset_view, now));
    }

    #[test]
    fn detail_only_windows_deepseek_ok_limited_and_percent_plan_detail() {
        let now = 1_797_500_000_000;

        // 1) DeepSeek prepaid balance (ok, detail-only, no `left`).
        let deepseek_ok_win = UsageWindow {
            id: "balance".into(),
            tag: "".into(),
            label: "Prepaid balance".into(),
            left: None,
            tiny: None,
            detail: Some("$9.25 left · available".into()),
            reset_at: None,
            model: None,
            state: "ok".into(),
        };
        let deepseek_ok = UsageProvider {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            kind: "key".into(),
            status: "reported".into(),
            as_of: Some(now),
            refreshable: Some(true),
            windows: vec![deepseek_ok_win.clone()],
            ..Default::default()
        };
        assert_eq!(window_percent_used(&deepseek_ok_win), None);
        assert_eq!(window_used_share(&deepseek_ok_win), None);
        assert_eq!(window_detail_short(&deepseek_ok_win), Some("$9.25 left"));
        assert_eq!(
            tightest_window(&deepseek_ok, now, Some("deepseek-chat")).map(|w| w.id.as_str()),
            Some("balance")
        );
        let ok_view = provider_view(&deepseek_ok, now, Some("deepseek-chat"));
        assert_eq!(ok_view.state, ProviderUsageState::Ok);
        assert_eq!(
            usage_summary(&ok_view, now),
            Some(UsageSummary {
                text: "$9.25 left".into(),
                aria: "DeepSeek usage: prepaid balance, $9.25 left · available.".into(),
            })
        );
        assert!(can_show_in_status_line(&ok_view, now));
        assert_eq!(model_row_words(&ok_view, now), "$9.25 left");

        // 2) DeepSeek CNY breakdown detail-only window matches server v0.36.4 test.
        let mut deepseek_cny = deepseek_ok.clone();
        deepseek_cny.windows[0].detail =
            Some("¥12.50 left · ¥10.00 topped up, ¥2.50 granted".into());
        let cny_view = provider_view(&deepseek_cny, now, Some("deepseek-chat"));
        assert_eq!(
            usage_summary(&cny_view, now),
            Some(UsageSummary {
                text: "¥12.50 left".into(),
                aria: "DeepSeek usage: prepaid balance, ¥12.50 left · ¥10.00 topped up, ¥2.50 granted.".into(),
            })
        );

        // 3) DeepSeek depleted balance (limited, detail-only, no `left` or `resetAt`).
        let deepseek_limited = UsageProvider {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            kind: "key".into(),
            status: "reported".into(),
            as_of: Some(now),
            refreshable: Some(true),
            windows: vec![UsageWindow {
                id: "balance".into(),
                tag: "".into(),
                label: "Prepaid balance".into(),
                left: None,
                tiny: None,
                detail: Some("$0.00 left · not enough for calls".into()),
                reset_at: None,
                model: None,
                state: "limited".into(),
            }],
            ..Default::default()
        };
        let limited_view = provider_view(&deepseek_limited, now, Some("deepseek-chat"));
        assert_eq!(limited_view.state, ProviderUsageState::Limited);
        assert_eq!(limited_view.until, None);
        assert_eq!(
            usage_summary(&limited_view, now),
            Some(UsageSummary {
                text: "Limited".into(),
                aria: "DeepSeek usage: limit reached.".into(),
            })
        );
        assert!(can_show_in_status_line(&limited_view, now));
        assert_eq!(model_row_words(&limited_view, now), "Limited");

        // 4) Open window with neither `left` nor `detail` stays summary-less ("limits open").
        let open_no_detail = UsageProvider {
            id: "other".into(),
            name: "Other".into(),
            kind: "key".into(),
            status: "reported".into(),
            windows: vec![win("5h", "5h", None, "ok", Some(now + 60_000))],
            ..Default::default()
        };
        let open_view = provider_view(&open_no_detail, now, None);
        assert_eq!(open_view.state, ProviderUsageState::Ok);
        assert_eq!(open_view.window.map(|w| w.id.as_str()), Some("5h"));
        assert_eq!(usage_summary(&open_view, now), None);
        assert!(!can_show_in_status_line(&open_view, now));
        assert_eq!(model_row_words(&open_view, now), "limits open");

        // 5) Percent window with plan `detail` (Grok / Z.ai) still reports percent, and
        // tightest_window prefers a percent window over a no-left window.
        let mut grok_win = win("7d", "7d", Some(82), "ok", Some(now + 5 * 86_400_000));
        grok_win.label = "Weekly window".into();
        grok_win.detail = Some("SuperGrok · Grok Build 0%".into());
        let grok = UsageProvider {
            id: "xai".into(),
            name: "xAI".into(),
            kind: "subscription".into(),
            status: "reported".into(),
            as_of: Some(now),
            refreshable: Some(true),
            windows: vec![deepseek_ok_win, grok_win],
            ..Default::default()
        };
        let grok_view = provider_view(&grok, now, Some("grok-4"));
        assert_eq!(grok_view.window.map(|w| w.id.as_str()), Some("7d"));
        assert_eq!(
            usage_summary(&grok_view, now),
            Some(UsageSummary {
                text: "7d 18% used".into(),
                aria: "xAI usage: 18% used in the weekly window. It resets in 5 d.".into(),
            })
        );
    }
}
