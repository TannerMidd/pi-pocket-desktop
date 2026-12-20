use pp_protocol::compat::{self, ServerCompat};
use pp_protocol::types::UpdatesStatus;
use rune::{Cursor, El, Icon, ScrollSpec, Tx, WakeKey, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::markdown::reply_md;
use crate::ui::overlays::{checkbox_box, push_modal};
use crate::worker::BackendCommand;

use super::close_parity_overlay;
use super::widgets::{empty_state_box, parity_modal_header_with_actions};

/// Wake key for restart status polling after `ApplyUpdates` (P-187).
const UPDATES_POLL_WAKE_KEY: WakeKey = WakeKey::new(0x5550_4454_504F);
/// Cadence between restart status polls on the frame clock (2 s, matching web `updates/index.js`).
const UPDATES_POLL_INTERVAL_SECS: f64 = 2.0;
/// Maximum duration to poll for a restarting server before giving up (2 min, P-187).
const UPDATES_POLL_TIMEOUT_SECS: f64 = 120.0;
/// Tolerance for IEEE-754 float addition when a Rune wake fires right at `last + interval`.
const UPDATES_CLOCK_EPS: f64 = 1e-6;

/// Local UI state for the Update Pi Pocket modal and restart polling (B1-12c).
#[derive(Debug, Clone, Default)]
pub struct UpdatesUiState {
    /// Release version whose notes the user opened in the read-notes step (P-186).
    pub notes_read_version: Option<String>,
    /// Release version whose warning or unread release notes the user confirmed (P-186).
    pub warning_confirmed_version: Option<String>,
    /// True while `BackendCommand::CheckUpdates` is in flight.
    pub checking: bool,
    /// True while `BackendCommand::ApplyUpdates` is in flight.
    pub applying: bool,
    /// Set when `ApplyUpdates` hit HTTP 409 because sessions are working (P-186).
    pub apply_busy: Option<String>,
    /// Inline error from the latest check or apply request.
    pub apply_error: Option<String>,
    /// True when `apply_error` came from losing contact during apply (clears on next status).
    pub lost_contact: bool,
    /// Inline error from the initial passive status read when no status is loaded yet.
    pub status_error: Option<String>,
    /// Frame clock (`now_secs`) when restart status polling started (`None` when idle, P-187).
    pub polling_since: Option<f64>,
    /// Frame clock (`now_secs`) when the last restart status poll was dispatched.
    pub last_poll_at: Option<f64>,
    /// True after restart polling reached the 2-minute limit without the server returning.
    pub poll_timed_out: bool,
    /// True while `BackendCommand::UpdateManagedServer` is installing into the managed folder.
    pub managed_updating: bool,
    /// Inline success summary from the last `UpdateManagedServer`.
    pub managed_update_message: Option<String>,
    /// Inline error from the last `UpdateManagedServer`.
    pub managed_update_error: Option<String>,
}

/// Extracts `latest.version` from an [`UpdatesStatus`], trimmed and non-empty.
pub(crate) fn target_version(status: &UpdatesStatus) -> Option<&str> {
    status
        .latest
        .as_ref()?
        .get("version")?
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// Returns `true` when `status` names a target release outside [`compat::SUPPORTED_SERVER_RANGE`]
/// (X-21).
pub(crate) fn is_target_outside_supported_range(status: &UpdatesStatus) -> bool {
    target_version(status).is_some_and(|v| !compat::is_server_version_supported(v))
}

fn latest_warning(latest: &Value) -> bool {
    latest
        .get("warning")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn latest_unread(latest: &Value) -> bool {
    latest
        .get("unread")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn latest_needs_care(latest: &Value) -> bool {
    latest_warning(latest) || latest_unread(latest)
}

fn latest_notes(latest: &Value) -> &str {
    latest
        .get("notes")
        .or_else(|| latest.get("body"))
        .or_else(|| latest.get("changelog"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn latest_title(latest: &Value) -> &str {
    latest
        .get("title")
        .or_else(|| latest.get("name"))
        .or_else(|| latest.get("version"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Latest Release")
}

fn is_beta_version(version: &str) -> bool {
    version.contains('-')
}

fn latest_is_beta(latest: &Value) -> bool {
    latest.get("beta").and_then(Value::as_bool).unwrap_or(false)
        || latest
            .get("version")
            .and_then(Value::as_str)
            .is_some_and(is_beta_version)
}

impl DesktopState {
    /// Starts frame-clock status polling during a server restart (P-187).
    pub(crate) fn start_updates_poll(&mut self) {
        if self.updates.polling_since.is_none() {
            self.updates.polling_since = Some(self.now_secs);
        }
        self.updates.last_poll_at = Some(self.now_secs);
        self.updates.poll_timed_out = false;
    }

    /// Stops frame-clock restart status polling.
    pub(crate) fn stop_updates_poll(&mut self) {
        self.updates.polling_since = None;
        self.updates.last_poll_at = None;
        self.updates.poll_timed_out = false;
    }

    /// Polls `GET` updates status every 2 s on logical frame clock `now` while an update restart
    /// is underway, stopping when status returns idle or after 2 minutes (P-187).
    pub(crate) fn tick_updates_poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now_secs = now;
        let Some(started_at) = self.updates.polling_since else {
            tx.cancel_wake(UPDATES_POLL_WAKE_KEY);
            return false;
        };

        if !now.is_finite() || !started_at.is_finite() {
            self.updates.polling_since = None;
            self.updates.last_poll_at = None;
            tx.cancel_wake(UPDATES_POLL_WAKE_KEY);
            return true;
        }

        let elapsed = now - started_at;
        if elapsed + UPDATES_CLOCK_EPS >= UPDATES_POLL_TIMEOUT_SECS {
            self.updates.polling_since = None;
            self.updates.last_poll_at = None;
            self.updates.poll_timed_out = true;
            if let Some(st) = self.app.updates_status.as_mut()
                && st.step.as_deref() == Some("Restarting")
            {
                st.step = None;
            }
            tx.cancel_wake(UPDATES_POLL_WAKE_KEY);
            return true;
        }

        let last = self.updates.last_poll_at.unwrap_or(started_at);
        if now - last + UPDATES_CLOCK_EPS >= UPDATES_POLL_INTERVAL_SECS {
            self.updates.last_poll_at = Some(now);
            self.send_command(BackendCommand::LoadUpdatesStatus);
            let next_wake =
                (now + UPDATES_POLL_INTERVAL_SECS).min(started_at + UPDATES_POLL_TIMEOUT_SECS);
            tx.wake_at_key(UPDATES_POLL_WAKE_KEY, next_wake);
            true
        } else {
            let next_wake =
                (last + UPDATES_POLL_INTERVAL_SECS).min(started_at + UPDATES_POLL_TIMEOUT_SECS);
            tx.wake_at_key(UPDATES_POLL_WAKE_KEY, next_wake);
            false
        }
    }

    pub(crate) fn on_updates_status_updated(&mut self) {
        self.updates.checking = false;
        self.updates.applying = false;
        self.updates.status_error = None;
        if self.updates.lost_contact {
            self.updates.apply_error = None;
            self.updates.lost_contact = false;
        }
        let active_step = self
            .app
            .updates_status
            .as_ref()
            .and_then(|st| st.step.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match active_step {
            Some("Restarting") => {
                if self.updates.polling_since.is_none() {
                    self.start_updates_poll();
                }
            }
            Some(_) => {}
            None => {
                self.stop_updates_poll();
            }
        }
    }

    pub(crate) fn on_updates_status_failed(&mut self, error: String) {
        if self.updates.polling_since.is_none() {
            self.updates.status_error = Some(error);
        }
    }

    pub(crate) fn on_updates_check_failed(&mut self, error: String) {
        self.updates.checking = false;
        self.updates.apply_error = Some(error);
        self.updates.lost_contact = false;
    }

    pub(crate) fn on_updates_apply_started(&mut self, _version: String) {
        self.updates.applying = false;
        self.updates.apply_busy = None;
        self.updates.apply_error = None;
        self.updates.lost_contact = false;
        if let Some(st) = self.app.updates_status.as_mut() {
            st.step = Some("Restarting".to_string());
        }
        self.start_updates_poll();
    }

    pub(crate) fn on_updates_apply_busy(&mut self, message: String) {
        self.updates.applying = false;
        self.updates.apply_error = None;
        self.updates.lost_contact = false;
        self.updates.apply_busy = Some(message);
    }

    pub(crate) fn on_updates_apply_failed(&mut self, error: String, lost_contact: bool) {
        self.updates.applying = false;
        self.updates.apply_busy = None;
        self.updates.apply_error = Some(error);
        self.updates.lost_contact = lost_contact;
        if lost_contact && self.updates.polling_since.is_none() {
            self.start_updates_poll();
        }
    }

    pub(crate) fn on_managed_server_updated(
        &mut self,
        version: Option<String>,
        managed_dir: String,
    ) {
        self.updates.managed_updating = false;
        self.updates.managed_update_error = None;
        let msg = match version.as_deref() {
            Some(ver) => format!(
                "Installed Pi Pocket server v{ver} into {managed_dir}. Restart the server to use it."
            ),
            None => format!(
                "Updated the managed Pi Pocket server in {managed_dir} ({}). Restart the server to use it.",
                compat::supported_label()
            ),
        };
        self.updates.managed_update_message = Some(msg);
    }

    pub(crate) fn on_managed_server_update_failed(&mut self, error: String) {
        self.updates.managed_updating = false;
        self.updates.managed_update_message = None;
        self.updates.managed_update_error = Some(error);
    }
}

fn fluid_badge(label: &str, fg: rune::Color, bg: rune::Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn kit_focus_ring(el: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, fr.offset)
}

fn updates_button(
    content: El,
    label: &str,
    disabled: bool,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    if disabled {
        headless::Button::new(k.disabled_dim(content, true))
            .label(label)
            .disabled(true)
            .build()
    } else {
        let content = kit_focus_ring(content.cursor(Cursor::Pointer).hit(), k);
        headless::Button::new(content)
            .label(label)
            .press_on_return(true)
            .on_press(on_press)
            .build()
    }
}

fn updates_primary_btn(
    key: &str,
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content = row()
        .key(key)
        .px(12.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(icons::svg(icon, 13.0, t.brand_fill_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    updates_button(content, label, false, k, on_press)
}

fn updates_warning_btn(
    key: &str,
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content = row()
        .key(key)
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.55))
        .hover_fill(t.warn.alpha(0.24))
        .child(icons::svg(icon, 13.0, t.warn))
        .child(text(label).font(k.ty.small_medium).color(t.warn));
    updates_button(content, label, false, k, on_press)
}

fn updates_secondary_btn(
    key: &str,
    icon: Option<&'static Icon>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut content = row()
        .key(key)
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised);
    if let Some(ic) = icon {
        content = content.child(icons::svg(ic, 13.0, t.muted));
    }
    let content = content.child(text(label).font(k.ty.small_medium).color(t.text));
    updates_button(content, label, false, k, on_press)
}

fn updates_disabled_btn(
    key: &str,
    icon: Option<&'static Icon>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut content = row()
        .key(key)
        .px(12.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .cursor(Cursor::Default);
    if let Some(ic) = icon {
        content = content.child(icons::svg(ic, 12.5, t.faint));
    }
    let content = content.child(text(label).font(k.ty.small_medium).color(t.faint));
    updates_button(content, label, true, k, |_| {})
}

fn format_install_where(st: &UpdatesStatus) -> Option<String> {
    match st.install_kind.as_str() {
        "npm-global" => Some("installed with npm (global)".to_string()),
        "npm-local" => Some("installed with npm (local)".to_string()),
        "npx" => Some("run with npx".to_string()),
        _ => {
            if let Some(commit) = st.commit.as_deref().filter(|c| !c.is_empty()) {
                let short: String = commit.chars().take(8).collect();
                let branch = st
                    .branch
                    .as_deref()
                    .filter(|b| !b.is_empty())
                    .unwrap_or("detached");
                Some(format!("branch: {branch} · commit: {short}"))
            } else if st.step.is_none() {
                Some("not a git checkout".to_string())
            } else {
                None
            }
        }
    }
}

// ===========================================================================
// 10. Overlay::Updates (Update Pi Pocket)
// ===========================================================================

/// The header's "Check now": it checks this app, and the server too for its owner (CU-01).
fn check_now_btn(s: &DesktopState, server: bool, k: &Kit, t: &PocketTokens) -> El {
    let checking = s.app_update.checking || (server && s.updates.checking);
    let server_busy = server
        && (s.updates.applying
            || s.updates.polling_since.is_some()
            || s.updates.managed_updating
            || s
                .app
                .updates_status
                .as_deref()
                .and_then(|st| st.step.as_deref())
                .is_some_and(|step| !step.trim().is_empty()));
    if checking || server_busy || s.app_update.busy() {
        return updates_disabled_btn(
            "updates-check-now",
            Some(&icons::RELOAD),
            if checking { "Checking…" } else { "Check now" },
            k,
            t,
        );
    }
    updates_secondary_btn(
        "updates-check-now",
        Some(&icons::RELOAD),
        "Check now",
        k,
        t,
        move |st| {
            if server {
                st.updates.checking = true;
                st.updates.apply_error = None;
                st.updates.lost_contact = false;
                st.updates.apply_busy = None;
                st.updates.poll_timed_out = false;
                st.send_command(BackendCommand::CheckUpdates);
            }
            st.check_app_update_now();
        },
    )
}

/// The screen of a person who is not the server's owner: only this app's own update (CU-02).
/// It works with any server, with someone else's server, and with none.
fn push_app_only_updates(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = parity_modal_header_with_actions(
        &icons::RELOAD,
        t.brand,
        "Update Pi Pocket Desktop",
        Some("This app on this computer"),
        vec![check_now_btn(s, false, k, t)],
        k,
    );
    let body = col()
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .child(super::updates_app::app_update_section(s, k, t));
    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_start()
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(updates_secondary_btn(
            "updates-close",
            None,
            "Close",
            k,
            t,
            close_parity_overlay,
        ));
    let card = col()
        .w_full()
        .child(header)
        .child(
            col()
                .key("updates-scroll")
                .w_full()
                .h(320.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(footer);
    push_modal(
        overlays,
        "updates-modal",
        620.0,
        480.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

pub(super) fn push_updates(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    if !s.app.user.role.eq_ignore_ascii_case("owner") {
        push_app_only_updates(overlays, s, k, t);
        return;
    }
    let status = s.app.updates_status.as_deref();
    let active_step = status
        .and_then(|st| st.step.as_deref())
        .map(str::trim)
        .filter(|step| !step.is_empty());
    let polling = s.updates.polling_since.is_some();
    let in_progress = active_step.is_some() || s.updates.applying || polling;

    let subtitle = status
        .map(|st| {
            if st.version.is_empty() {
                "Server version status".to_string()
            } else {
                format!("Current v{}", st.version)
            }
        })
        .unwrap_or_else(|| "Checking server update status…".to_string());

    let check_btn = check_now_btn(s, true, k, t);

    let header = parity_modal_header_with_actions(
        &icons::RELOAD,
        t.brand,
        "Update Pi Pocket",
        Some(&subtitle),
        vec![check_btn],
        k,
    );

    let out_of_range = status.is_some_and(is_target_outside_supported_range);
    let server_is_older = status.is_some_and(|st| {
        matches!(
            compat::check_server_version(Some(&st.version)),
            ServerCompat::Older { .. }
        )
    });

    let latest_ref = status.and_then(|st| st.latest.as_ref());
    let version_key = status
        .and_then(target_version)
        .unwrap_or_default()
        .to_string();
    let notes_text = latest_ref.map(latest_notes).unwrap_or("");
    let has_notes = !notes_text.trim().is_empty();
    let has_warning = latest_ref.is_some_and(latest_warning);
    let is_unread = latest_ref.is_some_and(latest_unread);
    let needs_care = latest_ref.is_some_and(latest_needs_care);
    let notes_read =
        !has_notes || s.updates.notes_read_version.as_deref() == Some(version_key.as_str());
    let warning_confirmed =
        s.updates.warning_confirmed_version.as_deref() == Some(version_key.as_str());
    let confirm_warning_flag = needs_care && warning_confirmed;

    let mut body = col().w_full().min_w(0.0).padding(16.0).gap(12.0);
    body = body.child(super::updates_app::app_update_section(s, k, t));
    if let Some(st) = status {
        // Current installation summary
        let mut summary = col()
            .w_full()
            .min_w(0.0)
            .padding(12.0)
            .gap(6.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .child(
                        col().grow(1.0).fluid().child(
                            text(format!("Pi Pocket v{}", st.version))
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .truncate(),
                        ),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .fluid()
                            .child(if !st.install_kind.is_empty() {
                                fluid_badge(&st.install_kind, t.muted, t.well, k, t)
                            } else {
                                el()
                            })
                            .child(if st.available {
                                fluid_badge("Update available", t.ok, t.ok_soft, k, t)
                            } else {
                                fluid_badge("Up to date", t.muted, t.well, k, t)
                            }),
                    ),
            );

        if let Some(where_line) = format_install_where(st) {
            summary = summary.child(
                text(where_line)
                    .font(k.ty.mono)
                    .color(t.muted)
                    .flow(),
            );
        }
        summary = summary.child(
            text(if st.beta {
                "Beta updates are on."
            } else {
                "Stable releases only."
            })
            .font(k.ty.small)
            .color(t.muted)
            .flow(),
        );
        body = body.child(summary);

        // Active step / restart polling status banner (never triggered solely by `st.busy > 0`)
        if in_progress || s.updates.checking {
            let step_msg = if let Some(step) = active_step {
                if polling {
                    format!("{step}… Waiting for the server to come back.")
                } else {
                    format!("{step}…")
                }
            } else if polling {
                "Restarting… Waiting for the server to come back.".to_string()
            } else if s.updates.applying {
                "Updating…".to_string()
            } else {
                "Checking…".to_string()
            };
            body = body.child(
                row()
                    .key("updates-step-banner")
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .child(text(step_msg).font(k.ty.small_medium).color(t.brand).flow()),
            );
        }

        if s.updates.poll_timed_out {
            body = body.child(
                col()
                    .key("updates-poll-timeout")
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .gap(4.0)
                    .radius(t.r_card)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.45))
                    .child(
                        text("The server did not come back within 2 minutes.")
                            .font(k.ty.small_medium)
                            .color(t.warn)
                            .flow(),
                    )
                    .child(
                        text("Click \"Check now\" to query the server again, or inspect the server log.")
                            .font(k.ty.small)
                            .color(t.text)
                            .flow(),
                    ),
            );
        }

        // 409 Busy prompt ("Apply anyway" sends allowBusy: true, P-186)
        if let Some(busy_msg) = s.updates.apply_busy.as_deref() {
            let cw = confirm_warning_flag;
            body = body.child(
                col()
                    .key("updates-busy-card")
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .gap(8.0)
                    .radius(t.r_card)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.5))
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(icons::svg(&icons::ALERT, 14.0, t.warn))
                            .child(
                                text("Sessions are working")
                                    .font(k.ty.small_medium)
                                    .color(t.warn)
                                    .flow(),
                            ),
                    )
                    .child(text(busy_msg).font(k.ty.small).color(t.text).flow())
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .justify_end()
                            .items_center()
                            .child(updates_secondary_btn(
                                "updates-busy-cancel",
                                None,
                                "Cancel",
                                k,
                                t,
                                |st| {
                                    st.updates.apply_busy = None;
                                },
                            ))
                            .child(updates_warning_btn(
                                "updates-apply-anyway",
                                &icons::RELOAD,
                                "Apply anyway",
                                k,
                                t,
                                move |st| {
                                    st.updates.applying = true;
                                    st.updates.apply_busy = None;
                                    st.updates.apply_error = None;
                                    st.updates.lost_contact = false;
                                    st.send_command(BackendCommand::ApplyUpdates {
                                        confirm_warning: cw,
                                        allow_busy: true,
                                    });
                                },
                            )),
                    ),
            );
        }

        if let Some(err) = st.error.as_deref().filter(|e| !e.is_empty()) {
            body = body.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err).font(k.ty.small).color(t.err).flow()),
            );
        }

        if let Some(err) = s.updates.apply_error.as_deref().filter(|e| !e.is_empty()) {
            body = body.child(
                col()
                    .key("updates-apply-error")
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err).font(k.ty.small).color(t.err).flow()),
            );
        }

        if let Some(msg) = s
            .updates
            .managed_update_message
            .as_deref()
            .filter(|m| !m.is_empty())
        {
            body = body.child(
                col()
                    .key("updates-managed-success")
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .gap(4.0)
                    .radius(t.r_card)
                    .fill(t.ok_soft)
                    .border(1.0, t.ok.alpha(0.45))
                    .child(
                        text("Managed server updated")
                            .font(k.ty.small_medium)
                            .color(t.ok)
                            .flow(),
                    )
                    .child(text(msg).font(k.ty.small).color(t.text).flow()),
            );
        }

        if let Some(err) = s
            .updates
            .managed_update_error
            .as_deref()
            .filter(|e| !e.is_empty())
        {
            body = body.child(
                col()
                    .key("updates-managed-error")
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err).font(k.ty.small).color(t.err).flow()),
            );
        }

        // Compatibility guard (X-21 + X-41): refuse server self-apply outside supported range
        if out_of_range {
            let target = target_version(st).unwrap_or("unknown");
            let range_label = compat::supported_label();
            let spec = compat::server_update_spec();
            body = body.child(
                col()
                    .key("updates-out-of-range-card")
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.5))
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(icons::svg(&icons::ALERT, 14.0, t.warn))
                            .child(
                                text(format!(
                                    "Pi Pocket v{target} is outside this app's supported range ({range_label})"
                                ))
                                .font(k.ty.small_medium)
                                .color(t.warn)
                                .flow(),
                            ),
                    )
                    .child(
                        text(format!(
                            "Applying v{target} directly would cause the next launch to downgrade or lose protocol compatibility. Update Pi Pocket Desktop to use v{target}, or click \"Update server\" below to install the newest supported release ({spec}) into the managed folder."
                        ))
                        .font(k.ty.small)
                        .color(t.text)
                        .flow(),
                    ),
            );
        }

        // Latest release notes + read-notes step + warning confirmation (P-186)
        if let Some(latest) = st.latest.as_ref() {
            let title = latest_title(latest);
            let is_beta = latest_is_beta(latest);
            let mut rel_box = col()
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .justify_between()
                        .child(
                            col().grow(1.0).fluid().child(
                                text(title).font(k.ty.ui_medium).color(t.text).flow(),
                            ),
                        )
                        .child(if is_beta {
                            fluid_badge("Beta", t.warn, t.warn_soft, k, t)
                        } else {
                            el()
                        }),
                );

            if has_notes {
                let show_notes_body = notes_read || needs_care;
                if show_notes_body {
                    let md = reply_md(notes_text, s, None, k)
                        .key("updates-release-notes")
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    rel_box = rel_box
                        .child(
                            text("Release notes")
                                .font(k.ty.small_medium)
                                .color(t.muted),
                        )
                        .child(col().w_full().min_w(0.0).child(md));
                } else {
                    let ver_for_read = version_key.clone();
                    rel_box = rel_box
                        .child(
                            text("Read the release notes before applying this update.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        )
                        .child(
                            row().w_full().justify_start().child(updates_secondary_btn(
                                "updates-read-notes",
                                None,
                                "Read release notes",
                                k,
                                t,
                                move |st| {
                                    st.updates.notes_read_version = Some(ver_for_read.clone());
                                },
                            )),
                        );
                }
            } else if is_unread {
                rel_box = rel_box.child(
                    text("Pi Pocket could not read the release notes. Read them on GitHub before updating.")
                        .font(k.ty.small)
                        .color(t.warn)
                        .flow(),
                );
            }

            if st.available && !out_of_range && st.blockers.is_empty() && needs_care {
                let confirm_label = if has_warning {
                    "I read the warning in the release notes."
                } else {
                    "I read the release notes on GitHub."
                };
                let ver_for_confirm = version_key.clone();
                let next_checked = !warning_confirmed;
                rel_box = rel_box.child(kit_focus_ring(
                    row()
                        .key("updates-confirm-warning")
                        .role("checkbox")
                        .checked(warning_confirmed)
                        .label(confirm_label)
                        .focusable(true)
                        .press_on_return()
                        .w_full()
                        .px(10.0)
                        .py(8.0)
                        .gap(8.0)
                        .items_center()
                        .radius(t.r_row)
                        .fill(if warning_confirmed {
                            t.brand_soft
                        } else {
                            t.warn_soft
                        })
                        .border(
                            1.0,
                            if warning_confirmed {
                                t.brand.alpha(0.45)
                            } else {
                                t.warn.alpha(0.5)
                            },
                        )
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            st.updates.warning_confirmed_version = if next_checked {
                                Some(ver_for_confirm.clone())
                            } else {
                                None
                            };
                        })
                        .child(checkbox_box(warning_confirmed, k, t))
                        .child(
                            col().grow(1.0).fluid().child(
                                text(confirm_label)
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .flow(),
                            ),
                        ),
                    k,
                ));
            }

            body = body.child(rel_box);
        }

        if !st.blockers.is_empty() {
            let mut blk = col()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(5.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    row()
                        .gap(5.5)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.0, t.err))
                        .child(text("BLOCKERS").font(k.ty.small_medium).color(t.err)),
                );
            for b in &st.blockers {
                blk = blk.child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_start()
                        .child(
                            el().mt(6.0)
                                .size(4.5, 4.5)
                                .radius(t.r_pill)
                                .fill(t.err),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .fluid()
                                .child(text(b).font(k.ty.small).color(t.text).flow()),
                        ),
                );
            }
            body = body.child(blk);
        }

        if !st.cautions.is_empty() {
            let mut caut = col()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(5.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.45))
                .child(
                    row()
                        .gap(5.5)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                        .child(text("CAUTIONS").font(k.ty.small_medium).color(t.warn)),
                );
            for c in &st.cautions {
                caut = caut.child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_start()
                        .child(
                            el().mt(6.0)
                                .size(4.5, 4.5)
                                .radius(t.r_pill)
                                .fill(t.warn),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .fluid()
                                .child(text(c).font(k.ty.small).color(t.text).flow()),
                        ),
                );
            }
            body = body.child(caut);
        }
    } else if let Some(err) = s.updates.status_error.as_deref() {
        body = body
            .child(
                col()
                    .key("updates-status-error")
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err).font(k.ty.small).color(t.err).flow()),
            )
            .child(
                row().w_full().justify_start().child(updates_secondary_btn(
                    "updates-try-again",
                    Some(&icons::RELOAD),
                    "Try again",
                    k,
                    t,
                    |st| {
                        st.updates.status_error = None;
                        st.send_command(BackendCommand::LoadUpdatesStatus);
                    },
                )),
            );
    } else {
        body = body.child(empty_state_box(
            "Loading update status…",
            "Click \"Check now\" to query the latest Pi Pocket release.",
            k,
            t,
        ));
    }

    let managed_update_btn = |updating: bool| {
        if updating {
            updates_disabled_btn(
                "updates-managed-update",
                Some(&icons::RELOAD),
                "Updating server…",
                k,
                t,
            )
        } else {
            updates_primary_btn(
                "updates-managed-update",
                &icons::RELOAD,
                "Update server",
                k,
                t,
                |st| {
                    st.updates.managed_updating = true;
                    st.updates.managed_update_error = None;
                    st.updates.managed_update_message = None;
                    st.send_command(BackendCommand::UpdateManagedServer);
                },
            )
        }
    };

    let primary_footer_action = if out_of_range {
        // X-21 & X-41: target is outside the supported range -> never offer Apply; offer "Update server".
        managed_update_btn(s.updates.managed_updating)
    } else if let Some(st) = status {
        if st.available && st.blockers.is_empty() {
            if in_progress {
                let label = if polling {
                    "Restarting…"
                } else {
                    "Updating…"
                };
                updates_disabled_btn("updates-apply-disabled", Some(&icons::RELOAD), label, k, t)
            } else if s.updates.apply_busy.is_some() {
                // Busy prompt card above offers "Cancel" and "Apply anyway".
                updates_disabled_btn(
                    "updates-apply-disabled",
                    Some(&icons::RELOAD),
                    "Waiting for confirmation",
                    k,
                    t,
                )
            } else if (!notes_read && !needs_care) || (needs_care && !warning_confirmed) {
                updates_disabled_btn(
                    "updates-apply-disabled",
                    Some(&icons::RELOAD),
                    "Update & Restart",
                    k,
                    t,
                )
            } else {
                let cw = confirm_warning_flag;
                updates_primary_btn(
                    "updates-apply",
                    &icons::RELOAD,
                    "Update & Restart",
                    k,
                    t,
                    move |st| {
                        st.updates.applying = true;
                        st.updates.apply_busy = None;
                        st.updates.apply_error = None;
                        st.updates.lost_contact = false;
                        st.send_command(BackendCommand::ApplyUpdates {
                            confirm_warning: cw,
                            allow_busy: false,
                        });
                    },
                )
            }
        } else if server_is_older || (st.available && !st.blockers.is_empty()) {
            managed_update_btn(s.updates.managed_updating)
        } else {
            updates_disabled_btn(
                "updates-apply-disabled",
                Some(&icons::RELOAD),
                "Update & Restart",
                k,
                t,
            )
        }
    } else {
        updates_disabled_btn(
            "updates-apply-disabled",
            Some(&icons::RELOAD),
            "Update & Restart",
            k,
            t,
        )
    };

    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_between()
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(updates_secondary_btn(
            "updates-close",
            None,
            "Close",
            k,
            t,
            close_parity_overlay,
        ))
        .child(primary_footer_action);

    let card = col()
        .w_full()
        .child(header)
        .child(
            col()
                .key("updates-scroll")
                .w_full()
                .h(420.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "updates-modal",
        620.0,
        580.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ServerEvent, UpdatesStatus};
    use rune::{Env, Runtime};
    use serde_json::json;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent, LaunchConfig};

    fn updates_runtime(
        status: UpdatesStatus,
    ) -> (
        Runtime<DesktopState>,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let cfg = LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        };
        let mut rt = crate::build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|st, _| {
            st.cmd_tx = Some(tx);
            st.app.demo_mode = false;
            st.app.updates_status = Some(Box::new(status));
            st.open_overlay(Overlay::Updates);
        });
        for _ in 0..3 {
            rt.frame(0.1);
        }
        (rt, rx)
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str) {
        rt.click(key);
        rt.frame(0.05);
        rt.frame(0.05);
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn drain_cmds(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn in_range_status(notes: &str, warning: bool, unread: bool) -> UpdatesStatus {
        UpdatesStatus {
            version: "0.36.1".into(),
            install_kind: "npm-global".into(),
            available: true,
            latest: Some(json!({
                "version": "0.36.2",
                "name": "Pi Pocket 0.36.2",
                "notes": notes,
                "warning": warning,
                "unread": unread,
            })),
            ..UpdatesStatus::default()
        }
    }

    #[test]
    fn b112c_x21_x41_out_of_range_target_hides_apply_and_shows_update_server() {
        let status = UpdatesStatus {
            version: "0.36.1".into(),
            install_kind: "npm-global".into(),
            available: true,
            latest: Some(json!({
                "version": "0.37.0",
                "name": "Pi Pocket 0.37.0",
                "notes": "Major protocol update.",
                "warning": false,
            })),
            ..UpdatesStatus::default()
        };
        let (mut rt, mut rx) = updates_runtime(status);
        let _ = drain_cmds(&mut rx);

        let elems = rt.elements();
        assert!(
            !elems.iter().any(|e| {
                e.key.as_deref() == Some("updates-apply")
                    || e.key.as_deref() == Some("updates-apply-disabled")
                    || e.text.as_deref() == Some("Update & Restart")
            }),
            "out-of-range target must not render an Apply / Update & Restart button"
        );
        assert!(
            elems
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-out-of-range-card")),
            "out-of-range compatibility card must render"
        );
        assert!(
            elems
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-managed-update")),
            "Update server button must render when target is outside supported range"
        );
        assert_no_horizontal_overflow(&rt, "updates-modal", "b112c out-of-range Updates modal");

        click_key(&mut rt, "updates-managed-update");
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::UpdateManagedServer)),
            "clicking Update server must dispatch BackendCommand::UpdateManagedServer, got: {cmds:?}"
        );
    }

    #[test]
    fn b112c_p186_read_notes_and_warning_confirmation_gate_apply() {
        // Case 1: normal release with notes -> must open notes before Apply; sends confirm_warning: false.
        let (mut rt, mut rx) = updates_runtime(in_range_status("Bug fixes and polish.", false, false));
        let _ = drain_cmds(&mut rx);

        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-read-notes")),
            "read-notes button must appear before notes are opened"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-apply")),
            "Apply button must be disabled before reading release notes"
        );

        click_key(&mut rt, "updates-read-notes");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-apply")),
            "Apply button must enable after reading release notes"
        );

        click_key(&mut rt, "updates-apply");
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::ApplyUpdates {
                    confirm_warning: false,
                    allow_busy: false,
                }
            )),
            "normal Apply must send confirm_warning: false, allow_busy: false; got: {cmds:?}"
        );

        // Case 2: release with warning -> Apply disabled until warning checkbox is confirmed; then confirm_warning: true.
        let (mut rt_warn, mut rx_warn) =
            updates_runtime(in_range_status("[!WARNING] One-way migration.", true, false));
        let _ = drain_cmds(&mut rx_warn);

        assert!(
            !rt_warn
                .elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-apply")),
            "Apply button must be disabled until warning is confirmed"
        );
        assert!(
            rt_warn
                .elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-confirm-warning")),
            "warning confirmation checkbox must render"
        );

        click_key(&mut rt_warn, "updates-confirm-warning");
        assert!(
            rt_warn
                .elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-apply")),
            "Apply button must enable after confirming warning"
        );

        click_key(&mut rt_warn, "updates-apply");
        let cmds_warn = drain_cmds(&mut rx_warn);
        assert!(
            cmds_warn.iter().any(|c| matches!(
                c,
                BackendCommand::ApplyUpdates {
                    confirm_warning: true,
                    allow_busy: false,
                }
            )),
            "confirmed warning Apply must send confirm_warning: true, allow_busy: false; got: {cmds_warn:?}"
        );

        // Moving to a new release resets warning confirmation (cannot carry over across versions).
        rt_warn.update(|st, _| {
            st.updates.applying = false;
            st.app.updates_status = Some(Box::new(UpdatesStatus {
                version: "0.36.1".into(),
                available: true,
                latest: Some(json!({
                    "version": "0.36.3",
                    "name": "Pi Pocket 0.36.3",
                    "notes": "[!WARNING] Another breaking change.",
                    "warning": true,
                })),
                ..UpdatesStatus::default()
            }));
        });
        rt_warn.frame(0.05);
        assert!(
            !has_key(&rt_warn, "updates-apply"),
            "confirmation for 0.36.2 must not enable Apply for 0.36.3"
        );
        assert!(
            has_key(&rt_warn, "updates-apply-disabled"),
            "disabled Apply button must show for unconfirmed 0.36.3"
        );
    }

    #[test]
    fn b112c_p186_busy_prompt_offers_apply_anyway_with_allow_busy_true() {
        let (mut rt, mut rx) = updates_runtime(in_range_status("", false, false));
        let _ = drain_cmds(&mut rx);

        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::UpdatesApplyBusy {
                message: "Pi works in a session now: update when it is done.".into(),
            });
        });
        rt.frame(0.05);
        rt.frame(0.05);

        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("updates-busy-card")),
            "busy card must appear after 409 busy"
        );
        assert_no_horizontal_overflow(&rt, "updates-modal", "b112c busy card Updates modal");

        click_key(&mut rt, "updates-apply-anyway");
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::ApplyUpdates {
                    confirm_warning: false,
                    allow_busy: true,
                }
            )),
            "Apply anyway must send allow_busy: true, got: {cmds:?}"
        );
    }

    #[test]
    fn b112c_p187_restart_polling_stops_on_status_return_and_after_two_minute_limit() {
        // 1. Real app poll loop: polls every 2 s and stops when idle status returns.
        let (mut rt, mut rx) = updates_runtime(in_range_status("", false, false));
        let _ = drain_cmds(&mut rx);

        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::UpdatesApplyStarted {
                version: "0.36.2".into(),
            });
        });
        rt.frame(1.5);
        assert!(
            drain_cmds(&mut rx).is_empty(),
            "must wait 2 s before first restart status poll"
        );
        assert!(
            rt.next_wake().is_some_and(|d| d.as_secs_f64() <= 1.0),
            "poll must schedule a Rune wake for the 2 s cadence"
        );

        rt.frame(0.6);
        let poll1 = drain_cmds(&mut rx);
        assert_eq!(
            poll1
                .iter()
                .filter(|c| matches!(c, BackendCommand::LoadUpdatesStatus))
                .count(),
            1,
            "first poll must fire once >= 2 s elapse"
        );

        // Failed poll while server is down must keep polling.
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::UpdatesStatusFailed {
                error: "Cannot reach the server".into(),
            });
        });
        rt.frame(2.0);
        let poll2 = drain_cmds(&mut rx);
        assert_eq!(
            poll2
                .iter()
                .filter(|c| matches!(c, BackendCommand::LoadUpdatesStatus))
                .count(),
            1,
            "polling must continue after a failed status read"
        );

        // Server returns idle status -> polling must stop.
        let recovered = UpdatesStatus {
            version: "0.36.2".into(),
            available: false,
            step: None,
            ..UpdatesStatus::default()
        };
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::Server(ServerEvent::UpdatesStatusLoaded(
                recovered,
            )));
        });
        assert!(rt.state.updates.polling_since.is_none());

        rt.frame(2.5);
        rt.frame(5.0);
        assert!(
            drain_cmds(&mut rx).is_empty(),
            "polling must stop once idle status returns"
        );

        // 2. Stops after 2 minutes (120 s) limit without server returning.
        let (mut rt2, mut rx2) = updates_runtime(in_range_status("", false, false));
        let _ = drain_cmds(&mut rx2);
        rt2.update(|st, _| {
            st.apply_backend_event(BackendEvent::UpdatesApplyStarted {
                version: "0.36.2".into(),
            });
        });

        // Advance +2.0 s -> polls.
        rt2.frame(2.0);
        assert_eq!(
            drain_cmds(&mut rx2)
                .iter()
                .filter(|c| matches!(c, BackendCommand::LoadUpdatesStatus))
                .count(),
            1
        );

        // Advance past the 2-minute (120 s) limit -> polling stops and timeout banner shows.
        rt2.frame(118.5);
        rt2.frame(0.05);
        let _ = drain_cmds(&mut rx2);
        assert!(
            rt2.state.updates.polling_since.is_none(),
            "polling must stop after 2-minute limit"
        );
        assert!(
            rt2.state.updates.poll_timed_out,
            "poll_timed_out must be set after 2-minute limit"
        );
        assert!(
            rt2.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("updates-poll-timeout")),
            "timeout notice must show after 2-minute limit"
        );

        // Further frames must not emit more polls.
        rt2.frame(2.5);
        rt2.frame(10.0);
        assert!(
            drain_cmds(&mut rx2).is_empty(),
            "no polls may fire after 2-minute limit"
        );
    }

    #[test]
    fn b112c_updates_long_server_text_has_no_horizontal_overflow() {
        let long_word = "very_long_unbroken_server_identifier_".repeat(4);
        let status = UpdatesStatus {
            version: format!("0.36.1-{long_word}"),
            install_kind: format!("custom-{long_word}"),
            branch: Some(long_word.clone()),
            commit: Some("0123456789abcdef".into()),
            available: true,
            error: Some(format!("Error: {long_word}")),
            blockers: vec![format!("Blocker: {long_word}")],
            cautions: vec![format!("Caution: {long_word}")],
            latest: Some(json!({
                "version": "0.36.2",
                "name": format!("Release {long_word}"),
                "notes": format!("Notes with {long_word}"),
                "warning": true,
            })),
            ..UpdatesStatus::default()
        };
        let (rt, _rx) = updates_runtime(status);
        assert_no_horizontal_overflow(&rt, "updates-modal", "b112c long server text Updates modal");
    }
}
