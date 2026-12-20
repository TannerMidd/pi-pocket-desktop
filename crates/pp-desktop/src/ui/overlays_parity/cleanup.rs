use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::types::{
    AutoCleanupPreview, AutoCleanupStatus, ConversationId, ScheduledPurge, WorktreeInventory,
};
use pp_state::format_bytes;
use rune::{Color, El, Icon, ScrollSpec, Tx, WakeKey, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::overlays::{badge_pill, push_modal};
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

use super::close_parity_overlay;
use super::widgets::{empty_state_box, parity_modal_header, summary_stat_tile};

// ===========================================================================
// 11. Overlay::SessionCleanup (Clean up Archived Sessions)
// ===========================================================================

/// Keyed wake handle for refreshing relative ages in the Clean up sheet at most once per minute (X-222).
const CLEANUP_AGE_WAKE_KEY: WakeKey = WakeKey::new(0x434C_4E55_5041);

/// Local UI state for the Clean up Archived Sessions extras (P-018):
/// worktree inventory, automatic worktree cleanup settings & preview, and database purge scheduling.
#[derive(Debug, Clone)]
pub(crate) struct CleanupUiState {
    // Cleanup plan error
    pub plan_error: Option<String>,

    // Relative-age clock updated by `tick_cleanup_clock` (at most once per minute, X-222)
    pub age_clock_ms: Option<u64>,
    pub age_clock_last_minute: Option<i64>,
    pub age_clock_anchor: Option<(u64, f64)>,

    // Worktree inventory
    pub inventory: Option<WorktreeInventory>,
    pub inventory_scanning: bool,
    pub inventory_removing_label: Option<String>,
    pub inventory_error: Option<String>,
    pub roots_open: Option<bool>,
    pub stale_registrations_open: bool,
    pub retained_branches_open: bool,

    // Automatic worktree cleanup
    pub auto_status: Option<AutoCleanupStatus>,
    pub auto_selected_days: u32,
    pub auto_preview: Option<AutoCleanupPreview>,
    pub auto_confirm_enable: bool,
    pub auto_loading_status: bool,
    pub auto_loading_preview: bool,
    pub auto_saving: bool,
    pub auto_error: Option<String>,
    pub auto_preview_skipped_open: bool,
    pub auto_outcome_skipped_open: bool,

    // Database purge scheduling
    pub scheduled_purge: Option<ScheduledPurge>,
    pub purge_busy: bool,
    pub purge_confirm_compact: bool,
    pub purge_error: Option<String>,
}

impl Default for CleanupUiState {
    fn default() -> Self {
        Self {
            plan_error: None,
            age_clock_ms: None,
            age_clock_last_minute: None,
            age_clock_anchor: None,
            inventory: None,
            inventory_scanning: false,
            inventory_removing_label: None,
            inventory_error: None,
            roots_open: None,
            stale_registrations_open: false,
            retained_branches_open: false,
            auto_status: None,
            auto_selected_days: 30,
            auto_preview: None,
            auto_confirm_enable: false,
            auto_loading_status: false,
            auto_loading_preview: false,
            auto_saving: false,
            auto_error: None,
            auto_preview_skipped_open: false,
            auto_outcome_skipped_open: false,
            scheduled_purge: None,
            purge_busy: false,
            purge_confirm_compact: false,
            purge_error: None,
        }
    }
}

fn plural(count: u64, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Pure read of the Clean up sheet's cached epoch timestamp (ms) for `view()`.
/// Never calls `SystemTime::now()` during rendering so live-only pointer moves never drift (X-222).
fn cleanup_clock_now_ms(s: &DesktopState) -> u64 {
    s.cleanup_ui
        .age_clock_ms
        .or_else(|| s.cleanup_ui.inventory.as_ref().map(|inv| inv.scanned_at))
        .unwrap_or(0)
}

/// Age filter sent on cleanup-plan requests without explicit session `ids` (X-272).
/// The server requires an integer in `0..=3650`, where `0` selects "Any" age.
fn age_request(s: &DesktopState) -> Option<u32> {
    Some(s.cleanup_age_days)
}

impl DesktopState {
    /// Updates `cleanup_ui.age_clock_ms` at most once per minute while `Overlay::SessionCleanup`
    /// is open, scheduling a keyed wake on the next minute boundary (X-222).
    pub(crate) fn tick_cleanup_clock(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !matches!(self.overlay, Some(Overlay::SessionCleanup)) || !now.is_finite() {
            tx.cancel_wake(CLEANUP_AGE_WAKE_KEY);
            self.cleanup_ui.age_clock_last_minute = None;
            self.cleanup_ui.age_clock_anchor = None;
            return false;
        }

        let minute = (now / 60.0).floor() as i64;
        let next_wake = (minute as f64 + 1.0) * 60.0;
        tx.wake_at_key(CLEANUP_AGE_WAKE_KEY, next_wake);

        let (base_ms, base_secs) = match self.cleanup_ui.age_clock_anchor {
            Some(anchor) => anchor,
            None => {
                let base_ms = now_epoch_ms();
                let base_secs = (minute as f64) * 60.0;
                self.cleanup_ui.age_clock_anchor = Some((base_ms, base_secs));
                (base_ms, base_secs)
            }
        };

        if self.cleanup_ui.age_clock_last_minute != Some(minute)
            || self.cleanup_ui.age_clock_ms.is_none()
        {
            let base_min_secs = if base_secs.is_finite() {
                (base_secs / 60.0).floor() * 60.0
            } else {
                0.0
            };
            let cur_min_secs = (minute as f64) * 60.0;
            let delta_ms = ((cur_min_secs - base_min_secs).max(0.0) * 1000.0).round() as u64;
            let next_ms = base_ms.saturating_add(delta_ms);
            self.cleanup_ui.age_clock_last_minute = Some(minute);
            let prev = self.cleanup_ui.age_clock_ms.replace(next_ms);
            return prev != Some(next_ms);
        }

        false
    }
}

fn format_age_ms(timestamp_ms: Option<u64>, now_ms: u64) -> String {
    let Some(ts) = timestamp_ms.filter(|&v| v > 0) else {
        return "Unknown".to_string();
    };
    let diff = now_ms.saturating_sub(ts);
    const MINUTE: u64 = 60 * 1000;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    if diff < MINUTE {
        "just now".to_string()
    } else if diff < HOUR {
        format!("{}m ago", diff / MINUTE)
    } else if diff < DAY {
        format!("{}h ago", diff / HOUR)
    } else {
        format!("{}d ago", diff / DAY)
    }
}

fn format_size(bytes: Option<u64>, truncated: bool) -> String {
    let Some(count) = bytes else {
        return "Unknown".to_string();
    };
    if truncated {
        format!("≥ {}", format_bytes(count as f64))
    } else {
        format_bytes(count as f64)
    }
}

fn non_empty_title(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "New session"
    } else {
        trimmed
    }
}

fn root_kind_label(kind: &str) -> &str {
    match kind {
        "data-dir" => "Data folder",
        "project-volume" => "Project drive",
        "override" => "Configured override",
        other => other,
    }
}

fn root_state_label(state: &str) -> &str {
    match state {
        "verified" => "Verified",
        "unavailable" => "Unavailable",
        "untrusted" => "Untrusted",
        other => other,
    }
}

fn git_state_label(state: &str) -> &str {
    match state {
        "clean" => "Clean",
        "changes" => "Uncommitted changes",
        "untracked" => "Untracked files",
        "ignored" => "Ignored files",
        "ignored-env" => "Ignored .env file",
        "locked" => "Locked in Git",
        "detached" => "Detached HEAD",
        "missing" => "Missing on disk",
        "not-checked" => "Not checked",
        "unknown" => "Unknown",
        other => other,
    }
}

fn value_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(|x| {
        x.as_u64()
            .or_else(|| x.as_str().and_then(|s| s.parse::<u64>().ok()))
    })
}

fn ownership_session_id(ownership: &Value) -> Option<ConversationId> {
    let status = ownership.get("status").and_then(Value::as_str)?;
    if status == "session" {
        value_u64(ownership, "sessionId")
    } else {
        None
    }
}

fn ownership_label(ownership: &Value) -> String {
    let Some(status) = ownership.get("status").and_then(Value::as_str) else {
        return "Ownership: unknown".to_string();
    };
    match status {
        "session" => {
            let sid = value_u64(ownership, "sessionId").unwrap_or(0);
            let archived = ownership
                .get("archived")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let state = if archived { "archived" } else { "active" };
            let who = ownership
                .get("ownerName")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|name| format!(" · {name}"))
                .unwrap_or_else(|| " · owner unknown".to_string());
            format!("Session #{sid} ({state}{who})")
        }
        "incomplete-removal" => {
            let sid = value_u64(ownership, "sessionId").unwrap_or(0);
            let title = ownership
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|t| format!(": {t}"))
                .unwrap_or_default();
            format!("Incomplete removal (session #{sid}{title})")
        }
        "pending-creation" => "Pending creation record".to_string(),
        _ => match ownership
            .get("hint")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            Some(hint) => format!("Ownership: unknown ({hint})"),
            None => "Ownership: unknown".to_string(),
        },
    }
}

fn branch_ownership_label(ownership: &Value) -> String {
    let Some(status) = ownership.get("status").and_then(Value::as_str) else {
        return "Ownership: unknown".to_string();
    };
    match status {
        "unknown" => "Ownership: unknown".to_string(),
        "session" => {
            let sid = value_u64(ownership, "sessionId").unwrap_or(0);
            let title = ownership
                .get("title")
                .and_then(Value::as_str)
                .map(non_empty_title)
                .unwrap_or("New session");
            let state = if ownership
                .get("archived")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                "archived"
            } else {
                "active"
            };
            format!("Session #{sid}: {title} ({state})")
        }
        _ => {
            let sid = value_u64(ownership, "sessionId").unwrap_or(0);
            let title = ownership
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|t| format!(": {t}"))
                .unwrap_or_default();
            format!("Removed session #{sid}{title}")
        }
    }
}

fn auto_preview_incomplete_note(preview: &AutoCleanupPreview) -> Option<String> {
    if !preview.truncated && !preview.timed_out {
        return None;
    }
    let checked = format!(
        "{} of {} archived worktrees",
        preview.evaluated_count, preview.total_candidates
    );
    if preview.timed_out {
        Some(format!(
            "Preview reached its time budget after checking {checked}; results are incomplete."
        ))
    } else {
        Some(format!(
            "Preview checked the first {checked}; remaining worktrees were not inspected."
        ))
    }
}

fn auto_outcome_summary(last: &Value, status: &AutoCleanupStatus) -> String {
    if let Some(err) = last
        .get("error")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return format!("Error: {err}");
    }
    let removed_len = last
        .get("removed")
        .and_then(Value::as_array)
        .map_or(0, Vec::len) as u64;
    let bytes_freed = last.get("bytesFreed").and_then(Value::as_u64).unwrap_or(0);
    let skipped_total = last.get("skippedTotal").and_then(Value::as_u64).unwrap_or(0);

    let mut parts = vec![format!(
        "removed {}{}, skipped {}.",
        plural(removed_len, "worktree", "worktrees"),
        if bytes_freed > 0 {
            format!(" ({})", format_bytes(bytes_freed as f64))
        } else {
            String::new()
        },
        skipped_total,
    )];

    if last
        .get("cancelled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        parts.push("Stopped early.".to_string());
    }

    let eval_count = last.get("evaluatedCount").and_then(Value::as_u64);
    let total_cand = last.get("totalCandidates").and_then(Value::as_u64);

    if last
        .get("timedOut")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        if let (Some(eval), Some(total)) = (eval_count, total_cand) {
            parts.push(format!(
                "Reached time budget after checking {eval} of {total} archived worktrees; later runs continue from here."
            ));
        } else {
            parts.push("Reached time budget; later runs continue from here.".to_string());
        }
    } else if last
        .get("truncated")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        if status.max_removals_per_sweep > 0
            && removed_len >= u64::from(status.max_removals_per_sweep)
        {
            parts.push(format!(
                "Reached per-run removal cap ({}); later runs continue from here.",
                status.max_removals_per_sweep
            ));
        } else if let (Some(eval), Some(total)) = (eval_count, total_cand) {
            parts.push(format!(
                "Checked {eval} of {total} archived worktrees; later runs continue from here."
            ));
        } else {
            parts.push("Reached per-run limit.".to_string());
        }
    }

    parts.join(" ")
}

fn extract_cleanup_ids(sessions: &[Value]) -> Vec<ConversationId> {
    sessions
        .iter()
        .filter_map(|v| value_u64(v, "id"))
        .collect()
}

// ---------------------------------------------------------------------------
// Accessible T-46 button / pill / section helpers for cleanup.rs
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn cleanup_button(
    key: impl Into<String>,
    label: &str,
    icon: Option<&'static Icon>,
    danger: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (bg, border, hover_bg, fg, icon_fg) = if danger {
        (t.err_soft, t.err.alpha(0.45), t.err.alpha(0.22), t.err, t.err)
    } else {
        (t.card, t.hair_strong, t.card_raised, t.text, t.muted)
    };
    let mut inner = row()
        .key(key.into())
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(hover_bg);
    if let Some(ic) = icon {
        inner = inner.child(icons::svg(ic, 13.0, icon_fg).a11y_hidden());
    }
    inner = inner.child(text(label).font(k.ty.small_medium).color(fg));
    sheet_button(inner, label, disabled, k, on_press)
}

fn cleanup_pill_toggle(
    key: impl Into<String>,
    label: &str,
    active: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let inner = row()
        .key(key.into())
        .px(10.0)
        .py(5.0)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.muted }),
        );
    if disabled {
        sheet_button(inner, label, true, k, |_| {})
    } else {
        sheet_toggle(inner, label, None, active, k, on_press)
    }
}

fn disclosure_toggle(
    key: impl Into<String>,
    label: &str,
    open: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let chevron = if open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };
    let inner = row()
        .key(key.into())
        .w_full()
        .px(8.0)
        .py(5.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_row)
        .fill(t.well)
        .hover_fill(k.c.hover)
        .child(icons::svg(chevron, 12.5, t.muted).a11y_hidden())
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(t.text)
                .grow(1.0)
                .flow(),
        );
    sheet_toggle(inner, label, None, open, k, on_toggle)
}

fn inline_error_box(key: impl Into<String>, message: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key(key.into())
        .w_full()
        .min_w(0.0)
        .padding(9.0)
        .radius(t.r_row)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .child(text(message).font(k.ty.small).color(t.err).flow())
}

fn inline_note_box(key: impl Into<String>, children: Vec<El>, t: &PocketTokens) -> El {
    let mut box_el = col()
        .key(key.into())
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(6.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair);
    for child in children {
        box_el = box_el.child(child);
    }
    box_el
}

fn section_card(key: impl Into<String>, title: &str, header_right: El, t: &PocketTokens, k: &Kit) -> El {
    col()
        .key(key.into())
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .flex_wrap()
                .child(
                    text(title)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .grow(1.0)
                        .flow(),
                )
                .child(header_right),
        )
}

fn status_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

// ---------------------------------------------------------------------------
// Section 1: Worktree Inventory
// ---------------------------------------------------------------------------

fn render_worktree_inventory_section(
    s: &DesktopState,
    now_ms: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let ui = &s.cleanup_ui;
    let scanning = ui.inventory_scanning;
    let removing_label = ui.inventory_removing_label.as_deref();
    let busy = scanning || removing_label.is_some();
    let has_inventory = ui.inventory.is_some();

    let scan_label = if scanning {
        "Scanning…"
    } else if has_inventory {
        "Refresh inventory"
    } else {
        "Scan worktrees"
    };
    let header_right = if !has_inventory && ui.inventory_error.is_some() {
        el()
    } else {
        cleanup_button(
            "cleanup-scan-worktree-inventory",
            scan_label,
            Some(&icons::BRANCH),
            false,
            busy,
            k,
            t,
            |st| {
                st.cleanup_ui.inventory_scanning = true;
                st.cleanup_ui.inventory_error = None;
                st.send_command(BackendCommand::CleanupWorktreeInventory);
            },
        )
    };

    let mut section =
        section_card("cleanup-worktree-inventory", "Worktree inventory", header_right, t, k)
        .child(
            text("Reconciles Pocket's managed worktree roots, session records, stale Git registrations, and retained Pocket branches across known local repositories on demand. Orphans, ambiguous entries, branches, and Git records are read-only and never deleted here.")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );

    if let Some(err) = ui.inventory_error.as_deref() {
        section = section.child(inline_error_box("cleanup-inv-error", err, k, t));
    }

    let Some(inv) = ui.inventory.as_ref() else {
        return section;
    };

    let unavailable_roots = inv
        .roots
        .iter()
        .filter(|r| r.get("state").and_then(Value::as_str) == Some("unavailable"))
        .count() as u64;
    let untrusted_roots = inv
        .roots
        .iter()
        .filter(|r| r.get("state").and_then(Value::as_str) == Some("untrusted"))
        .count() as u64;

    // Summary line
    let mut summary_parts = vec![
        format!(
            "{} ({} on disk)",
            plural(inv.summary.folder_count, "worktree entry", "worktree entries"),
            format_size(Some(inv.summary.total_disk_bytes), inv.summary.total_disk_bytes_truncated),
        ),
        if inv.summary.eligible_count > 0 {
            format!(
                "{} eligible ({})",
                inv.summary.eligible_count,
                format_size(Some(inv.summary.eligible_bytes), inv.summary.eligible_bytes_truncated),
            )
        } else {
            format!("{} eligible", inv.summary.eligible_count)
        },
        format!("{} protected", inv.summary.protected_count),
    ];
    let unowned_total = inv.summary.orphan_count.saturating_add(inv.summary.ambiguous_count);
    if unowned_total > 0 {
        summary_parts.push(format!("{unowned_total} unowned/ambiguous"));
    }
    if unavailable_roots > 0 {
        summary_parts.push(plural(
            unavailable_roots,
            "unavailable root",
            "unavailable roots",
        ));
    }
    if untrusted_roots > 0 {
        summary_parts.push(plural(untrusted_roots, "untrusted root", "untrusted roots"));
    }
    if inv.summary.stale_registration_count > 0 {
        summary_parts.push(plural(
            inv.summary.stale_registration_count,
            "stale Git record",
            "stale Git records",
        ));
    }
    if inv.summary.leftover_branch_count > 0 {
        summary_parts.push(plural(
            inv.summary.leftover_branch_count,
            "leftover branch",
            "leftover branches",
        ));
    }
    section = section.child(
        text(summary_parts.join(" · "))
            .font(k.ty.small_medium)
            .color(t.text)
            .flow(),
    );

    // Managed worktree roots disclosure
    if !inv.roots.is_empty() {
        let roots_open = ui
            .roots_open
            .unwrap_or(unavailable_roots > 0 || untrusted_roots > 0 || inv.roots.len() > 1);
        let mut roots_title = format!("Managed worktree roots ({}", inv.roots.len());
        if unavailable_roots > 0 {
            roots_title.push_str(&format!(" · {unavailable_roots} unavailable"));
        }
        if untrusted_roots > 0 {
            roots_title.push_str(&format!(" · {untrusted_roots} untrusted"));
        }
        roots_title.push(')');

        let next_open = !roots_open;
        let mut roots_col = col()
            .key("cleanup-inv-roots")
            .w_full()
            .min_w(0.0)
            .gap(5.0)
            .child(disclosure_toggle(
                "cleanup-inv-roots-toggle",
                &roots_title,
                roots_open,
                k,
                t,
                move |st| {
                    st.cleanup_ui.roots_open = Some(next_open);
                },
            ));

        if roots_open {
            for (idx, root) in inv.roots.iter().enumerate() {
                let kind = root.get("kind").and_then(Value::as_str).unwrap_or("root");
                let state = root
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("unavailable");
                let path = root.get("path").and_then(Value::as_str).unwrap_or("");
                let folder_count = root.get("folderCount").and_then(Value::as_u64).unwrap_or(0);
                let reason = root
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("Drive or folder is currently unavailable.");

                let (pill_fg, pill_bg) = match state {
                    "verified" => (t.ok, t.ok_soft),
                    "unavailable" => (t.warn, t.warn_soft),
                    _ => (t.err, t.err_soft),
                };
                let detail = if state == "verified" {
                    plural(folder_count, "entry", "entries")
                } else {
                    reason.to_string()
                };

                roots_col = roots_col.child(
                    col()
                        .key(format!("cleanup-inv-root-{idx}"))
                        .w_full()
                        .min_w(0.0)
                        .px(9.0)
                        .py(6.0)
                        .gap(3.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(root_kind_label(kind))
                                        .font(k.ty.small_medium)
                                        .color(t.text)
                                        .grow(1.0)
                                        .flow(),
                                )
                                .child(status_pill(root_state_label(state), pill_fg, pill_bg, k, t)),
                        )
                        .child(text(path).font(k.ty.mono).color(t.muted).flow())
                        .child(text(detail).font(k.ty.small).color(t.muted).flow()),
                );
            }
        }
        section = section.child(roots_col);
    }

    // Limit notes & errors
    let mut limit_notes: Vec<String> = Vec::new();
    if inv.limits.timed_out {
        limit_notes.push("Scan reached its time budget; some items may be incomplete.".to_string());
    }
    if inv.limits.truncated_entries {
        limit_notes.push(format!(
            "Listed the first {} entries across managed worktree roots.",
            inv.limits.max_entries
        ));
    }
    if inv.limits.truncated_repos {
        limit_notes.push(format!(
            "Inspected the first {} known local repositories.",
            inv.limits.max_repos
        ));
    }
    if inv.limits.truncated_branches {
        limit_notes.push(format!(
            "Listed up to {} Pocket branches per repository.",
            inv.limits.max_branches_per_repo
        ));
    }
    if inv.limits.truncated_sizes {
        limit_notes.push(
            "One or more size estimates hit the file-count or time limit (marked with ≥)."
                .to_string(),
        );
    }
    if !limit_notes.is_empty() || !inv.errors.is_empty() {
        let mut note_children = Vec::new();
        for (idx, note) in limit_notes.iter().enumerate() {
            note_children.push(
                text(note.as_str())
                    .key(format!("cleanup-inv-lim-{idx}"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
        for (idx, err) in inv.errors.iter().enumerate() {
            note_children.push(
                text(err.as_str())
                    .key(format!("cleanup-inv-scan-err-{idx}"))
                    .font(k.ty.small)
                    .color(t.err)
                    .flow(),
            );
        }
        section = section.child(inline_note_box("cleanup-inv-notes", note_children, t));
    }

    // Bulk remove eligible worktrees button (when > 1 eligible session worktree)
    let eligible_session_ids: Vec<ConversationId> = inv
        .folders
        .iter()
        .filter(|item| item.eligible_for_removal)
        .filter_map(|item| ownership_session_id(&item.ownership))
        .collect();
    if eligible_session_ids.len() > 1 {
        let bulk_label = if removing_label == Some("all") {
            "Removing…".to_string()
        } else {
            format!(
                "Remove {}",
                plural(
                    eligible_session_ids.len() as u64,
                    "eligible worktree",
                    "eligible worktrees",
                )
            )
        };
        let older_days = age_request(s);
        let ids_bulk = eligible_session_ids.clone();
        section = section.child(
            row().w_full().flex_wrap().gap(6.0).child(cleanup_button(
                "cleanup-inv-remove-all",
                &bulk_label,
                Some(&icons::TRASH),
                false,
                busy,
                k,
                t,
                move |st| {
                    st.cleanup_ui.inventory_removing_label = Some("all".to_string());
                    st.cleanup_ui.inventory_error = None;
                    st.send_command(BackendCommand::CleanupInventoryRemoveWorktrees {
                        ids: ids_bulk.clone(),
                        older_than_days: older_days,
                    });
                },
            )),
        );
    }

    // Worktree folder entries list
    if inv.folders.is_empty() {
        section = section.child(
            text("No worktree folders found across available managed worktree roots.")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    } else {
        let mut list = col().key("cleanup-inv-folders").w_full().min_w(0.0).gap(6.0);
        let older_days = age_request(s);
        for (idx, item) in inv.folders.iter().enumerate() {
            let session_id = ownership_session_id(&item.ownership);
            let is_session = session_id.is_some();
            let title = if is_session {
                item.ownership
                    .get("title")
                    .and_then(Value::as_str)
                    .map(non_empty_title)
                    .unwrap_or("New session")
            } else {
                non_empty_title(&item.name)
            };
            let (state_text, state_fg, state_bg) = if item.eligible_for_removal {
                ("Eligible", t.ok, t.ok_soft)
            } else if item.kind == "orphan" {
                ("Unowned", t.warn, t.warn_soft)
            } else if item.kind == "ambiguous" {
                ("Ambiguous", t.warn, t.warn_soft)
            } else {
                ("Protected", t.muted, t.well)
            };

            let activity_suffix = match item.last_activity_source.as_str() {
                "session" => " (session)",
                "folder-mtime" => " (folder)",
                _ => "",
            };
            let meta_line = format!(
                "{} · Activity: {}{} · Space: {} · Git: {}",
                ownership_label(&item.ownership),
                format_age_ms(item.last_activity_at, now_ms),
                activity_suffix,
                format_size(item.bytes, item.bytes_truncated),
                git_state_label(&item.git_state),
            );
            let reason_line = if item.eligible_for_removal {
                "Eligible for safe worktree removal (keeps session, history, and branch)."
            } else {
                item.protected_reason
                    .as_deref()
                    .filter(|r| !r.trim().is_empty())
                    .unwrap_or("Protected — manual review required.")
            };

            let mut item_card = col()
                .key(format!("cleanup-inv-item-{idx}-{}", item.path))
                .w_full()
                .min_w(0.0)
                .padding(9.0)
                .gap(4.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(
                    1.0,
                    if item.eligible_for_removal {
                        t.ok.alpha(0.4)
                    } else {
                        t.hair
                    },
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .justify_between()
                        .child(
                            text(title)
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .grow(1.0)
                                .flow(),
                        )
                        .child(status_pill(state_text, state_fg, state_bg, k, t)),
                )
                .child(text(meta_line).font(k.ty.small).color(t.muted).flow());

            if let Some(branch) = item.branch.as_deref().filter(|b| !b.trim().is_empty()) {
                item_card = item_card.child(text(branch).font(k.ty.mono).color(t.muted).flow());
            }

            item_card = item_card.child(text(reason_line).font(k.ty.small).color(t.muted).flow());

            if let Some(sid) = session_id {
                let mut actions = row().w_full().flex_wrap().gap(6.0).pt(2.0);
                if item.eligible_for_removal {
                    let sid_str = sid.to_string();
                    let rm_label = if removing_label == Some(sid_str.as_str()) {
                        "Removing…"
                    } else {
                        "Remove worktree"
                    };
                    let sid_label_move = sid_str.clone();
                    actions = actions.child(cleanup_button(
                        format!("cleanup-inv-rm-{sid}"),
                        rm_label,
                        Some(&icons::TRASH),
                        false,
                        busy,
                        k,
                        t,
                        move |st| {
                            st.cleanup_ui.inventory_removing_label = Some(sid_label_move.clone());
                            st.cleanup_ui.inventory_error = None;
                            st.send_command(BackendCommand::CleanupInventoryRemoveWorktrees {
                                ids: vec![sid],
                                older_than_days: older_days,
                            });
                        },
                    ));
                }
                actions = actions.child(cleanup_button(
                    format!("cleanup-inv-open-{sid}"),
                    "Open session",
                    Some(&icons::EXTERNAL),
                    false,
                    busy,
                    k,
                    t,
                    move |st| {
                        close_parity_overlay(st);
                        st.select_session(sid);
                    },
                ));
                item_card = item_card.child(actions);
            }

            list = list.child(item_card);
        }
        section = section.child(list);
    }

    // Stale Git registrations disclosure
    if !inv.stale_registrations.is_empty() {
        let open = ui.stale_registrations_open;
        let label = format!("Stale Git registrations ({})", inv.stale_registrations.len());
        let mut stale_col = col()
            .key("cleanup-inv-stale")
            .w_full()
            .min_w(0.0)
            .gap(5.0)
            .child(disclosure_toggle(
                "cleanup-inv-stale-toggle",
                &label,
                open,
                k,
                t,
                |st| {
                    st.cleanup_ui.stale_registrations_open =
                        !st.cleanup_ui.stale_registrations_open;
                },
            ));
        if open {
            stale_col = stale_col.child(
                text("Read-only Git metadata from known local repositories. Pocket never prunes Git worktree records automatically.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
            for (idx, entry) in inv.stale_registrations.iter().enumerate() {
                let own_desc = if entry.ownership.as_str() == Some("unknown")
                    || entry.ownership.is_null()
                {
                    "Ownership: unknown".to_string()
                } else {
                    let sid = value_u64(&entry.ownership, "sessionId").unwrap_or(0);
                    let title = entry
                        .ownership
                        .get("title")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(|t| format!(" ({t})"))
                        .unwrap_or_default();
                    format!("Session #{sid}{title}")
                };
                let meta = format!(
                    "{}{} · {}",
                    entry.repo_path,
                    entry
                        .branch
                        .as_deref()
                        .filter(|b| !b.is_empty())
                        .map(|b| format!(" · {b}"))
                        .unwrap_or_default(),
                    own_desc,
                );
                stale_col = stale_col.child(
                    col()
                        .key(format!("cleanup-inv-stale-{idx}"))
                        .w_full()
                        .min_w(0.0)
                        .px(9.0)
                        .py(6.0)
                        .gap(2.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(text(&entry.path).font(k.ty.mono).color(t.text).flow())
                        .child(text(meta).font(k.ty.small).color(t.muted).flow())
                        .child(text(&entry.detail).font(k.ty.small).color(t.muted).flow()),
                );
            }
        }
        section = section.child(stale_col);
    }

    // Retained Pocket branches disclosure
    if !inv.branches.is_empty() {
        let open = ui.retained_branches_open;
        let label = format!(
            "Pocket branches in known repos ({} total · {} without worktree)",
            inv.branches.len(),
            inv.summary.leftover_branch_count,
        );
        let mut branches_col = col()
            .key("cleanup-inv-branches")
            .w_full()
            .min_w(0.0)
            .gap(5.0)
            .child(disclosure_toggle(
                "cleanup-inv-branches-toggle",
                &label,
                open,
                k,
                t,
                |st| {
                    st.cleanup_ui.retained_branches_open = !st.cleanup_ui.retained_branches_open;
                },
            ));
        if open {
            branches_col = branches_col.child(
                text("Branches are kept by default so commits are never lost. Review and delete unneeded branches manually with git.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
            for (idx, entry) in inv.branches.iter().enumerate() {
                let state_desc = match entry.state.as_str() {
                    "active-worktree" => "Checked out",
                    "retained" => "Retained",
                    _ => "Checkout status unknown",
                };
                let meta = format!(
                    "{} · {} · Commit: {} · {}",
                    entry.repo_path,
                    entry.commit,
                    format_age_ms(entry.last_commit_at, now_ms),
                    state_desc,
                );
                branches_col = branches_col.child(
                    col()
                        .key(format!("cleanup-inv-branch-{idx}"))
                        .w_full()
                        .min_w(0.0)
                        .px(9.0)
                        .py(6.0)
                        .gap(2.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(text(&entry.branch).font(k.ty.mono).color(t.text).flow())
                        .child(text(meta).font(k.ty.small).color(t.muted).flow())
                        .child(
                            text(branch_ownership_label(&entry.ownership))
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        ),
                );
            }
        }
        section = section.child(branches_col);
    }

    section
}

// ---------------------------------------------------------------------------
// Section 2: Automatic Worktree Cleanup
// ---------------------------------------------------------------------------

fn render_auto_cleanup_section(s: &DesktopState, now_ms: u64, k: &Kit, t: &PocketTokens) -> El {
    let ui = &s.cleanup_ui;
    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
    let busy = ui.auto_loading_status || ui.auto_loading_preview || ui.auto_saving;

    let Some(status) = ui.auto_status.as_ref() else {
        let load_label = if ui.auto_loading_status {
            "Loading…"
        } else {
            "Load status"
        };
        let header_right = if ui.auto_error.is_some() {
            el()
        } else {
            cleanup_button(
                "cleanup-auto-load",
                load_label,
                Some(&icons::RELOAD),
                false,
                busy,
                k,
                t,
                |st| {
                    st.cleanup_ui.auto_loading_status = true;
                    st.cleanup_ui.auto_error = None;
                    st.send_command(BackendCommand::CleanupAutoStatus);
                },
            )
        };
        let mut sec = section_card(
            "cleanup-auto-section",
            "Automatic worktree cleanup",
            header_right,
            t,
            k,
        )
        .child(
            text("Periodically removes only clean, Pocket-owned worktrees of archived sessions that stay idle past the threshold. Load status to inspect or configure.")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
        if let Some(err) = ui.auto_error.as_deref() {
            sec = sec.child(inline_error_box("cleanup-auto-error", err, k, t));
        }
        return sec;
    };

    let enabled = status.config.enabled;
    let configured_days = if status.config.idle_days > 0 {
        status.config.idle_days
    } else {
        30
    };
    let selected_days = if ui.auto_selected_days > 0 {
        ui.auto_selected_days
    } else {
        configured_days
    };

    let pill_label = if enabled {
        format!("On · {configured_days}d")
    } else {
        "Off".to_string()
    };
    let (pill_fg, pill_bg) = if enabled {
        (t.ok, t.ok_soft)
    } else {
        (t.muted, t.well)
    };

    let mut section = section_card(
        "cleanup-auto-section",
        "Automatic worktree cleanup",
        status_pill(&pill_label, pill_fg, pill_bg, k, t),
        t,
        k,
    )
    .child(
        text("Disabled by default. When enabled, Pocket periodically removes only clean, Pocket-owned worktrees of your archived sessions that have been idle for at least the chosen threshold, with no uncommitted, untracked, or ignored files, no Git locks, no shared sessions, and no live or linked activity. Sessions, transcripts, and Git branches stay. Orphans, other users' work, and Git records are never touched.")
            .font(k.ty.small)
            .color(t.muted)
            .flow(),
    );

    if is_owner {
        // Idle threshold segmented pills
        let auto_ages: &[(&str, u32)] = &[
            ("14 days", 14),
            ("30 days", 30),
            ("60 days", 60),
            ("90 days", 90),
        ];
        let mut age_row = row()
            .key("cleanup-auto-ages")
            .w_full()
            .flex_wrap()
            .gap(6.0)
            .items_center()
            .child(text("Idle threshold").font(k.ty.small_medium).color(t.muted));

        for &(lbl, days) in auto_ages {
            age_row = age_row.child(cleanup_pill_toggle(
                format!("cleanup-auto-age-{days}"),
                lbl,
                selected_days == days,
                busy,
                k,
                t,
                move |st| {
                    st.cleanup_ui.auto_selected_days = days;
                    st.cleanup_ui.auto_preview = None;
                    st.cleanup_ui.auto_confirm_enable = false;
                    st.cleanup_ui.auto_error = None;
                    let currently_enabled = st
                        .cleanup_ui
                        .auto_status
                        .as_ref()
                        .is_some_and(|s| s.config.enabled);
                    if currently_enabled {
                        st.cleanup_ui.auto_saving = true;
                        st.send_command(BackendCommand::CleanupAutoConfig {
                            enabled: None,
                            idle_days: Some(days),
                        });
                    }
                },
            ));
        }
        section = section.child(age_row);

        if enabled {
            section = section
                .child(
                    text(format!(
                        "Automatic cleanup is on (idle ≥ {configured_days} days, up to {} worktrees per run). Disable anytime below or by turning off Session cleanup in Extensions.",
                        status.max_removals_per_sweep
                    ))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
                )
                .child(
                    row()
                        .key("cleanup-auto-actions-on")
                        .w_full()
                        .flex_wrap()
                        .gap(6.0)
                        .child(cleanup_button(
                            "cleanup-auto-preview-btn",
                            if ui.auto_loading_preview {
                                "Checking…"
                            } else {
                                "Preview scope"
                            },
                            Some(&icons::EYE),
                            false,
                            busy,
                            k,
                            t,
                            move |st| {
                                st.cleanup_ui.auto_loading_preview = true;
                                st.cleanup_ui.auto_error = None;
                                st.send_command(BackendCommand::CleanupAutoPreview {
                                    idle_days: Some(selected_days),
                                    open_confirm: false,
                                });
                            },
                        ))
                        .child(cleanup_button(
                            "cleanup-auto-disable-btn",
                            if ui.auto_saving {
                                "Saving…"
                            } else {
                                "Disable automatic cleanup"
                            },
                            None,
                            false,
                            busy,
                            k,
                            t,
                            |st| {
                                st.cleanup_ui.auto_saving = true;
                                st.cleanup_ui.auto_error = None;
                                st.send_command(BackendCommand::CleanupAutoConfig {
                                    enabled: Some(false),
                                    idle_days: None,
                                });
                            },
                        )),
                );
        } else if ui.auto_confirm_enable {
            let enable_label = if ui.auto_saving {
                "Enabling…".to_string()
            } else {
                format!("Enable ({selected_days} days)")
            };
            section = section.child(inline_note_box(
                "cleanup-auto-confirm-box",
                vec![
                    text(format!(
                        "Review scope before enabling (idle ≥ {selected_days} days):"
                    ))
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .flow(),
                    text("Only clean worktrees owned by your archived sessions will be removed. Sessions, transcripts, and Git branches stay. You can turn this off anytime in Clean up archived sessions or in Extensions.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(6.0)
                        .child(cleanup_button(
                            "cleanup-auto-confirm-cancel",
                            "Cancel",
                            None,
                            false,
                            busy,
                            k,
                            t,
                            |st| {
                                st.cleanup_ui.auto_confirm_enable = false;
                            },
                        ))
                        .child(cleanup_button(
                            "cleanup-auto-confirm-enable",
                            &enable_label,
                            Some(&icons::CHECK),
                            false,
                            busy,
                            k,
                            t,
                            move |st| {
                                st.cleanup_ui.auto_saving = true;
                                st.cleanup_ui.auto_error = None;
                                st.send_command(BackendCommand::CleanupAutoConfig {
                                    enabled: Some(true),
                                    idle_days: Some(selected_days),
                                });
                            },
                        )),
                ],
                t,
            ));
        } else {
            section = section.child(
                row()
                    .key("cleanup-auto-actions-off")
                    .w_full()
                    .flex_wrap()
                    .gap(6.0)
                    .child(cleanup_button(
                        "cleanup-auto-preview-btn",
                        if ui.auto_loading_preview {
                            "Checking…"
                        } else {
                            "Preview scope"
                        },
                        Some(&icons::EYE),
                        false,
                        busy,
                        k,
                        t,
                        move |st| {
                            st.cleanup_ui.auto_loading_preview = true;
                            st.cleanup_ui.auto_error = None;
                            st.send_command(BackendCommand::CleanupAutoPreview {
                                idle_days: Some(selected_days),
                                open_confirm: false,
                            });
                        },
                    ))
                    .child(cleanup_button(
                        "cleanup-auto-start-enable-btn",
                        if ui.auto_loading_preview {
                            "Loading preview…"
                        } else {
                            "Enable automatic cleanup…"
                        },
                        Some(&icons::CLOCK),
                        false,
                        busy,
                        k,
                        t,
                        move |st| {
                            st.cleanup_ui.auto_loading_preview = true;
                            st.cleanup_ui.auto_error = None;
                            st.send_command(BackendCommand::CleanupAutoPreview {
                                idle_days: Some(selected_days),
                                open_confirm: true,
                            });
                        },
                    )),
            );
        }
    } else {
        let ro_line = if enabled {
            format!(
                "Automatic cleanup is on (idle ≥ {configured_days} days, up to {} worktrees per run). Only the owner can change automatic worktree cleanup settings.",
                status.max_removals_per_sweep
            )
        } else {
            "Automatic cleanup is off. Only the owner can change automatic worktree cleanup settings."
                .to_string()
        };
        section = section.child(text(ro_line).font(k.ty.small).color(t.muted).flow());
    }

    // Preview results card
    if let Some(preview) = ui.auto_preview.as_ref() {
        let mut preview_children: Vec<El> = Vec::new();
        let size_note = if !preview.eligible.is_empty() {
            format!(
                " ({})",
                format_size(Some(preview.estimated_bytes), preview.bytes_truncated)
            )
        } else {
            String::new()
        };
        preview_children.push(
            text(format!(
                "Preview ({}d): {} would qualify now{} · {} skipped.",
                preview.idle_days,
                plural(
                    preview.eligible.len() as u64,
                    "archived worktree",
                    "archived worktrees",
                ),
                size_note,
                preview.skipped_total,
            ))
            .font(k.ty.small_medium)
            .color(t.text)
            .flow(),
        );
        if let Some(note) = auto_preview_incomplete_note(preview) {
            preview_children.push(text(note).font(k.ty.small).color(t.warn).flow());
        }
        if !preview.eligible.is_empty() {
            let mut eligible_list = col()
                .key("cleanup-auto-preview-eligible")
                .w_full()
                .min_w(0.0)
                .gap(4.0);
            for (idx, item) in preview.eligible.iter().take(12).enumerate() {
                let meta = format!(
                    "{} · {}",
                    format_age_ms(Some(item.updated_at), now_ms),
                    format_size(Some(item.bytes), item.bytes_truncated),
                );
                eligible_list = eligible_list.child(
                    row()
                        .key(format!("cleanup-auto-elig-{idx}-{}", item.session_id))
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .justify_between()
                        .px(8.0)
                        .py(5.0)
                        .radius(t.r_row)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text(non_empty_title(&item.title))
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .grow(1.0)
                                .flow(),
                        )
                        .child(text(meta).font(k.ty.small).color(t.muted)),
                );
            }
            preview_children.push(eligible_list);
        }
        if !preview.skipped.is_empty() {
            let open = ui.auto_preview_skipped_open;
            let skip_label = format!("Skipped archived worktrees ({})", preview.skipped_total);
            let mut skip_col = col()
                .key("cleanup-auto-preview-skipped")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(disclosure_toggle(
                    "cleanup-auto-preview-skipped-toggle",
                    &skip_label,
                    open,
                    k,
                    t,
                    |st| {
                        st.cleanup_ui.auto_preview_skipped_open =
                            !st.cleanup_ui.auto_preview_skipped_open;
                    },
                ));
            if open {
                for (idx, item) in preview.skipped.iter().enumerate() {
                    skip_col = skip_col.child(
                        col()
                            .key(format!("cleanup-auto-skip-{idx}-{}", item.session_id))
                            .w_full()
                            .min_w(0.0)
                            .px(8.0)
                            .py(5.0)
                            .gap(2.0)
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .child(
                                text(non_empty_title(&item.title))
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .flow(),
                            )
                            .child(text(&item.reason).font(k.ty.small).color(t.muted).flow()),
                    );
                }
            }
            preview_children.push(skip_col);
        }
        section = section.child(inline_note_box(
            "cleanup-auto-preview-box",
            preview_children,
            t,
        ));
    }

    // Last automatic run outcome
    if let Some(last) = status.last_outcome.as_ref().filter(|v| !v.is_null()) {
        let ran_at = value_u64(last, "ranAt");
        let summary_line = format!(
            "Last automatic run ({}): {}",
            format_age_ms(ran_at, now_ms),
            auto_outcome_summary(last, status),
        );
        let mut out_children = vec![text(summary_line).font(k.ty.small).color(t.text).flow()];
        let skipped = last
            .get("skipped")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if !skipped.is_empty() {
            let skipped_total = last
                .get("skippedTotal")
                .and_then(Value::as_u64)
                .unwrap_or(skipped.len() as u64);
            let open = ui.auto_outcome_skipped_open;
            let skip_label = format!("Skipped reasons ({skipped_total})");
            let mut skip_col = col()
                .key("cleanup-auto-outcome-skipped")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(disclosure_toggle(
                    "cleanup-auto-outcome-skipped-toggle",
                    &skip_label,
                    open,
                    k,
                    t,
                    |st| {
                        st.cleanup_ui.auto_outcome_skipped_open =
                            !st.cleanup_ui.auto_outcome_skipped_open;
                    },
                ));
            if open {
                for (idx, item) in skipped.iter().enumerate() {
                    let title = item
                        .get("title")
                        .and_then(Value::as_str)
                        .map(non_empty_title)
                        .unwrap_or("New session");
                    let reason = item
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("Skipped");
                    skip_col = skip_col.child(
                        col()
                            .key(format!("cleanup-auto-out-skip-{idx}"))
                            .w_full()
                            .min_w(0.0)
                            .px(8.0)
                            .py(5.0)
                            .gap(2.0)
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .child(text(title).font(k.ty.small_medium).color(t.text).flow())
                            .child(text(reason).font(k.ty.small).color(t.muted).flow()),
                    );
                }
            }
            out_children.push(skip_col);
        }
        section = section.child(inline_note_box("cleanup-auto-outcome-box", out_children, t));
    }

    if let Some(err) = ui.auto_error.as_deref() {
        section = section.child(inline_error_box("cleanup-auto-error", err, k, t));
    }

    section
}

// ---------------------------------------------------------------------------
// Section 3: Database & Purge Scheduling
// ---------------------------------------------------------------------------

fn render_database_purge_section(
    s: &DesktopState,
    now_ms: u64,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let ui = &s.cleanup_ui;
    let storage = s
        .cleanup_plan
        .as_ref()
        .map(|p| &p.storage)
        .filter(|v| v.is_object());

    let scheduled_purge = ui.scheduled_purge.clone().or_else(|| {
        storage
            .and_then(|st| st.get("scheduledPurge"))
            .filter(|v| !v.is_null())
            .and_then(|v| serde_json::from_value::<ScheduledPurge>(v.clone()).ok())
    });

    if storage.is_none() && scheduled_purge.is_none() {
        return None;
    }

    let file_bytes = storage
        .and_then(|st| st.get("fileBytes").and_then(Value::as_u64))
        .unwrap_or(0);
    let pending_purge = storage
        .and_then(|st| st.get("pendingPurge").and_then(Value::as_u64))
        .unwrap_or(0);
    let retained_by_forks = storage
        .and_then(|st| st.get("retainedByForks").and_then(Value::as_u64))
        .unwrap_or(0);
    let free_bytes = storage
        .and_then(|st| st.get("freeBytes").and_then(Value::as_u64))
        .unwrap_or(0);
    let large_database = storage
        .and_then(|st| st.get("largeDatabase").and_then(Value::as_bool))
        .unwrap_or(false);
    let estimated_compact_bytes = storage
        .and_then(|st| st.get("estimatedCompactBytes").and_then(Value::as_u64))
        .unwrap_or(0);
    let available_bytes = storage
        .and_then(|st| st.get("availableBytes").and_then(Value::as_u64))
        .unwrap_or(0);
    let low_space = available_bytes > 0
        && estimated_compact_bytes > 0
        && available_bytes < estimated_compact_bytes;

    let badge = if scheduled_purge.is_some() {
        status_pill("Purge scheduled", t.warn, t.warn_soft, k, t)
    } else {
        el()
    };

    let mut section = section_card("cleanup-database-section", "Database", badge, t, k);

    let mut db_parts = vec![format!(
        "Database size: {}.",
        format_bytes(file_bytes as f64)
    )];
    if pending_purge > 0 {
        db_parts.push(format!(
            "{} waiting to be purged.",
            plural(pending_purge, "removed session", "removed sessions"),
        ));
    }
    if retained_by_forks > 0 {
        db_parts.push(format!(
            "{} kept for live forks.",
            plural(retained_by_forks, "removed session", "removed sessions"),
        ));
    }
    if free_bytes > 0 {
        db_parts.push(format!(
            "{} of free space can be reclaimed.",
            format_bytes(free_bytes as f64),
        ));
    }
    section = section.child(text(db_parts.join(" ")).font(k.ty.small).color(t.muted).flow());

    // Last startup purge summary
    if let Some(last_purge) = storage
        .and_then(|st| st.get("lastPurge"))
        .filter(|v| v.is_object())
    {
        let last_line = if let Some(err) = last_purge
            .get("error")
            .and_then(Value::as_str)
            .filter(|e| !e.trim().is_empty())
        {
            format!("Last startup purge reported an error: {err}")
        } else {
            let purged = last_purge
                .get("purgedSessions")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let freed = last_purge
                .get("freedBytes")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            format!(
                "Last startup purge: {} purged{}.",
                plural(purged, "session", "sessions"),
                if freed > 0 {
                    format!(", {} freed", format_bytes(freed as f64))
                } else {
                    String::new()
                },
            )
        };
        section = section.child(text(last_line).font(k.ty.small).color(t.muted).flow());
    }

    let older_days = age_request(s);
    let busy = ui.purge_busy;

    if let Some(sched) = scheduled_purge {
        let mut sched_children = vec![
            text(format!(
                "Scheduled for next restart: {}{}.",
                plural(sched.sessions, "session", "sessions"),
                if sched.compact {
                    " + database compaction"
                } else {
                    ""
                },
            ))
            .font(k.ty.small_medium)
            .color(t.text)
            .flow(),
            text("Runs on next server restart. Open Menu → Restart server to run it.")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        ];
        if sched.requested_at > 0 {
            sched_children.push(
                text(format!(
                    "Requested {}",
                    format_age_ms(Some(sched.requested_at), now_ms)
                ))
                .font(k.ty.small)
                .color(t.faint)
                .flow(),
            );
        }
        sched_children.push(
            row().w_full().flex_wrap().gap(6.0).child(cleanup_button(
                "cleanup-purge-cancel",
                if busy {
                    "Cancelling…"
                } else {
                    "Cancel scheduled purge"
                },
                Some(&icons::CLOSE),
                false,
                busy,
                k,
                t,
                move |st| {
                    st.cleanup_ui.purge_busy = true;
                    st.cleanup_ui.purge_error = None;
                    st.send_command(BackendCommand::CleanupCancelPurge {
                        older_than_days: older_days,
                    });
                },
            )),
        );
        section = section.child(inline_note_box("cleanup-purge-scheduled-box", sched_children, t));
    } else {
        if large_database {
            let avail_note = if available_bytes > 0 {
                format!(" ({} available)", format_bytes(available_bytes as f64))
            } else {
                String::new()
            };
            section = section.child(
                text(format!(
                    "Compacting needs ~{} free disk space{avail_note} and slows the next startup. Purging alone is fast and reuses space automatically.",
                    format_bytes(estimated_compact_bytes as f64),
                ))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
            );
        }
        if low_space {
            section = section.child(
                text("Not enough free disk space right now to run a full compaction safely.")
                    .font(k.ty.small)
                    .color(t.warn)
                    .flow(),
            );
        }
        if ui.purge_confirm_compact {
            section = section.child(
                row()
                    .key("cleanup-purge-confirm-row")
                    .w_full()
                    .flex_wrap()
                    .gap(6.0)
                    .child(cleanup_button(
                        "cleanup-purge-confirm-cancel",
                        "Cancel",
                        None,
                        false,
                        busy,
                        k,
                        t,
                        |st| {
                            st.cleanup_ui.purge_confirm_compact = false;
                        },
                    ))
                    .child(cleanup_button(
                        "cleanup-purge-confirm-compact",
                        if busy {
                            "Scheduling…"
                        } else {
                            "Schedule compaction on restart"
                        },
                        Some(&icons::COMPACT),
                        true,
                        busy || low_space,
                        k,
                        t,
                        move |st| {
                            st.cleanup_ui.purge_busy = true;
                            st.cleanup_ui.purge_confirm_compact = false;
                            st.cleanup_ui.purge_error = None;
                            st.send_command(BackendCommand::CleanupSchedulePurge {
                                compact: true,
                                older_than_days: older_days,
                            });
                        },
                    )),
            );
        } else {
            let mut btn_row = row().key("cleanup-purge-actions").w_full().flex_wrap().gap(6.0);
            if pending_purge > 0 {
                btn_row = btn_row.child(cleanup_button(
                    "cleanup-purge-only",
                    if busy {
                        "Scheduling…"
                    } else {
                        "Purge on next restart"
                    },
                    Some(&icons::CLOCK),
                    false,
                    busy,
                    k,
                    t,
                    move |st| {
                        st.cleanup_ui.purge_busy = true;
                        st.cleanup_ui.purge_error = None;
                        st.send_command(BackendCommand::CleanupSchedulePurge {
                            compact: false,
                            older_than_days: older_days,
                        });
                    },
                ));
            }
            let compact_label = if busy {
                "Scheduling…"
            } else if pending_purge > 0 {
                "Purge & compact on next restart"
            } else {
                "Compact on next restart"
            };
            btn_row = btn_row.child(cleanup_button(
                "cleanup-purge-compact",
                compact_label,
                Some(&icons::COMPACT),
                false,
                busy || low_space,
                k,
                t,
                move |st| {
                    if large_database {
                        st.cleanup_ui.purge_confirm_compact = true;
                    } else {
                        st.cleanup_ui.purge_busy = true;
                        st.cleanup_ui.purge_error = None;
                        st.send_command(BackendCommand::CleanupSchedulePurge {
                            compact: true,
                            older_than_days: older_days,
                        });
                    }
                },
            ));
            section = section.child(btn_row);
        }
    }

    if let Some(err) = ui.purge_error.as_deref() {
        section = section.child(inline_error_box("cleanup-purge-error", err, k, t));
    }

    Some(section)
}

// ---------------------------------------------------------------------------
// Main Modal Entrypoint
// ---------------------------------------------------------------------------

pub(super) fn push_session_cleanup(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let now_ms = cleanup_clock_now_ms(s);
    let plan_error = s.cleanup_ui.plan_error.as_deref();
    let header = parity_modal_header(
        &icons::TRASH,
        t.err,
        "Clean up Archived Sessions",
        Some("Reclaim disk space and remove stale git worktrees."),
        k,
    );

    let age_days = s.cleanup_age_days;
    let age_options: &[(&str, u32)] = &[("Any", 0), ("7d", 7), ("30d", 30), ("90d", 90)];
    let mut age_row = row()
        .w_full()
        .flex_wrap()
        .px(16.0)
        .py(10.0)
        .gap(6.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text("Older than").font(k.ty.small_medium).color(t.muted));

    for &(lbl, days) in age_options {
        age_row = age_row.child(cleanup_pill_toggle(
            format!("cleanup-age-{days}"),
            lbl,
            age_days == days,
            false,
            k,
            t,
            move |st| {
                st.cleanup_age_days = days;
                st.cleanup_plan = None;
                st.cleanup_ui.plan_error = None;
                st.send_command(BackendCommand::CleanupPlan {
                    ids: None,
                    older_than_days: age_request(st),
                });
            },
        ));
    }

    let mut body = col().w_full().min_w(0.0).padding(16.0).gap(12.0);
    let mut planned_ids: Vec<ConversationId> = Vec::new();

    if let Some(err) = plan_error {
        body = body.child(inline_error_box("cleanup-plan-error", err, k, t));
    } else if let Some(plan) = s.cleanup_plan.as_ref() {
        planned_ids = extract_cleanup_ids(&plan.sessions);
        let sess_count = plan.sessions.len();
        let wt_count = plan
            .sessions
            .iter()
            .filter(|v| v.get("worktree").is_some_and(|w| !w.is_null()))
            .count();
        let total_bytes = plan
            .storage
            .get("totalBytes")
            .or_else(|| plan.storage.get("bytes"))
            .or_else(|| plan.storage.get("reclaimableBytes"))
            .and_then(Value::as_u64)
            .unwrap_or_else(|| {
                plan.sessions
                    .iter()
                    .filter_map(|v| v.get("bytes").and_then(Value::as_u64))
                    .sum()
            });

        // Summary metrics row
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .child(summary_stat_tile("Sessions", &sess_count.to_string(), t.text, k, t))
                .child(summary_stat_tile("Worktrees", &wt_count.to_string(), t.link, k, t))
                .child(summary_stat_tile(
                    "Storage",
                    &format_bytes(total_bytes as f64),
                    t.warn,
                    k,
                    t,
                )),
        );

        if plan.sessions.is_empty() {
            body = body.child(empty_state_box(
                "Nothing to clean up",
                "No archived sessions match this age filter.",
                k,
                t,
            ));
        } else {
            let mut list = col().w_full().min_w(0.0).gap(5.0);
            for (idx, sess) in plan.sessions.iter().enumerate() {
                let sid = value_u64(sess, "id")
                    .map(|n| format!("#{n}"))
                    .unwrap_or_default();
                let title = sess
                    .get("title")
                    .and_then(Value::as_str)
                    .map(non_empty_title)
                    .unwrap_or("New session");
                let bytes = sess.get("bytes").and_then(Value::as_u64).unwrap_or(0);
                let has_wt = sess.get("worktree").is_some_and(|w| !w.is_null());

                list = list.child(
                    row()
                        .key(format!("cleanup-sess-{idx}-{sid}"))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(8.0)
                        .items_center()
                        .radius(t.r_row)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(text(sid).font(k.ty.mono).color(t.faint))
                        .child(
                            text(title)
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(if has_wt {
                            badge_pill("worktree", t.link, t.well, k, t)
                        } else {
                            el()
                        })
                        .child(if bytes > 0 {
                            text(format_bytes(bytes as f64))
                                .font(k.ty.mono)
                                .color(t.muted)
                        } else {
                            el()
                        }),
                );
            }
            body = body.child(list);
        }
    } else {
        body = body.child(empty_state_box(
            "Loading cleanup plan…",
            "Scanning archived sessions and worktrees.",
            k,
            t,
        ));
    }

    // Live job progress bar
    if let Some(job) = s.cleanup_job.as_ref() {
        let state_str = job
            .get("status")
            .or_else(|| job.get("state"))
            .or_else(|| job.get("phase"))
            .and_then(Value::as_str)
            .unwrap_or("running");
        let done = job
            .get("done")
            .or_else(|| job.get("completed"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let total = job.get("total").and_then(Value::as_u64).unwrap_or(0);
        let frac = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else if state_str.eq_ignore_ascii_case("done") {
            1.0
        } else {
            0.0
        };
        let progress_track = if frac <= 0.0 {
            el().w_full().h(6.0).radius(t.r_pill).fill(t.well)
        } else if frac >= 1.0 {
            el().w_full().h(6.0).radius(t.r_pill).fill(t.ok)
        } else {
            row()
                .w_full()
                .h(6.0)
                .radius(t.r_pill)
                .fill(t.well)
                .clip_rounded(t.r_pill)
                .child(el().h_full().grow(frac).fill(t.brand))
                .child(el().h_full().grow(1.0 - frac))
        };

        body = body.child(
            col()
                .key("cleanup-job-card")
                .w_full()
                .min_w(0.0)
                .padding(11.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.brand.alpha(0.4))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("Cleanup job: {state_str} ({done}/{total})"))
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .grow(1.0)
                                .flow(),
                        )
                        .child(cleanup_button(
                            "cleanup-job-refresh",
                            "Refresh job",
                            Some(&icons::RELOAD),
                            false,
                            false,
                            k,
                            t,
                            |st| {
                                st.send_command(BackendCommand::CleanupJob);
                            },
                        )),
                )
                .child(progress_track),
        );
    }

    // Extras (P-018): Worktree inventory, Automatic worktree cleanup, and Database purge scheduling.
    // Hidden while the plan load failed (or before the initial plan loads without preloaded data, X-221),
    // and gated by server version (X-247).
    if plan_error.is_none() {
        let can_worktree_cleanup = crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::WorktreeCleanup,
        );
        if can_worktree_cleanup
            && (s.cleanup_plan.is_some()
                || s.cleanup_ui.inventory.is_some()
                || s.cleanup_ui.inventory_error.is_some())
        {
            body = body.child(render_worktree_inventory_section(s, now_ms, k, t));
        }
        if can_worktree_cleanup
            && (s.cleanup_plan.is_some()
                || s.cleanup_ui.auto_status.is_some()
                || s.cleanup_ui.auto_error.is_some())
        {
            body = body.child(render_auto_cleanup_section(s, now_ms, k, t));
        }
        if crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::ScheduledSessionPurge,
        ) && let Some(db_section) = render_database_purge_section(s, now_ms, k, t)
        {
            body = body.child(db_section);
        }
    }

    let ids_wt = planned_ids.clone();
    let ids_rm = planned_ids.clone();
    let has_targets = !planned_ids.is_empty();

    let footer = row()
        .w_full()
        .flex_wrap()
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(cleanup_button(
            "cleanup-footer-close",
            "Close",
            None,
            false,
            false,
            k,
            t,
            close_parity_overlay,
        ))
        .child(if has_targets {
            cleanup_button(
                "cleanup-footer-remove-wt",
                "Remove clean worktrees",
                Some(&icons::BRANCH),
                false,
                false,
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::CleanupWorktrees {
                        ids: ids_wt.clone(),
                    });
                },
            )
        } else {
            el()
        })
        .child(if has_targets {
            cleanup_button(
                "cleanup-footer-remove-all",
                "Remove & clean up",
                Some(&icons::TRASH),
                true,
                false,
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::CleanupRemove {
                        ids: ids_rm.clone(),
                    });
                },
            )
        } else {
            el()
        });

    let mut card = col().w_full().child(header);
    if plan_error.is_none() {
        card = card.child(age_row);
    }
    let card = card
        .child(
            col()
                .key("cleanup-scroll")
                .w_full()
                .h(420.0)
                .min_h(0.0)
                .shrink()
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "session-cleanup",
        660.0,
        640.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        AutoCleanupConfig, AutoCleanupPreview, AutoCleanupPreviewItem, AutoCleanupSkippedItem,
        AutoCleanupStatus, CleanupPlanResponse, RetainedBranchEntry, ScheduledPurge,
        StaleGitWorktreeEntry, WorktreeFolderEntry, WorktreeInventory, WorktreeInventoryLimits,
        WorktreeInventorySummary,
    };
    use rune::{Env, Runtime};
    use serde_json::json;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    fn run_cleanup(st: DesktopState, vp: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, vp, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn visible_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn scroll_and_click(rt: &mut Runtime<DesktopState>, scroll_key: &str, target_key: &str) {
        let mut t = 2.5;
        for _ in 0..12 {
            let els = rt.elements();
            let scroll = els
                .iter()
                .find(|e| e.key.as_deref() == Some(scroll_key))
                .expect("scroll container")
                .rect;
            let target = els
                .iter()
                .find(|e| e.key.as_deref() == Some(target_key))
                .expect("target element")
                .rect;
            let visible_top = scroll[1] + 4.0;
            let visible_bottom = scroll[1] + scroll[3] - 4.0;
            if target[1] >= visible_top && target[1] + target[3] <= visible_bottom {
                break;
            }
            let cx = scroll[0] + scroll[2] * 0.5;
            let cy = scroll[1] + scroll[3] * 0.5;
            if target[1] + target[3] > visible_bottom {
                let delta = (target[1] + target[3] - visible_bottom + 40.0).max(80.0);
                rt.wheel(cx, cy, -delta);
            } else {
                let delta = (visible_top - target[1] + 40.0).max(80.0);
                rt.wheel(cx, cy, delta);
            }
            t += 0.5;
            rt.frame(t);
        }
        rt.click(target_key);
        rt.frame(t + 0.5);
    }

    #[test]
    fn t56_sd04_cleanup_untitled_session_shows_new_session() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![json!({
                "id": 42,
                "title": "",
                "bytes": 1024,
            })],
            storage: json!({ "totalBytes": 1024 }),
            job: None,
            auto_cleanup: None,
        });
        st.open_overlay(Overlay::SessionCleanup);

        let rt = run_cleanup(st, (1280.0, 800.0));
        let texts = visible_texts(&rt);
        assert!(
            texts.iter().any(|t| t == "New session"),
            "SD-04: cleanup list must show 'New session' for empty title, got {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Untitled session"),
            "SD-04: cleanup list must not show 'Untitled session'"
        );
    }

    #[test]
    fn b326f_p018_inventory_lists_worktrees() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({ "fileBytes": 8192 }),
            job: None,
            auto_cleanup: None,
        });
        let mock_inventory = WorktreeInventory {
            scanned_at: 1_765_000_000_000,
            root_path: "/srv/data/worktrees".to_string(),
            root_error: None,
            roots: vec![json!({
                "kind": "data-dir",
                "state": "verified",
                "path": "/srv/data/worktrees/very-long-directory-name-without-spaces-for-wrap-check",
                "folderCount": 2
            })],
            folders: vec![
                WorktreeFolderEntry {
                    name: "wt-101".to_string(),
                    path: "/srv/data/worktrees/wt-101".to_string(),
                    kind: "session".to_string(),
                    ownership: json!({
                        "status": "session",
                        "sessionId": 101,
                        "title": "Refactor authentication pipeline",
                        "archived": true,
                        "ownerName": "Jordan"
                    }),
                    branch: Some("pocket/refactor-auth-pipeline-long-branch-name".to_string()),
                    source: None,
                    repo_path: Some("/srv/repos/app".to_string()),
                    last_activity_at: Some(1_764_900_000_000),
                    last_activity_source: "session".to_string(),
                    bytes: Some(5_242_880),
                    bytes_truncated: false,
                    git_state: "clean".to_string(),
                    eligible_for_removal: true,
                    protected_reason: None,
                    git_registered: Some(true),
                    git_locked: Some(false),
                },
                WorktreeFolderEntry {
                    name: "orphan-dir-9999".to_string(),
                    path: "/srv/data/worktrees/orphan-dir-9999".to_string(),
                    kind: "orphan".to_string(),
                    ownership: json!({ "status": "unknown", "hint": "no matching session" }),
                    branch: None,
                    source: None,
                    repo_path: None,
                    last_activity_at: Some(1_764_800_000_000),
                    last_activity_source: "folder-mtime".to_string(),
                    bytes: Some(1_048_576),
                    bytes_truncated: true,
                    git_state: "changes".to_string(),
                    eligible_for_removal: false,
                    protected_reason: Some("Unowned folder — review manually.".to_string()),
                    git_registered: Some(false),
                    git_locked: Some(false),
                },
            ],
            stale_registrations: vec![StaleGitWorktreeEntry {
                repo_path: "/srv/repos/app".to_string(),
                path: "/srv/data/worktrees/deleted-wt".to_string(),
                branch: Some("pocket/old".to_string()),
                status: "prunable".to_string(),
                detail: "Directory missing on disk.".to_string(),
                ownership: json!("unknown"),
            }],
            branches: vec![RetainedBranchEntry {
                repo_path: "/srv/repos/app".to_string(),
                branch: "pocket/retained-work".to_string(),
                commit: "abc1234".to_string(),
                last_commit_at: Some(1_764_700_000_000),
                checked_out_in: None,
                state: "retained".to_string(),
                ownership: json!({
                    "status": "session",
                    "sessionId": 101,
                    "title": "Refactor authentication pipeline",
                    "archived": true
                }),
            }],
            repos: vec![],
            summary: WorktreeInventorySummary {
                folder_count: 2,
                eligible_count: 1,
                eligible_bytes: 5_242_880,
                eligible_bytes_truncated: false,
                protected_count: 0,
                orphan_count: 1,
                ambiguous_count: 0,
                total_disk_bytes: 6_291_456,
                total_disk_bytes_truncated: true,
                stale_registration_count: 1,
                leftover_branch_count: 1,
                live_branch_count: 0,
            },
            limits: WorktreeInventoryLimits::default(),
            errors: vec![],
        };
        st.cleanup_ui.inventory = Some(mock_inventory.clone());
        st.cleanup_ui.stale_registrations_open = true;
        st.cleanup_ui.retained_branches_open = true;
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "", "cleanup inventory 1280x800");
        let texts = visible_texts(&rt);

        assert!(
            texts.iter().any(|t| t == "Worktree inventory"),
            "expected Worktree inventory heading"
        );
        assert!(
            texts.iter().any(|t| t == "Refactor authentication pipeline"),
            "expected session worktree title in inventory, got {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Eligible"),
            "expected Eligible state pill"
        );
        assert!(
            texts.iter().any(|t| t == "Unowned"),
            "expected Unowned state pill for orphan folder"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Session #101 (archived · Jordan)") && t.contains("5.2 MB") && t.contains("Git: Clean")),
            "expected session ownership, size, and Git state in metadata, got {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("≥ 1.0 MB") && t.contains("Git: Uncommitted changes")),
            "expected truncated size and dirty git state for orphan folder, got {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Remove worktree"),
            "expected Remove worktree action for eligible folder"
        );
        assert!(
            texts.iter().any(|t| t == "Open session"),
            "expected Open session action for session folder"
        );
        assert!(
            texts.iter().any(|t| t == "/srv/data/worktrees/deleted-wt"),
            "expected stale git registration path"
        );
        assert!(
            texts.iter().any(|t| t == "pocket/retained-work"),
            "expected retained branch entry"
        );

        // Scroll to and click the "Remove worktree" button
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-inv-rm-101");

        let mut sent_remove = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::CleanupInventoryRemoveWorktrees { ids, .. } = cmd
                && ids == vec![101]
            {
                sent_remove = true;
            }
        }
        assert!(
            sent_remove,
            "clicking Remove worktree must dispatch CleanupInventoryRemoveWorktrees for session 101"
        );

        // Also check narrow viewport layout has zero horizontal overflow
        let mut st_narrow = DesktopState::new_with_demo(None, None, true);
        st_narrow.cleanup_ui.inventory = Some(mock_inventory);
        st_narrow.cleanup_ui.stale_registrations_open = true;
        st_narrow.cleanup_ui.retained_branches_open = true;
        st_narrow.open_overlay(Overlay::SessionCleanup);
        let rt_narrow = run_cleanup(st_narrow, (760.0, 720.0));
        assert_no_horizontal_overflow(&rt_narrow, "", "cleanup inventory 760x720");
    }

    #[test]
    fn b326f_p018_auto_cleanup_owner_preview_and_non_owner() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.user.role = "owner".to_string();
        st.apply_backend_event(BackendEvent::CleanupPlanLoaded(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({ "fileBytes": 4096 }),
            job: None,
            auto_cleanup: Some(json!({
                "config": { "enabled": false, "idleDays": 30 },
                "running": false,
                "lastOutcome": null,
                "minIdleDays": 7,
                "maxIdleDays": 365,
                "maxRemovalsPerSweep": 10,
                "maxEvaluationsPerRun": 50
            })),
        }));
        st.apply_backend_event(BackendEvent::CleanupAutoPreviewLoaded {
            preview: AutoCleanupPreview {
                idle_days: 30,
                eligible: vec![AutoCleanupPreviewItem {
                    session_id: 77,
                    title: "Legacy migration".to_string(),
                    branch: "pocket/legacy-migration".to_string(),
                    path: "/srv/wt/77".to_string(),
                    updated_at: 1_764_000_000_000,
                    bytes: 2_097_152,
                    bytes_truncated: false,
                }],
                skipped: vec![AutoCleanupSkippedItem {
                    session_id: 88,
                    title: "Dirty prototype".to_string(),
                    branch: Some("pocket/dirty".to_string()),
                    reason: "Has uncommitted changes".to_string(),
                }],
                skipped_total: 1,
                estimated_bytes: 2_097_152,
                bytes_truncated: false,
                max_removals_per_sweep: 10,
                evaluated_count: 2,
                total_candidates: 2,
                truncated: false,
                timed_out: false,
            },
            open_confirm: true,
        });
        st.cleanup_ui.auto_preview_skipped_open = true;
        st.open_overlay(Overlay::SessionCleanup);

        let rt = run_cleanup(st, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "", "cleanup auto owner 1280x800");
        let texts = visible_texts(&rt);
        assert!(texts.iter().any(|t| t == "Automatic worktree cleanup"));
        assert!(texts.iter().any(|t| t == "Enable (30 days)"));
        assert!(texts.iter().any(|t| t == "Legacy migration"));
        assert!(texts.iter().any(|t| t == "Has uncommitted changes"));

        // Non-owner sees status read-only without enable/disable controls
        let mut guest = DesktopState::new_with_demo(None, None, true);
        guest.app.user.role = "guest".to_string();
        guest.cleanup_ui.auto_status = Some(AutoCleanupStatus {
            config: AutoCleanupConfig {
                enabled: true,
                idle_days: 60,
            },
            running: false,
            last_outcome: None,
            min_idle_days: 7,
            max_idle_days: 365,
            max_removals_per_sweep: 10,
            max_evaluations_per_run: 50,
        });
        guest.open_overlay(Overlay::SessionCleanup);
        let rt_guest = run_cleanup(guest, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt_guest, "", "cleanup auto guest 1280x800");
        let guest_texts = visible_texts(&rt_guest);
        assert!(guest_texts.iter().any(|t| t == "On · 60d"));
        assert!(
            guest_texts
                .iter()
                .any(|t| t.contains("Only the owner can change automatic worktree cleanup settings.")),
            "non-owner must see read-only notice"
        );
        assert!(
            !guest_texts
                .iter()
                .any(|t| t == "Disable automatic cleanup"),
            "non-owner must not see Disable control"
        );
    }

    #[test]
    fn b326f_p018_purge_ui_renders_schedule_and_cancel() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.apply_backend_event(BackendEvent::CleanupPlanLoaded(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({
                "fileBytes": 10_485_760,
                "pendingPurge": 4,
                "retainedByForks": 1,
                "freeBytes": 2_097_152
            }),
            job: None,
            auto_cleanup: None,
        }));
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "", "cleanup purge unscheduled 1280x800");
        let texts = visible_texts(&rt);
        assert!(texts.iter().any(|t| t == "Database"));
        assert!(texts.iter().any(|t| t == "Purge on next restart"));
        assert!(texts.iter().any(|t| t == "Purge & compact on next restart"));

        // Scroll to and click "Purge on next restart" -> dispatches CleanupSchedulePurge { compact: false }
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-purge-only");
        let mut scheduled_cmd = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::CleanupSchedulePurge { compact: false, .. }
            ) {
                scheduled_cmd = true;
            }
        }
        assert!(
            scheduled_cmd,
            "clicking Purge on next restart must dispatch CleanupSchedulePurge"
        );

        // Scheduled state shows when it runs and cancel button
        let (tx2, mut rx2) = tokio::sync::mpsc::unbounded_channel();
        let mut st2 = DesktopState::new_with_demo(Some(tx2), None, true);
        st2.app.demo_mode = false;
        st2.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({
                "fileBytes": 10_485_760,
                "pendingPurge": 4
            }),
            job: None,
            auto_cleanup: None,
        });
        st2.apply_backend_event(BackendEvent::CleanupPurgeScheduled(ScheduledPurge {
            sessions: 4,
            compact: true,
            requested_at: 1_765_000_000_000,
        }));
        st2.open_overlay(Overlay::SessionCleanup);

        let mut rt2 = run_cleanup(st2, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt2, "", "cleanup purge scheduled 1280x800");
        let texts2 = visible_texts(&rt2);
        assert!(
            texts2
                .iter()
                .any(|t| t.contains("Scheduled for next restart: 4 sessions + database compaction.")),
            "expected scheduled summary, got {texts2:?}"
        );
        assert!(
            texts2
                .iter()
                .any(|t| t.contains("Runs on next server restart")),
            "expected run timing text, got {texts2:?}"
        );
        assert!(
            texts2.iter().any(|t| t.starts_with("Requested ")),
            "expected requested timestamp text, got {texts2:?}"
        );
        assert!(
            texts2.iter().any(|t| t == "Cancel scheduled purge"),
            "expected Cancel scheduled purge button"
        );

        // Scroll to and click "Cancel scheduled purge" -> dispatches CleanupCancelPurge
        scroll_and_click(&mut rt2, "cleanup-scroll", "cleanup-purge-cancel");
        let mut cancelled_cmd = false;
        while let Ok(cmd) = rx2.try_recv() {
            if matches!(cmd, BackendCommand::CleanupCancelPurge { .. }) {
                cancelled_cmd = true;
            }
        }
        assert!(
            cancelled_cmd,
            "clicking Cancel scheduled purge must dispatch CleanupCancelPurge"
        );
    }

    #[tokio::test]
    async fn t99_x221_cleanup_load_error_shows_message() {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};

        use pp_protocol::{PocketClient, ServerEvent};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback mock server");
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        raw.extend_from_slice(&chunk[..n]);
                        if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let body = r#"{"error":"Owner access required."}"#;
                    let resp = format!(
                        "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let client = PocketClient::new(format!("http://{addr}"), "guest-token").expect("client");
        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        let bg_map = Arc::new(Mutex::new(HashMap::new()));

        crate::worker::dispatch::execute_command(
            client,
            Some("conn-t99".into()),
            1,
            bg_map,
            BackendCommand::CleanupPlan {
                ids: None,
                older_than_days: Some(30),
            },
            &emit,
            &emit_srv,
        )
        .await;

        server_task.abort();

        let emitted = events.lock().unwrap().clone();
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.demo_mode = false;
        st.app.user.role = "guest".to_string();
        st.cleanup_plan = None;
        st.open_overlay(Overlay::SessionCleanup);
        for ev in emitted {
            st.apply_backend_event(ev);
        }

        let rt = run_cleanup(st, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "", "t99 cleanup plan 403 error 1280x800");
        let texts = visible_texts(&rt);

        assert!(
            texts.iter().any(|t| t == "Owner access required."),
            "X-221: sheet must show user_facing_error message on 403, got {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("Loading cleanup plan")),
            "X-221: sheet must never stay on Loading cleanup plan after 403, got {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Scan worktrees"),
            "X-221: sheet must hide Scan worktrees button after load failure, got {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Load status"),
            "X-221: sheet must hide Load status button after load failure, got {texts:?}"
        );
    }

    #[test]
    fn t99_x222_inventory_hover_has_no_live_only_warning() {
        use crate::text_flow::check::rect_of;
        use crate::worker::LaunchConfig;

        let mut rt = crate::build_app(LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        })
        .headless_runtime((1280.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        rt.update(|st, _| {
            st.app.demo_mode = false;
            let now_ms = super::now_epoch_ms();
            let folders: Vec<WorktreeFolderEntry> = (0..30)
                .map(|idx| WorktreeFolderEntry {
                    name: format!("wt-{idx}"),
                    path: format!("/srv/data/worktrees/wt-{idx}"),
                    kind: "session".to_string(),
                    ownership: json!({
                        "status": "session",
                        "sessionId": 200 + idx,
                        "title": format!("Archived worktree {idx}"),
                        "archived": true,
                        "ownerName": "Jordan"
                    }),
                    branch: Some(format!("pocket/wt-{idx}")),
                    source: None,
                    repo_path: Some("/srv/repos/app".to_string()),
                    last_activity_at: Some(now_ms.saturating_sub(59_998 - (idx as u64) * 10)),
                    last_activity_source: "session".to_string(),
                    bytes: Some(4096),
                    bytes_truncated: false,
                    git_state: "clean".to_string(),
                    eligible_for_removal: true,
                    protected_reason: None,
                    git_registered: Some(true),
                    git_locked: Some(false),
                })
                .collect();
            let count = folders.len() as u64;
            st.cleanup_plan = Some(CleanupPlanResponse {
                sessions: vec![],
                storage: json!({ "fileBytes": 4096 }),
                job: None,
                auto_cleanup: None,
            });
            st.cleanup_ui.inventory = Some(WorktreeInventory {
                scanned_at: now_ms,
                root_path: "/srv/data/worktrees".to_string(),
                root_error: None,
                roots: vec![],
                folders,
                stale_registrations: vec![],
                branches: vec![],
                repos: vec![],
                summary: WorktreeInventorySummary {
                    folder_count: count,
                    eligible_count: count,
                    eligible_bytes: count * 4096,
                    eligible_bytes_truncated: false,
                    protected_count: 0,
                    orphan_count: 0,
                    ambiguous_count: 0,
                    total_disk_bytes: count * 4096,
                    total_disk_bytes_truncated: false,
                    stale_registration_count: 0,
                    leftover_branch_count: 0,
                    live_branch_count: 0,
                },
                limits: WorktreeInventoryLimits::default(),
                errors: vec![],
            });
            st.open_overlay(Overlay::SessionCleanup);
        });
        rt.frame(0.05);

        let scroll_rect = rect_of(&rt, "cleanup-scroll-scroll-area");
        let cx = scroll_rect[0] + scroll_rect[2] * 0.5;
        let cy = scroll_rect[1] + scroll_rect[3] * 0.5;
        for step in 0..20 {
            rt.frame(0.25);
            rt.pointer_move(cx + (step as f32) * 2.0, cy + (step as f32) * 3.0);
        }

        assert!(
            rt.live_only_warnings().is_empty(),
            "X-222: moving pointer over worktree inventory must emit zero Tx::live_only warnings, got: {:?}",
            rt.live_only_warnings()
        );
    }

    #[test]
    fn t99_x222_cleanup_age_clock_ticks_once_per_minute() {
        use crate::worker::LaunchConfig;

        const BASE_MS: u64 = 1_765_000_000_000;

        let mut rt = crate::build_app(LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        })
        .headless_runtime((1280.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        rt.update(|st, _| {
            st.app.demo_mode = false;
            st.cleanup_ui.age_clock_anchor = Some((BASE_MS, 0.0));
            st.cleanup_ui.age_clock_ms = None;
            st.cleanup_ui.age_clock_last_minute = None;
            st.cleanup_plan = Some(CleanupPlanResponse {
                sessions: vec![],
                storage: json!({ "fileBytes": 4096 }),
                job: None,
                auto_cleanup: None,
            });
            st.cleanup_ui.inventory = Some(WorktreeInventory {
                scanned_at: BASE_MS,
                root_path: "/srv/data/worktrees".to_string(),
                root_error: None,
                roots: vec![],
                folders: vec![WorktreeFolderEntry {
                    name: "wt-clock".to_string(),
                    path: "/srv/data/worktrees/wt-clock".to_string(),
                    kind: "session".to_string(),
                    ownership: json!({
                        "status": "session",
                        "sessionId": 301,
                        "title": "Clock tick session",
                        "archived": true,
                        "ownerName": "Jordan"
                    }),
                    branch: Some("pocket/wt-clock".to_string()),
                    source: None,
                    repo_path: Some("/srv/repos/app".to_string()),
                    last_activity_at: Some(BASE_MS - 10_000),
                    last_activity_source: "session".to_string(),
                    bytes: Some(4096),
                    bytes_truncated: false,
                    git_state: "clean".to_string(),
                    eligible_for_removal: true,
                    protected_reason: None,
                    git_registered: Some(true),
                    git_locked: Some(false),
                }],
                stale_registrations: vec![],
                branches: vec![],
                repos: vec![],
                summary: WorktreeInventorySummary {
                    folder_count: 1,
                    eligible_count: 1,
                    eligible_bytes: 4096,
                    eligible_bytes_truncated: false,
                    protected_count: 0,
                    orphan_count: 0,
                    ambiguous_count: 0,
                    total_disk_bytes: 4096,
                    total_disk_bytes_truncated: false,
                    stale_registration_count: 0,
                    leftover_branch_count: 0,
                    live_branch_count: 0,
                },
                limits: WorktreeInventoryLimits::default(),
                errors: vec![],
            });
            st.open_overlay(Overlay::SessionCleanup);
        });

        // Minute 0: shows "just now", stays unchanged through 59.1s (rt.frame takes delta seconds).
        rt.frame(0.1);
        assert_eq!(rt.state.cleanup_ui.age_clock_ms, Some(BASE_MS));
        let texts_m0 = visible_texts(&rt);
        assert!(
            texts_m0.iter().any(|t| t.contains("Activity: just now")),
            "X-222: expected 'just now' in minute 0, got {texts_m0:?}"
        );

        rt.frame(30.0);
        assert_eq!(rt.state.cleanup_ui.age_clock_ms, Some(BASE_MS));
        rt.frame(29.0);
        assert_eq!(rt.state.cleanup_ui.age_clock_ms, Some(BASE_MS));
        let texts_m0_late = visible_texts(&rt);
        assert!(
            texts_m0_late.iter().any(|t| t.contains("Activity: just now")),
            "X-222: age must not change before the 60s tick, got {texts_m0_late:?}"
        );

        // Minute 1 (60.1s): timer ticks once and updates to "1m ago" with zero live_only warnings.
        rt.frame(1.0);
        assert_eq!(rt.state.cleanup_ui.age_clock_ms, Some(BASE_MS + 60_000));
        let texts_m1 = visible_texts(&rt);
        assert!(
            texts_m1.iter().any(|t| t.contains("Activity: 1m ago")),
            "X-222: expected '1m ago' after 60s timer tick, got {texts_m1:?}"
        );
        assert!(
            rt.live_only_warnings().is_empty(),
            "X-222: minute clock tick must produce zero live_only warnings, got: {:?}",
            rt.live_only_warnings()
        );
    }

    fn t124_two_eligible_inventory() -> WorktreeInventory {
        let make_folder = |sid: u64| WorktreeFolderEntry {
            name: format!("wt-{sid}"),
            path: format!("/srv/data/worktrees/wt-{sid}"),
            kind: "session".to_string(),
            ownership: json!({
                "status": "session",
                "sessionId": sid,
                "title": format!("Archived worktree {sid}"),
                "archived": true,
                "ownerName": "Jordan"
            }),
            branch: Some(format!("pocket/wt-{sid}")),
            source: None,
            repo_path: Some("/srv/repos/app".to_string()),
            last_activity_at: Some(1_764_900_000_000),
            last_activity_source: "session".to_string(),
            bytes: Some(4096),
            bytes_truncated: false,
            git_state: "clean".to_string(),
            eligible_for_removal: true,
            protected_reason: None,
            git_registered: Some(true),
            git_locked: Some(false),
        };
        WorktreeInventory {
            scanned_at: 1_765_000_000_000,
            root_path: "/srv/data/worktrees".to_string(),
            root_error: None,
            roots: vec![],
            folders: vec![make_folder(101), make_folder(102)],
            stale_registrations: vec![],
            branches: vec![],
            repos: vec![],
            summary: WorktreeInventorySummary {
                folder_count: 2,
                eligible_count: 2,
                eligible_bytes: 8192,
                eligible_bytes_truncated: false,
                protected_count: 0,
                orphan_count: 0,
                ambiguous_count: 0,
                total_disk_bytes: 8192,
                total_disk_bytes_truncated: false,
                stale_registration_count: 0,
                leftover_branch_count: 0,
                live_branch_count: 0,
            },
            limits: WorktreeInventoryLimits::default(),
            errors: vec![],
        }
    }

    fn t124_drain_commands(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        cmds
    }

    #[inline(never)]
    fn t124_check_age_pills() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 30;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({ "fileBytes": 4096 }),
            job: None,
            auto_cleanup: None,
        });
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        let mut t = 2.5;
        for days in [0_u32, 7, 30, 90] {
            let key = format!("cleanup-age-{days}");
            rt.click(&key);
            t += 0.5;
            rt.frame(t);
            let cmds = t124_drain_commands(&mut rx);
            let mut matched = false;
            for cmd in cmds {
                if let BackendCommand::CleanupPlan {
                    ids,
                    older_than_days,
                } = cmd
                {
                    assert_eq!(ids, None, "X-272: age pill {key} must send ids: None");
                    assert_eq!(
                        older_than_days,
                        Some(days),
                        "X-272: age pill {key} must send older_than_days: Some({days})"
                    );
                    matched = true;
                }
            }
            assert!(
                matched,
                "X-272: clicking {key} must dispatch BackendCommand::CleanupPlan"
            );
        }
    }

    #[inline(never)]
    fn t124_check_inventory_bulk_remove_any_age() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 0;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({ "fileBytes": 4096 }),
            job: None,
            auto_cleanup: None,
        });
        st.cleanup_ui.inventory = Some(t124_two_eligible_inventory());
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-inv-remove-all");
        let cmds = t124_drain_commands(&mut rx);
        let mut matched = false;
        for cmd in cmds {
            if let BackendCommand::CleanupInventoryRemoveWorktrees {
                ids,
                older_than_days,
            } = cmd
            {
                assert_eq!(ids, vec![101, 102]);
                assert_eq!(
                    older_than_days,
                    Some(0),
                    "X-272: cleanup-inv-remove-all with Any age must pass older_than_days: Some(0)"
                );
                matched = true;
            }
        }
        assert!(
            matched,
            "X-272: clicking cleanup-inv-remove-all must dispatch CleanupInventoryRemoveWorktrees"
        );
    }

    #[inline(never)]
    fn t124_check_inventory_single_remove_any_age() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 0;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({ "fileBytes": 4096 }),
            job: None,
            auto_cleanup: None,
        });
        st.cleanup_ui.inventory = Some(t124_two_eligible_inventory());
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-inv-rm-101");
        let cmds = t124_drain_commands(&mut rx);
        let mut matched = false;
        for cmd in cmds {
            if let BackendCommand::CleanupInventoryRemoveWorktrees {
                ids,
                older_than_days,
            } = cmd
            {
                assert_eq!(ids, vec![101]);
                assert_eq!(
                    older_than_days,
                    Some(0),
                    "X-272: cleanup-inv-rm-101 with Any age must pass older_than_days: Some(0)"
                );
                matched = true;
            }
        }
        assert!(
            matched,
            "X-272: clicking cleanup-inv-rm-101 must dispatch CleanupInventoryRemoveWorktrees"
        );
    }

    #[inline(never)]
    fn t124_check_purge_cancel_any_age() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 0;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({ "fileBytes": 10_485_760, "pendingPurge": 4 }),
            job: None,
            auto_cleanup: None,
        });
        st.apply_backend_event(BackendEvent::CleanupPurgeScheduled(ScheduledPurge {
            sessions: 4,
            compact: true,
            requested_at: 1_765_000_000_000,
        }));
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-purge-cancel");
        let cmds = t124_drain_commands(&mut rx);
        let mut matched = false;
        for cmd in cmds {
            if let BackendCommand::CleanupCancelPurge { older_than_days } = cmd {
                assert_eq!(
                    older_than_days,
                    Some(0),
                    "X-272: cleanup-purge-cancel with Any age must pass older_than_days: Some(0)"
                );
                matched = true;
            }
        }
        assert!(
            matched,
            "X-272: clicking cleanup-purge-cancel must dispatch CleanupCancelPurge"
        );
    }

    #[inline(never)]
    fn t124_check_purge_confirm_compact_any_age() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 0;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({
                "fileBytes": 100_000_000,
                "pendingPurge": 4,
                "largeDatabase": true,
                "estimatedCompactBytes": 50_000_000,
                "availableBytes": 500_000_000
            }),
            job: None,
            auto_cleanup: None,
        });
        st.cleanup_ui.purge_confirm_compact = true;
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-purge-confirm-compact");
        let cmds = t124_drain_commands(&mut rx);
        let mut matched = false;
        for cmd in cmds {
            if let BackendCommand::CleanupSchedulePurge {
                compact,
                older_than_days,
            } = cmd
            {
                assert!(compact);
                assert_eq!(
                    older_than_days,
                    Some(0),
                    "X-272: cleanup-purge-confirm-compact with Any age must pass older_than_days: Some(0)"
                );
                matched = true;
            }
        }
        assert!(
            matched,
            "X-272: clicking cleanup-purge-confirm-compact must dispatch CleanupSchedulePurge"
        );
    }

    #[inline(never)]
    fn t124_check_purge_only_any_age() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 0;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({
                "fileBytes": 10_485_760,
                "pendingPurge": 4,
                "freeBytes": 2_097_152
            }),
            job: None,
            auto_cleanup: None,
        });
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-purge-only");
        let cmds = t124_drain_commands(&mut rx);
        let mut matched = false;
        for cmd in cmds {
            if let BackendCommand::CleanupSchedulePurge {
                compact,
                older_than_days,
            } = cmd
            {
                assert!(!compact);
                assert_eq!(
                    older_than_days,
                    Some(0),
                    "X-272: cleanup-purge-only with Any age must pass older_than_days: Some(0)"
                );
                matched = true;
            }
        }
        assert!(
            matched,
            "X-272: clicking cleanup-purge-only must dispatch CleanupSchedulePurge"
        );
    }

    #[inline(never)]
    fn t124_check_purge_compact_direct_any_age() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 0;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({
                "fileBytes": 10_485_760,
                "pendingPurge": 4,
                "freeBytes": 2_097_152
            }),
            job: None,
            auto_cleanup: None,
        });
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        scroll_and_click(&mut rt, "cleanup-scroll", "cleanup-purge-compact");
        let cmds = t124_drain_commands(&mut rx);
        let mut matched = false;
        for cmd in cmds {
            if let BackendCommand::CleanupSchedulePurge {
                compact,
                older_than_days,
            } = cmd
            {
                assert!(compact);
                assert_eq!(
                    older_than_days,
                    Some(0),
                    "X-272: cleanup-purge-compact with Any age must pass older_than_days: Some(0)"
                );
                matched = true;
            }
        }
        assert!(
            matched,
            "X-272: clicking cleanup-purge-compact must dispatch CleanupSchedulePurge"
        );
    }

    #[inline(never)]
    fn t124_check_launcher_cleanup_any_age() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 0;
        st.run_named_action("cleanup");

        let cmds = t124_drain_commands(&mut rx);
        let mut matched = false;
        for cmd in cmds {
            if let BackendCommand::CleanupPlan {
                ids,
                older_than_days,
            } = cmd
            {
                assert_eq!(ids, None);
                assert_eq!(
                    older_than_days,
                    Some(0),
                    "X-272: launcher cleanup with Any age must send older_than_days: Some(0)"
                );
                matched = true;
            }
        }
        assert!(
            matched,
            "X-272: launcher cleanup action must dispatch BackendCommand::CleanupPlan"
        );
    }

    #[test]
    fn t124_x272_any_age_sends_zero_days() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.app.demo_mode = false;
        st.cleanup_age_days = 30;
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![],
            storage: json!({ "fileBytes": 4096 }),
            job: None,
            auto_cleanup: None,
        });
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = run_cleanup(st, (1280.0, 800.0));
        rt.click("cleanup-age-0");
        rt.frame(2.5);

        assert_eq!(
            rt.state.cleanup_age_days, 0,
            "X-272: pressing Any pill must set cleanup_age_days to 0"
        );
        let cmds = t124_drain_commands(&mut rx);
        let plan_cmd = cmds.into_iter().find_map(|cmd| match cmd {
            BackendCommand::CleanupPlan {
                ids,
                older_than_days,
            } => Some((ids, older_than_days)),
            _ => None,
        });
        assert_eq!(
            plan_cmd,
            Some((None, Some(0))),
            "X-272: pressing cleanup-age-0 must send CleanupPlan with ids: None and older_than_days: Some(0)"
        );
    }

    #[test]
    fn t124_x272_no_plan_without_ids_sends_none() {
        t124_check_age_pills();
        t124_check_inventory_bulk_remove_any_age();
        t124_check_inventory_single_remove_any_age();
        t124_check_purge_cancel_any_age();
        t124_check_purge_confirm_compact_any_age();
        t124_check_purge_only_any_age();
        t124_check_purge_compact_direct_any_age();
        t124_check_launcher_cleanup_any_age();
    }
}
