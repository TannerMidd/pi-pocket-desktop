mod codex;

use std::collections::{HashMap, HashSet};

use pp_protocol::ConversationId;
use pp_protocol::types::{
    SpendPersonRow, SpendSessionRow, SpendSummary, SpendTeamRow, UsageRefreshResult, UsageWindow,
};
use pp_state::{ActiveModal, AppAction};
use rune::{El, ScrollSpec, TextEdit, Tx, WakeKey, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::usage_view::{
    ProviderUsageState, ProviderUsageView, WindowState, ago_words, in_words, model_hold_words,
    provider_display_name, provider_kind_label, provider_view, refresh_error_fallback,
    silent_provider_note, sort_provider_views, usage_server_now_ms, window_detail_short,
    window_percent_used, window_state, window_used_share,
};
use crate::ui::{icons, motion};
use crate::worker::BackendCommand;

use super::widgets::{
    badge_pill, close_modal, compact_icon_btn_disabled, modal_header, modal_shell, progress_bar,
    section_card, sheet_button, sheet_toggle,
};

// ---------------------------------------------------------------------------
// 4. Usage & Spend Modal
// ---------------------------------------------------------------------------

/// Which person or session budget row is currently open for inline editing (P-172, X-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpendEditTarget {
    Person(String),
    Session(ConversationId),
}

const USAGE_COOLDOWN_WAKE_KEY: WakeKey = WakeKey::new(0x5553_4147_4344);

/// Transient status message for on-demand subscription usage refreshes (`refreshNote` in `web/sheets/usage.js`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UsageRefreshNote {
    #[default]
    None,
    /// Explicit refresh hit the server's per-provider cooldown (`Checked recently · try again in …`).
    Cooldown,
    /// One or more providers failed to refresh, or the request failed.
    Error(String),
}

/// UI state for the Usage & Spend modal (on-demand subscription refresh state, inline limit editor,
/// and expanded team cards).
#[derive(Debug, Default)]
pub struct UsageSpendUiState {
    codex: codex::ReportState,
    pub editing: Option<SpendEditTarget>,
    pub saving: bool,
    pub error: Option<String>,
    pub expanded_teams: HashSet<ConversationId>,
    /// GET requests can also be manual retries, which must not arm auto-refresh.
    loading_snapshot: bool,
    /// True while a `POST /api/usage/refresh` call is in flight.
    pub refreshing: bool,
    /// Set when the Usage modal opens; triggers a single auto-refresh once `GET /api/usage` lands
    /// if any provider is `refreshable: true`.
    pub pending_auto_refresh: bool,
    /// Whether the in-flight refresh was explicitly requested by the user (vs auto-on-open).
    pub refresh_explicit: bool,
    /// Status note from the latest refresh attempt (cooldown or failure).
    pub refresh_note: UsageRefreshNote,
    /// Logical app clock (`now_secs`) when the server's refresh cooldown expires.
    pub cooldown_until_secs: Option<f64>,
    /// Last whole frame second ticked for the cooldown countdown.
    pub cooldown_last_tick_sec: Option<i64>,
    /// Logical app clock (`now_secs`) when the latest `UsageSnapshot` arrived.
    pub snapshot_received_secs: Option<f64>,
}

impl UsageSpendUiState {
    pub fn begin_edit(
        &mut self,
        target: SpendEditTarget,
        current_budget: Option<f64>,
        edit: &mut TextEdit,
    ) {
        self.editing = Some(target);
        self.saving = false;
        self.error = None;
        *edit = match current_budget {
            Some(b) if b.is_finite() && b > 0.0 => TextEdit::new(format!("{b}")),
            _ => TextEdit::default(),
        };
    }

    pub fn cancel_edit(&mut self, edit: &mut TextEdit) {
        self.editing = None;
        self.saving = false;
        self.error = None;
        edit.clear();
    }

    pub fn on_save_succeeded(&mut self) {
        self.editing = None;
        self.saving = false;
        self.error = None;
    }

    pub fn on_save_failed(&mut self, error: String) {
        self.saving = false;
        self.error = Some(error);
    }

    pub fn toggle_team(&mut self, lead: ConversationId) {
        if !self.expanded_teams.remove(&lead) {
            self.expanded_teams.insert(lead);
        }
    }

    /// Remaining cooldown in milliseconds at `now_secs`, quantized to whole seconds while active
    /// so mid-second pointer moves never cause layout/text drift.
    pub fn cooldown_left_ms(&self, now_secs: f64) -> u64 {
        let Some(until) = self.cooldown_until_secs else {
            return 0;
        };
        if !now_secs.is_finite() || !until.is_finite() || now_secs >= until {
            return 0;
        }
        let left_secs = (until - now_secs.floor()).max(0.0);
        (left_secs * 1000.0).round() as u64
    }

    pub fn clear_cooldown(&mut self) {
        self.cooldown_until_secs = None;
        self.cooldown_last_tick_sec = None;
        if self.refresh_note == UsageRefreshNote::Cooldown {
            self.refresh_note = UsageRefreshNote::None;
        }
    }
}

impl DesktopState {
    /// Opens the Usage & Spend modal, loads the cached usage snapshot and spend summary, and arms
    /// a one-shot auto-refresh of refreshable subscription providers once the snapshot lands.
    pub fn open_usage_spend_modal(&mut self) {
        self.reset_settings_workspace_if_open();
        self.app.active_modal = Some(ActiveModal::UsageSpend);
        if !matches!(self.usage_spend_ui.codex, codex::ReportState::Loading(_)) {
            self.usage_spend_ui.codex = Default::default();
        }
        self.load_usage_snapshot(true);
        self.dispatch(AppAction::LoadSpend);
    }

    fn load_usage_snapshot(&mut self, auto_refresh: bool) {
        let has_worker = !self.app.demo_mode && self.cmd_tx.is_some();
        self.usage_spend_ui.loading_snapshot = has_worker;
        self.usage_spend_ui.pending_auto_refresh = has_worker && auto_refresh;
        self.usage_spend_ui.refresh_note = UsageRefreshNote::None;
        self.dispatch(AppAction::LoadUsage);
    }

    /// Requests an on-demand refresh of refreshable subscription providers (`POST /api/usage/refresh`),
    /// honoring in-flight deduplication and server cooldowns (mirrors `doRefresh` in `web/sheets/usage.js`).
    ///
    /// Returns `true` if a refresh command was dispatched.
    pub fn request_usage_refresh(&mut self, provider: Option<String>, explicit: bool) -> bool {
        if self.usage_spend_ui.refreshing {
            return false;
        }
        if self.usage_spend_ui.cooldown_left_ms(self.now_secs) > 0 {
            return false;
        }
        let target_refreshable = self.app.usage_snapshot.as_ref().is_some_and(|snap| {
            match provider.as_deref() {
                None => snap.providers.iter().any(|p| p.refreshable == Some(true)),
                Some(pid) => snap
                    .providers
                    .iter()
                    .any(|p| p.id == pid && p.refreshable == Some(true)),
            }
        });
        if !target_refreshable {
            return false;
        }

        self.usage_spend_ui.refresh_note = UsageRefreshNote::None;
        let has_worker = !self.app.demo_mode && self.cmd_tx.is_some();
        if has_worker {
            self.usage_spend_ui.refreshing = true;
            self.usage_spend_ui.refresh_explicit = explicit;
        }
        self.dispatch(AppAction::RefreshUsage(provider));
        true
    }

    /// Called whenever a `UsageSnapshot` arrives (from `GET /api/usage`, `POST /api/usage/refresh`,
    /// or SSE `usage`). Triggers the pending on-open subscription refresh at most once.
    pub(crate) fn on_usage_snapshot_loaded(&mut self) {
        self.usage_spend_ui.snapshot_received_secs = Some(self.now_secs);
        if self.app.active_modal == Some(ActiveModal::UsageSpend) {
            if std::mem::take(&mut self.usage_spend_ui.pending_auto_refresh) {
                let _ = self.request_usage_refresh(None, false);
            }
        } else {
            self.usage_spend_ui.pending_auto_refresh = false;
        }
    }

    /// Safety net when `BackendEvent::UsageLoaded` arrives right after `UsageSnapshotLoaded`.
    pub(crate) fn on_usage_loaded(&mut self) {
        self.usage_spend_ui.loading_snapshot = false;
        if self.app.active_modal == Some(ActiveModal::UsageSpend) {
            if std::mem::take(&mut self.usage_spend_ui.pending_auto_refresh) {
                let _ = self.request_usage_refresh(None, false);
            }
        } else {
            self.usage_spend_ui.pending_auto_refresh = false;
        }
    }

    /// Surfaces a `GET /api/usage` transport/HTTP failure without leaving auto-refresh pending.
    pub(crate) fn on_usage_load_failed(&mut self, _error: &str) {
        self.usage_spend_ui.loading_snapshot = false;
        self.usage_spend_ui.pending_auto_refresh = false;
        self.usage_spend_ui.refreshing = false;
        let providers = self
            .app
            .usage_snapshot
            .as_ref()
            .map(|s| s.providers.as_slice())
            .unwrap_or(&[]);
        self.usage_spend_ui.refresh_note = UsageRefreshNote::Error(format!(
            "Couldn’t check right now · {}",
            refresh_error_fallback(providers)
        ));
    }

    /// Applies the full outcome of `POST /api/usage/refresh` (`refreshed`, `cooldownMs`, `failed`),
    /// matching `doRefresh` in `web/sheets/usage.js`.
    pub(crate) fn on_usage_refreshed(&mut self, result: &UsageRefreshResult) {
        self.usage_spend_ui.refreshing = false;
        self.usage_spend_ui.pending_auto_refresh = false;
        let explicit = std::mem::take(&mut self.usage_spend_ui.refresh_explicit);

        if result.cooldown_ms > 0 {
            self.usage_spend_ui.cooldown_until_secs =
                Some(self.now_secs + (result.cooldown_ms as f64) / 1000.0);
        }

        let providers = if !result.providers.is_empty() {
            result.providers.as_slice()
        } else {
            self.app
                .usage_snapshot
                .as_ref()
                .map(|s| s.providers.as_slice())
                .unwrap_or(&[])
        };

        if !result.failed.is_empty() {
            let names: Vec<String> = result
                .failed
                .iter()
                .map(|failed_id| {
                    providers
                        .iter()
                        .find(|p| p.id == *failed_id)
                        .map(|p| provider_display_name(p).to_string())
                        .unwrap_or_else(|| failed_id.clone())
                })
                .collect();
            let verb = if !result.refreshed.is_empty() {
                "refresh"
            } else {
                "check"
            };
            self.usage_spend_ui.refresh_note = UsageRefreshNote::Error(format!(
                "Couldn’t {verb} {} · {}",
                names.join(", "),
                refresh_error_fallback(providers)
            ));
        } else if explicit && result.refreshed.is_empty() && result.cooldown_ms > 0 {
            self.usage_spend_ui.refresh_note = UsageRefreshNote::Cooldown;
        } else {
            self.usage_spend_ui.refresh_note = UsageRefreshNote::None;
        }
    }

    /// Surfaces a `POST /api/usage/refresh` transport/HTTP failure (`web/sheets/usage.js:347-352`).
    pub(crate) fn on_usage_refresh_failed(&mut self, _error: &str) {
        self.usage_spend_ui.refreshing = false;
        self.usage_spend_ui.refresh_explicit = false;
        let providers = self
            .app
            .usage_snapshot
            .as_ref()
            .map(|s| s.providers.as_slice())
            .unwrap_or(&[]);
        self.usage_spend_ui.refresh_note = UsageRefreshNote::Error(format!(
            "Couldn’t check right now · {}",
            refresh_error_fallback(providers)
        ));
    }

    /// Ticks the Usage refresh cooldown countdown once per second while the Usage modal is open.
    pub(crate) fn tick_usage_cooldown(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !now.is_finite() {
            tx.cancel_wake(USAGE_COOLDOWN_WAKE_KEY);
            return false;
        }
        if let Some(until) = self.usage_spend_ui.cooldown_until_secs
            && now >= until
        {
            self.usage_spend_ui.clear_cooldown();
            tx.cancel_wake(USAGE_COOLDOWN_WAKE_KEY);
            return self.app.active_modal == Some(ActiveModal::UsageSpend);
        }
        if self.app.active_modal != Some(ActiveModal::UsageSpend) {
            tx.cancel_wake(USAGE_COOLDOWN_WAKE_KEY);
            self.usage_spend_ui.cooldown_last_tick_sec = None;
            return false;
        }
        let Some(until) = self.usage_spend_ui.cooldown_until_secs else {
            tx.cancel_wake(USAGE_COOLDOWN_WAKE_KEY);
            self.usage_spend_ui.cooldown_last_tick_sec = None;
            return false;
        };
        let sec = now.floor() as i64;
        let next_wake = (sec as f64 + 1.0).min(until);
        tx.wake_at_key(USAGE_COOLDOWN_WAKE_KEY, next_wake);
        if self.usage_spend_ui.cooldown_last_tick_sec != Some(sec) {
            self.usage_spend_ui.cooldown_last_tick_sec = Some(sec);
            return true;
        }
        false
    }
}

fn parse_budget_draft(raw: &str) -> Result<f64, Option<&'static str>> {
    let trimmed = raw.trim().trim_start_matches('$').trim();
    if trimmed.is_empty() {
        return Err(None);
    }
    match trimmed.parse::<f64>() {
        Ok(val) if val.is_finite() && val > 0.0 && val <= 1_000_000.0 => {
            Ok((val * 100.0).round() / 100.0)
        }
        Ok(val) if val.is_finite() && val > 1_000_000.0 => Err(Some("At most $1,000,000")),
        _ => Err(Some("More than $0")),
    }
}

fn submit_spend_budget(st: &mut DesktopState, target: SpendEditTarget, budget: Option<f64>) {
    if st.usage_spend_ui.saving {
        return;
    }
    st.usage_spend_ui.error = None;
    let has_worker = !st.app.demo_mode && st.cmd_tx.is_some();
    if has_worker {
        st.usage_spend_ui.saving = true;
    } else {
        st.usage_spend_ui.editing = None;
        st.budget_edit.clear();
    }
    match target {
        SpendEditTarget::Person(person) => {
            st.send_command(BackendCommand::SetPersonBudget { person, budget });
        }
        SpendEditTarget::Session(session) => {
            st.dispatch(AppAction::SetSessionBudget { session, budget });
        }
    }
}

fn spend_limit_label_and_color(
    spent: f64,
    budget: Option<f64>,
    t: &PocketTokens,
) -> (String, rune::Color) {
    match budget {
        Some(b) if b > 0.0 => {
            let color = if spent >= b {
                t.err
            } else if spent >= b * 0.8 {
                t.warn
            } else {
                t.muted
            };
            (format!("limit ${b:.2}"), color)
        }
        _ => ("no limit".to_string(), t.muted),
    }
}

fn spend_amount_color(spent: f64, budget: Option<f64>, t: &PocketTokens) -> rune::Color {
    match budget {
        Some(b) if b > 0.0 && spent >= b => t.err,
        Some(b) if b > 0.0 && spent >= b * 0.8 => t.warn,
        _ => t.text,
    }
}

fn spend_amount(spent: f64, color: rune::Color, k: &Kit) -> El {
    text(format!("${spent:.2}"))
        .key("amount")
        .font(k.ty.mono)
        .min_w(rune::text::measure("$99.99", &[], k.ty.mono, None).0)
        .align(rune::Align::End)
        .color(color)
}

fn spend_usage_bar(spent: f64, budget: Option<f64>, group_max: f64, k: &Kit) -> El {
    let denom = budget
        .filter(|b| *b > 0.0)
        .unwrap_or_else(|| group_max.max(1.0));
    let frac = (spent / denom).clamp(0.0, 1.0) as f32;
    let tone = match budget {
        Some(b) if b > 0.0 && spent >= b => pp_design::ProgressTone::Err,
        Some(b) if b > 0.0 && spent >= b * 0.8 => pp_design::ProgressTone::Warn,
        Some(_) => pp_design::ProgressTone::Ok,
        None => pp_design::ProgressTone::Accent,
    };
    // Without a budget the bar only compares amounts in this group, not a quota.
    let bar = progress_bar("Budget used", frac, 8.0, tone, k);
    if budget.is_some_and(|value| value > 0.0) {
        bar
    } else {
        bar.a11y_hidden()
    }
}

fn edit_limit_btn(
    key: String,
    a11y_label: String,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_h(36.0)
        .px(14.0)
        .py(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .motion(motion::control())
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(text("Edit").font(k.ty.ui_medium).color(t.text));
    sheet_button(body, a11y_label, false, k, on_press)
}

fn inline_primary_btn(
    key: String,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .min_h(36.0)
        .px(14.0)
        .py(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(text(label).font(k.ty.ui_medium).color(t.brand_fill_ink));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(t.brand_fill_hover)
            .press_fill(t.brand_fill_pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn inline_danger_btn(
    key: String,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .min_h(36.0)
        .px(14.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.42))
        .child(icons::svg(&icons::TRASH, 13.0, t.err).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.err));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(t.err.alpha(0.22))
            .press_fill(t.err.alpha(0.32));
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn inline_secondary_btn(
    key: String,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .min_h(36.0)
        .px(14.0)
        .py(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(text(label).font(k.ty.ui_medium).color(t.text));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn render_spend_limit_editor(
    s: &DesktopState,
    key_suffix: &str,
    target: SpendEditTarget,
    current_budget: Option<f64>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let parsed = parse_budget_draft(&s.budget_edit.text);
    let saving = s.usage_spend_ui.saving;
    let save_disabled = saving || parsed.is_err();

    let submit_target = target.clone();
    let save_target = target.clone();
    let clear_target = target;

    let input_wrap = el()
        .key(format!("spend-limit-input-{key_suffix}"))
        .w(136.0)
        .child(
            TextInput::new(&s.budget_edit)
                .placeholder("0.00")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.budget_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    if let Ok(val) = parse_budget_draft(&st.budget_edit.text) {
                        submit_spend_budget(st, submit_target.clone(), Some(val));
                    }
                })
                .build(k),
        );

    let save_btn = inline_primary_btn(
        format!("spend-limit-save-{key_suffix}"),
        if saving { "Saving…" } else { "Save" },
        save_disabled,
        k,
        t,
        move |st: &mut DesktopState| {
            if let Ok(val) = parse_budget_draft(&st.budget_edit.text) {
                submit_spend_budget(st, save_target.clone(), Some(val));
            }
        },
    );

    let mut controls = row()
        .key("controls")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(text("$").key("dollar").font(k.ty.ui_medium).color(t.muted))
        .child(input_wrap)
        .child(save_btn);

    if current_budget.is_some() {
        controls = controls.child(inline_danger_btn(
            format!("spend-limit-clear-{key_suffix}"),
            "Clear",
            saving,
            k,
            t,
            move |st: &mut DesktopState| {
                submit_spend_budget(st, clear_target.clone(), None);
            },
        ));
    }

    controls = controls.child(inline_secondary_btn(
        format!("spend-limit-cancel-{key_suffix}"),
        "Cancel",
        saving,
        k,
        t,
        |st: &mut DesktopState| {
            st.usage_spend_ui.cancel_edit(&mut st.budget_edit);
        },
    ));

    let mut box_col = col()
        .key(format!("spend-limit-editor-{key_suffix}"))
        .w_full()
        .min_w(0.0)
        .pt(10.0)
        .gap(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(controls);

    if let Err(Some(validation_msg)) = parsed {
        box_col = box_col.child(
            text(validation_msg)
                .key("validation")
                .font(k.ty.small)
                .color(t.warn)
                .wrap(),
        );
    }

    if let Some(err) = &s.usage_spend_ui.error {
        box_col = box_col.child(
            text(err)
                .key("error")
                .font(k.ty.small)
                .color(t.err)
                .wrap(),
        );
    }

    box_col
}

pub fn render_usage_spend_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();

    let can_refresh = s
        .app
        .usage_snapshot
        .as_ref()
        .is_some_and(|snap| snap.providers.iter().any(|p| p.refreshable == Some(true)));
    let refreshing = s.usage_spend_ui.loading_snapshot || s.usage_spend_ui.refreshing;
    let cooldown_left_ms = s.usage_spend_ui.cooldown_left_ms(s.now_secs);
    let refresh_disabled = refreshing || (can_refresh && cooldown_left_ms > 0);

    let header_actions = compact_icon_btn_disabled(
        "usage-refresh-all",
        &icons::RELOAD,
        13.5,
        "Refresh Usage",
        refresh_disabled,
        k,
        &t,
        move |st: &mut DesktopState| {
            if can_refresh {
                st.request_usage_refresh(None, true);
            } else {
                st.load_usage_snapshot(false);
            }
            st.dispatch(AppAction::LoadSpend);
        },
    );

    let header = modal_header(
        "usage-spend",
        &icons::DOLLAR,
        "Usage & Spend",
        Some("Provider rate-limit windows, session spend, and budgets"),
        Some(header_actions),
        k,
        &t,
    );

    let mut content = col().w_full().min_w(0.0).px(28.0).py(24.0).gap(20.0);

    if let Some(section) = codex::section(s, k, &t) {
        content = content.child(section);
    }

    // --- Section 1: Provider Rate-Limit Windows ---
    let section_subtitle = if refreshing {
        "Checking latest usage…".to_string()
    } else if s.usage_spend_ui.refresh_note == UsageRefreshNote::Cooldown && cooldown_left_ms > 0 {
        format!("Checked recently · try again in {}", in_words(cooldown_left_ms))
    } else if s.app.usage_snapshot.is_some() && !can_refresh {
        "From last response · sends no requests.".to_string()
    } else if cooldown_left_ms > 0 {
        format!("Refresh ready in {}", in_words(cooldown_left_ms))
    } else {
        "Live remaining quota across configured subscriptions and API keys.".to_string()
    };

    let mut usage_col = col().w_full().min_w(0.0).gap(12.0);

    if let UsageRefreshNote::Error(err_msg) = &s.usage_spend_ui.refresh_note {
        usage_col = usage_col.child(
            row()
                .key("usage-refresh-error")
                .w_full()
                .min_w(0.0)
                .px(14.0)
                .py(10.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.38))
                .child(icons::svg(&icons::ALERT, 14.0, t.warn).a11y_hidden())
                .child(
                    text(err_msg)
                        .font(k.ty.ui)
                        .color(t.warn)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        );
    }

    let active_model = s.app.active_room().and_then(|r| r.agent.model.as_ref());
    let active_provider_id = active_model.map(|m| m.provider.as_str());
    let active_model_id = active_model.map(|m| m.model_id.as_str());

    if let Some(snap) = &s.app.usage_snapshot {
        let now_ms = usage_server_now_ms(s, snap);
        if snap.providers.is_empty() && !refreshing {
            usage_col = usage_col.child(
                col().w_full().min_w(0.0).padding(10.0).child(
                    text("No provider rate-limit windows reported yet.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
            );
        } else {
            let mut current_view: Option<ProviderUsageView<'_>> = None;
            let mut other_views: Vec<ProviderUsageView<'_>> = Vec::new();
            for prov in &snap.providers {
                let is_current = active_provider_id == Some(prov.id.as_str());
                let view = provider_view(
                    prov,
                    now_ms,
                    if is_current { active_model_id } else { None },
                );
                if is_current && current_view.is_none() {
                    current_view = Some(view);
                } else {
                    other_views.push(view);
                }
            }
            sort_provider_views(&mut other_views);

            if let Some(cur) = current_view {
                usage_col = usage_col.child(render_usage_provider_card(
                    &cur,
                    now_ms,
                    true,
                    refreshing,
                    cooldown_left_ms,
                    k,
                    &t,
                ));
            }
            for view in &other_views {
                usage_col = usage_col.child(render_usage_provider_card(
                    view,
                    now_ms,
                    false,
                    refreshing,
                    cooldown_left_ms,
                    k,
                    &t,
                ));
            }
        }
    } else if !refreshing {
        usage_col = usage_col.child(
            col().w_full().min_w(0.0).padding(10.0).child(
                text("Usage snapshot not loaded yet. Click Refresh Usage above to query configured providers.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            ),
        );
    }

    content = content.child(section_card(
        &icons::PULSE,
        "Provider Rate-Limit Windows",
        &section_subtitle,
        usage_col,
        k,
        &t,
    ));

    // --- Section 2: Spend & Budgets ---
    let spend_body = if let Some(spend) = &s.app.spend_summary {
        render_spend_section(s, spend, k, &t)
    } else if refreshing {
        el()
    } else {
        col().w_full().min_w(0.0).padding(10.0).child(
            text("Spend summary not loaded yet. Click Refresh Usage above to load spend and budgets.")
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        )
    };

    content = content.child(section_card(
        &icons::DOLLAR,
        "Spend & Budgets",
        "Track session, team, and collaborator API costs and enforce spend limits.",
        spend_body,
        k,
        &t,
    ));

    let scroll_body = col()
        .key("usage-spend-scroll")
        .w_full()
        .min_w(0.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
        .pocket_scroll_bar(k);

    let done_btn = sheet_button(
        row()
            .key("usage-spend-done")
            .min_h(38.0)
            .px(16.0)
            .py(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .child(text("Done").font(k.ty.ui_medium).color(t.text)),
        "Done",
        false,
        k,
        close_modal,
    );

    let footer = row()
        .key("usage-spend-footer")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .justify_end()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(done_btn);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body)
        .child(footer);
    modal_shell("usage-spend", 880.0, 780.0, &t, card)
}

fn render_spend_section(s: &DesktopState, spend: &SpendSummary, k: &Kit, t: &PocketTokens) -> El {
    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");

    let mut counts = row().gap(6.0).items_center().flex_wrap();
    if !spend.teams.is_empty() {
        counts = counts.child(badge_pill(
            &format!(
                "{} {}",
                spend.teams.len(),
                if spend.teams.len() == 1 {
                    "team"
                } else {
                    "teams"
                }
            ),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    counts = counts
        .child(badge_pill(
            &format!(
                "{} {}",
                spend.sessions.len(),
                if spend.sessions.len() == 1 {
                    "session"
                } else {
                    "sessions"
                }
            ),
            t.muted,
            t.card,
            k,
            t,
        ))
        .child(badge_pill(
            &format!(
                "{} {}",
                spend.people.len(),
                if spend.people.len() == 1 {
                    "person"
                } else {
                    "people"
                }
            ),
            t.muted,
            t.card,
            k,
            t,
        ));

    let mut stack = col()
        .key("spend-section-stack")
        .w_full()
        .min_w(0.0)
        .gap(16.0);

    if let Some(total_spent) = spend.total {
        let total_banner = row()
            .key("spend-summary-banner")
            .w_full()
            .min_w(0.0)
            .px(18.0)
            .py(14.0)
            .gap(14.0)
            .items_center()
            .justify_between()
            .flex_wrap()
            .radius(t.r_card)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .child(
                col()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        text("Total Recorded Spend")
                            .font(k.ty.small_medium)
                            .color(t.muted),
                    )
                    .child(
                        text(format!("${total_spent:.2}"))
                            .font(k.ty.body_medium)
                            .color(t.text),
                    ),
            )
            .child(counts);
        stack = stack.child(total_banner);
    } else {
        stack = stack.child(counts.key("spend-summary-banner"));
    }

    stack = stack.child(
        text(
            "Billed to whoever requested the work. Past a limit, active runs stop, new messages are refused, and reports wait until the limit is raised.",
        )
        .key("spend-policy-note")
        .font(k.ty.caption())
        .color(t.muted)
        .wrap(),
    );

    // 1. People (matches web/sheets/spend.js:284-301)
    let people_max = spend
        .people
        .iter()
        .map(|p| p.spent)
        .fold(1.0_f64, f64::max);
    let mut people_col = col()
        .key("spend-people-group")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(
            text("People")
                .key("heading")
                .font(k.ty.ui_medium)
                .color(t.text),
        );
    if spend.people.is_empty() {
        people_col = people_col.child(
            text("No per-person spend breakdown available.")
                .key("empty")
                .font(k.ty.small)
                .color(t.faint),
        );
    } else {
        for person in &spend.people {
            people_col = people_col.child(render_person_spend_row(
                s, person, people_max, is_owner, k, t,
            ));
        }
    }
    stack = stack.child(people_col);

    // 2. Teams & Other sessions (matches web/sheets/spend.js:192-241)
    let member_ids: HashSet<ConversationId> = spend
        .teams
        .iter()
        .flat_map(|team| team.members.iter().map(|m| m.id))
        .collect();
    let budgets: HashMap<ConversationId, f64> = spend
        .sessions
        .iter()
        .filter_map(|sess| sess.budget.map(|b| (sess.id, b)))
        .collect();
    let single: Vec<&SpendSessionRow> = spend
        .sessions
        .iter()
        .filter(|sess| !member_ids.contains(&sess.id))
        .collect();
    let session_max = spend
        .sessions
        .iter()
        .map(|sess| sess.spent)
        .chain(spend.teams.iter().map(|team| team.spent))
        .fold(1.0_f64, f64::max);

    if !spend.teams.is_empty() {
        let mut teams_col = col()
            .key("spend-teams-group")
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(
                text("Teams")
                    .key("heading")
                    .font(k.ty.ui_medium)
                    .color(t.text),
            )
            .child(
                text("Includes visible subagents. The lead's limit applies to the whole team.")
                    .key("sub")
                    .font(k.ty.caption())
                    .color(t.faint)
                    .wrap(),
            );
        for team in &spend.teams {
            teams_col = teams_col.child(render_team_spend_card(
                s,
                spend,
                team,
                &budgets,
                session_max,
                is_owner,
                k,
                t,
            ));
        }
        stack = stack.child(teams_col);
    }

    if !single.is_empty() || spend.teams.is_empty() {
        let heading = if spend.teams.is_empty() {
            "Sessions"
        } else {
            "Other sessions"
        };
        let mut sessions_col = col()
            .key("spend-sessions-group")
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(
                text(heading)
                    .key("heading")
                    .font(k.ty.ui_medium)
                    .color(t.text),
            );
        if single.is_empty() {
            sessions_col = sessions_col.child(
                text("No sessions yet.")
                    .key("empty")
                    .font(k.ty.small)
                    .color(t.faint),
            );
        } else {
            for sess in single {
                sessions_col = sessions_col.child(render_session_spend_row(
                    s,
                    sess.id,
                    &sess.title,
                    sess.spent,
                    sess.budget,
                    session_max,
                    false,
                    is_owner,
                    format!("spend-sess-row-{}", sess.id),
                    k,
                    t,
                ));
            }
        }
        stack = stack.child(sessions_col);
    }

    stack
}

fn render_person_spend_row(
    s: &DesktopState,
    person: &SpendPersonRow,
    people_max: f64,
    is_owner: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_name = if person.name.trim().is_empty() {
        person.id.as_str()
    } else {
        person.name.as_str()
    };
    let can_edit = is_owner && person.id != s.app.user.id;
    let target = SpendEditTarget::Person(person.id.clone());
    let is_editing = can_edit && s.usage_spend_ui.editing.as_ref() == Some(&target);
    let (limit_label, limit_color) = spend_limit_label_and_color(person.spent, person.budget, t);
    let amount_color = spend_amount_color(person.spent, person.budget, t);

    let mut top_row = row()
        .key("header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            text(display_name)
                .key("name")
                .font(k.ty.ui_compact)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(spend_amount(person.spent, amount_color, k));

    if !is_editing {
        top_row = top_row.child(
            text(limit_label)
                .key("limit")
                .font(k.ty.small)
                .color(limit_color),
        );
        if can_edit {
            let pid = person.id.clone();
            let current = person.budget;
            top_row = top_row.child(edit_limit_btn(
                format!("spend-person-edit-{}", person.id),
                format!("Edit limit for {display_name}"),
                k,
                t,
                move |st: &mut DesktopState| {
                    st.usage_spend_ui.begin_edit(
                        SpendEditTarget::Person(pid.clone()),
                        current,
                        &mut st.budget_edit,
                    );
                },
            ));
        }
    }

    let mut card = col()
        .key(format!("spend-person-row-{}", person.id))
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(top_row)
        .child(spend_usage_bar(person.spent, person.budget, people_max, k).key("bar"));

    if is_editing {
        card = card.child(render_spend_limit_editor(
            s,
            &format!("person-{}", person.id),
            target,
            person.budget,
            k,
            t,
        ));
    }

    card
}

#[allow(clippy::too_many_arguments)]
fn render_team_spend_card(
    s: &DesktopState,
    spend: &SpendSummary,
    team: &SpendTeamRow,
    budgets: &HashMap<ConversationId, f64>,
    session_max: f64,
    is_owner: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let lead_id = team.lead;
    let team_title = team
        .members
        .first()
        .map(|m| m.title.as_str())
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            spend
                .sessions
                .iter()
                .find(|sess| sess.id == lead_id)
                .map(|sess| sess.title.as_str())
                .filter(|title| !title.trim().is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| format!("Session #{lead_id}"));
    let count_label = format!(
        "{} {}",
        team.members.len(),
        if team.members.len() == 1 {
            "session"
        } else {
            "sessions"
        }
    );
    let team_budget = budgets.get(&lead_id).copied();
    let is_open = s.usage_spend_ui.expanded_teams.contains(&lead_id);
    let target = SpendEditTarget::Session(lead_id);
    let is_editing = is_owner && s.usage_spend_ui.editing.as_ref() == Some(&target);
    let (limit_label, limit_color) = spend_limit_label_and_color(team.spent, team_budget, t);
    let amount_color = spend_amount_color(team.spent, team_budget, t);

    let toggle_label = format!("Team total · {team_title} ({count_label})");
    let toggle_body = row()
        .key(format!("spend-team-toggle-{lead_id}"))
        .w_full()
        .min_w(0.0)
        .min_h(36.0)
        .gap(8.0)
        .py(6.0)
        .px(8.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(
            icons::svg(
                if is_open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                },
                13.0,
                t.muted,
            )
            .a11y_hidden(),
        )
        .child(
            text(format!("Team total · {team_title}"))
                .font(k.ty.ui_compact)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(&count_label)
                .font(k.ty.small)
                .color(t.muted)
                .a11y_hidden(),
        );
    let toggle_btn = el().key("toggle-wrap").grow(1.0).min_w(0.0).child(sheet_toggle(
        toggle_body,
        toggle_label,
        None,
        is_open,
        k,
        move |st: &mut DesktopState| {
            st.usage_spend_ui.toggle_team(lead_id);
        },
    ));

    let mut header_row = row()
        .key("header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(toggle_btn)
        .child(spend_amount(team.spent, amount_color, k));

    if !is_editing {
        header_row = header_row.child(
            text(limit_label)
                .key("limit")
                .font(k.ty.small)
                .color(limit_color),
        );
        if is_owner {
            header_row = header_row.child(edit_limit_btn(
                format!("spend-team-edit-{lead_id}"),
                format!("Edit team limit for {team_title}"),
                k,
                t,
                move |st: &mut DesktopState| {
                    st.usage_spend_ui.begin_edit(
                        SpendEditTarget::Session(lead_id),
                        team_budget,
                        &mut st.budget_edit,
                    );
                },
            ));
        }
    }

    let mut card = col()
        .key(format!("spend-team-card-{lead_id}"))
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(header_row)
        .child(spend_usage_bar(team.spent, team_budget, session_max, k).key("bar"));

    if is_editing {
        card = card.child(render_spend_limit_editor(
            s,
            &format!("sess-{lead_id}"),
            target,
            team_budget,
            k,
            t,
        ));
    }

    if is_open {
        let mut members_col = col()
            .key(format!("spend-team-members-{lead_id}"))
            .w_full()
            .min_w(0.0)
            .pt(6.0)
            .pl(14.0)
            .gap(5.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
        for member in &team.members {
            let is_lead = member.id == lead_id;
            let member_budget = if is_lead {
                None
            } else {
                budgets.get(&member.id).copied()
            };
            members_col = members_col.child(render_session_spend_row(
                s,
                member.id,
                &member.title,
                member.spent,
                member_budget,
                session_max,
                is_lead,
                is_owner,
                format!("spend-team-member-{lead_id}-{}", member.id),
                k,
                t,
            ));
        }
        card = card.child(members_col);
    }

    card
}

#[allow(clippy::too_many_arguments)]
fn render_session_spend_row(
    s: &DesktopState,
    sid: ConversationId,
    raw_title: &str,
    spent: f64,
    budget: Option<f64>,
    session_max: f64,
    is_team_lead: bool,
    is_owner: bool,
    row_key: String,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = if raw_title.trim().is_empty() {
        format!("Session #{sid}")
    } else {
        raw_title.to_string()
    };
    let can_edit = is_owner && !is_team_lead;
    let target = SpendEditTarget::Session(sid);
    let is_editing = can_edit && s.usage_spend_ui.editing.as_ref() == Some(&target);
    let (limit_label, limit_color) = spend_limit_label_and_color(spent, budget, t);
    let amount_color = spend_amount_color(spent, budget, t);

    let mut top_row = row()
        .key("header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            text(&title)
                .key("title")
                .font(k.ty.ui_compact)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(spend_amount(spent, amount_color, k));

    if is_team_lead {
        top_row = top_row.child(text("Team lead").key("lead-tag").font(k.ty.small).color(t.muted));
    } else if !is_editing {
        top_row = top_row.child(
            text(limit_label)
                .key("limit")
                .font(k.ty.small)
                .color(limit_color),
        );
        if can_edit {
            top_row = top_row.child(edit_limit_btn(
                format!("spend-sess-edit-{sid}"),
                format!("Edit limit for {title}"),
                k,
                t,
                move |st: &mut DesktopState| {
                    st.usage_spend_ui.begin_edit(
                        SpendEditTarget::Session(sid),
                        budget,
                        &mut st.budget_edit,
                    );
                },
            ));
        }
    }

    let mut card = col()
        .key(row_key)
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .radius(t.r_control)
        .fill(if is_team_lead { t.card } else { t.well })
        .border(1.0, t.hair)
        .child(top_row)
        .child(spend_usage_bar(spent, budget, session_max, k).key("bar"));

    if is_editing {
        card = card.child(render_spend_limit_editor(
            s,
            &format!("sess-{sid}"),
            target,
            budget,
            k,
            t,
        ));
    }

    card
}

fn render_usage_provider_card(
    view: &ProviderUsageView<'_>,
    now_ms: u64,
    in_session: bool,
    refreshing: bool,
    cooldown_left_ms: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let prov = view.provider;
    let display_name = provider_display_name(prov);
    let kind_label = provider_kind_label(&prov.kind);

    let mut header_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(
            text(display_name)
                .font(k.ty.ui_medium)
                .color(t.text)
                .fluid()
                .truncate(),
        );

    if in_session {
        header_left = header_left.child(badge_pill(
            "In this session",
            t.brand,
            t.brand_soft,
            k,
            t,
        ));
    }

    if !kind_label.is_empty() {
        let is_sub = kind_label.eq_ignore_ascii_case("subscription");
        header_left = header_left.child(badge_pill(
            kind_label,
            if is_sub { t.link } else { t.muted },
            if is_sub { t.brand_soft } else { t.card },
            k,
            t,
        ));
    }

    let state_badge = match view.state {
        ProviderUsageState::Limited => Some(("Limited", t.err, t.err_soft)),
        ProviderUsageState::Low => Some(("Low", t.warn, t.warn_soft)),
        ProviderUsageState::Reset => Some(("Reset", t.muted, t.card)),
        ProviderUsageState::NoData => Some(("No data", t.muted, t.card)),
        ProviderUsageState::NotReported => Some(("Not reported", t.muted, t.card)),
        ProviderUsageState::Ok => None,
    };
    if let Some((label, fg, bg)) = state_badge {
        header_left = header_left.child(badge_pill(label, fg, bg, k, t));
    }

    if let Some(as_of) = prov.as_of
        && now_ms > 0
        && now_ms >= as_of
    {
        header_left = header_left.child(
            text(format!("as of {}", ago_words(now_ms - as_of)))
                .font(k.ty.small)
                .color(t.faint),
        );
    }

    let mut header_row = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(header_left);

    let is_refreshable = prov.refreshable == Some(true);
    if is_refreshable {
        let pid = prov.id.clone();
        let disabled = refreshing || cooldown_left_ms > 0;
        header_row = header_row.child(compact_icon_btn_disabled(
            format!("usage-prov-refresh-{}", prov.id),
            &icons::RELOAD,
            13.0,
            "Refresh",
            disabled,
            k,
            t,
            move |st: &mut DesktopState| {
                st.request_usage_refresh(Some(pid.clone()), true);
            },
        ));
    }

    let mut card = col()
        .key(format!("usage-prov-card-{}", prov.id))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, if in_session { t.brand.alpha(0.32) } else { t.hair })
        .child(header_row);

    let show_windows = !prov.windows.is_empty()
        && !prov.status.eq_ignore_ascii_case("no-data")
        && !prov.status.eq_ignore_ascii_case("not-reported");

    if show_windows {
        for (idx, win) in prov.windows.iter().enumerate() {
            card = card.child(render_usage_window_row(&prov.id, idx, win, now_ms, k, t));
        }
    } else {
        card = card.child(
            text(silent_provider_note(&prov.status, is_refreshable, refreshing))
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }

    if let Some(held) = view.held {
        let hold_text = if now_ms > 0 && held.until > now_ms {
            format!(
                "{}. Runs wait here and try again in {}.",
                held.reason,
                in_words(held.until - now_ms)
            )
        } else {
            format!("{}. Runs wait here.", held.reason)
        };
        card = card.child(
            row()
                .key(format!("usage-prov-held-{}", prov.id))
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::CLOCK, 12.0, t.err).a11y_hidden())
                .child(
                    text(hold_text)
                        .font(k.ty.small)
                        .color(t.err)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        );
    }

    for (h_idx, words) in model_hold_words(view, now_ms).into_iter().enumerate() {
        card = card.child(
            row()
                .key(format!("usage-prov-model-hold-{}-{h_idx}", prov.id))
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::CLOCK, 12.0, t.err).a11y_hidden())
                .child(
                    text(words)
                        .font(k.ty.small)
                        .color(t.err)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        );
    }

    card
}

fn render_usage_window_row(
    prov_id: &str,
    idx: usize,
    win: &UsageWindow,
    now_ms: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = if !win.label.trim().is_empty() {
        win.label.as_str()
    } else if !win.tag.trim().is_empty() {
        win.tag.as_str()
    } else {
        "Window"
    };

    let state = window_state(win, now_ms);
    let stale = state == WindowState::Reset;

    let (state_color, tone) = match state {
        WindowState::Limited => (t.err, pp_design::ProgressTone::Err),
        WindowState::Low => (t.warn, pp_design::ProgressTone::Warn),
        WindowState::Reset => (t.muted, pp_design::ProgressTone::Accent),
        WindowState::Ok => (t.text, pp_design::ProgressTone::Accent),
    };

    let pct = window_percent_used(win);
    let has_percent = pct.is_some();

    let right_text = if stale {
        "—".to_string()
    } else if let Some(pct) = pct {
        format!("{pct} used")
    } else if let Some(short) = window_detail_short(win) {
        short.to_string()
    } else {
        "—".to_string()
    };

    let mut label_row = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(t.body)
                .fluid()
                .truncate(),
        );

    if has_percent && !win.tag.trim().is_empty() && win.tag != title {
        label_row = label_row.child(badge_pill(&win.tag, t.muted, t.card, k, t));
    }
    if let Some(model) = win.model.as_deref()
        && !model.trim().is_empty()
    {
        label_row = label_row.child(badge_pill(model, t.faint, t.card, k, t));
    }
    match state {
        WindowState::Limited => {
            label_row = label_row.child(badge_pill("Limited", t.err, t.err_soft, k, t));
        }
        WindowState::Low => {
            label_row = label_row.child(badge_pill("Low", t.warn, t.warn_soft, k, t));
        }
        WindowState::Reset => {
            label_row = label_row.child(badge_pill("Reset", t.muted, t.card, k, t));
        }
        WindowState::Ok => {}
    }

    let mut value = text(right_text).font(k.ty.mono).color(state_color);
    if has_percent {
        value = value
            .min_w(rune::text::measure("100% used", &[], k.ty.mono, None).0)
            .align(rune::Align::End);
    }
    let mut item = col()
        .key(format!("usage-win-{prov_id}-{idx}-{}", win.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .items_center()
                .justify_between()
                .gap(10.0)
                .child(label_row)
                .child(value),
        );

    if let Some(frac) = if stale {
        Some(0.0)
    } else {
        window_used_share(win)
    } {
        let bar = progress_bar(format!("{prov_id} {title} used"), frac, 10.0, tone, k)
            .key(format!("usage-win-bar-{prov_id}-{idx}-{}", win.id));
        item = item.child(if stale { bar.a11y_hidden() } else { bar });
    }

    let detail = win.detail.as_deref().map(str::trim).filter(|d| !d.is_empty());
    let sub = if stale {
        Some("Reset · updates on next response".to_string())
    } else if let Some(reset_at) = win.reset_at
        && now_ms > 0
        && reset_at > now_ms
    {
        let prefix = detail.map(|d| format!("{d} · ")).unwrap_or_default();
        Some(format!("{prefix}Resets in {}", in_words(reset_at - now_ms)))
    } else {
        detail.map(str::to_string)
    };

    if let Some(sub_text) = sub {
        item = item.child(
            text(sub_text)
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }

    item
}

#[cfg(test)]
mod b212e_tests {
    use pp_protocol::types::{ServerEvent, SpendSummary};
    use pp_state::ActiveModal;
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::*;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::{BackendCommand, BackendEvent};

    fn collect_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn scroll_into_view(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let viewport = find_el(rt, "usage-spend-scroll").rect;
        let (cx, cy) = (viewport[0] + viewport[2] * 0.5, viewport[1] + viewport[3] * 0.5);
        for _ in 0..20 {
            let r = find_el(rt, key).rect;
            if r[1] >= viewport[1] + 4.0 && r[1] + r[3] <= viewport[1] + viewport[3] - 4.0 {
                break;
            }
            let delta = if r[1] + r[3] > viewport[1] + viewport[3] - 4.0 {
                -180.0
            } else {
                180.0
            };
            rt.wheel(cx, cy, delta);
            *clock += 0.1;
            rt.frame(*clock);
        }
        for _ in 0..3 {
            *clock += 0.1;
            rt.frame(*clock);
        }
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        scroll_into_view(rt, key, clock);
        rt.click(key);
        *clock += 0.1;
        rt.frame(*clock);
        *clock += 0.1;
        rt.frame(*clock);
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn seeded_spend_summary() -> SpendSummary {
        serde_json::from_value(json!({
            "total": 0.77,
            "sessions": [
                {
                    "id": 1,
                    "title": "Pi Pocket Polish Audit & Layout Stress",
                    "spent": 0.59,
                    "budget": 5.0
                },
                {
                    "id": 2,
                    "title": "Linked: Security Header Audit",
                    "spent": 0.0
                },
                {
                    "id": 3,
                    "title": "Rune Text Wrapping Investigation",
                    "spent": 0.14
                },
                {
                    "id": 4,
                    "title": "Billing Webhook Retry Worker",
                    "spent": 0.04,
                    "budget": 2.5
                }
            ],
            "teams": [
                {
                    "lead": 1,
                    "spent": 0.59,
                    "members": [
                        {
                            "id": 1,
                            "title": "Pi Pocket Polish Audit & Layout Stress",
                            "spent": 0.59
                        },
                        {
                            "id": 2,
                            "title": "Linked: Security Header Audit",
                            "spent": 0.0
                        }
                    ]
                }
            ],
            "people": [
                { "id": "u-owner", "name": "Owner", "spent": 0.77 },
                { "id": "u-alex", "name": "Alex Rivera", "spent": 0.12, "budget": 12.0 },
                { "id": "u-sam", "name": "Sam Patel", "spent": 0.0 }
            ]
        }))
        .expect("seeded SpendSummary JSON")
    }

    fn run_usage(
        role: &str,
        user_id: &str,
        size: (f32, f32),
    ) -> (Runtime<DesktopState>, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.id = user_id.to_string();
        st.app.user.role = role.to_string();
        st.app.spend_summary = Some(seeded_spend_summary());
        st.app.active_modal = Some(ActiveModal::UsageSpend);
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        (rt, rx)
    }

    #[test]
    fn inline_budget_buttons_only_respond_when_enabled() {
        let mut rt = Runtime::new(
            DesktopState::default(),
            |s, _| {
                let k = build_kit_cached_for_state(s);
                let t = k.ext::<PocketTokens>();
                row()
                    .child(inline_primary_btn("save".into(), "Save", false, &k, &t, |_| {}))
                    .child(inline_secondary_btn("cancel".into(), "Cancel", false, &k, &t, |_| {}))
                    .child(inline_primary_btn("off".into(), "Save", true, &k, &t, |_| {}))
            },
            (400.0, 80.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let k = build_kit_cached_for_state(&rt.state);
        let t = k.ext::<PocketTokens>();
        for (key, hover, press) in [
            ("save", t.brand_fill_hover, t.brand_fill_pressed),
            ("cancel", k.c.hover, k.c.pressed),
            ("off", t.brand_fill, t.brand_fill),
        ] {
            let [x, y, w, h] = find_el(&rt, key).rect;
            let (x, y) = (x + w / 2.0, y + h / 2.0);
            rt.pointer_move(x, y);
            rt.frame(0.5);
            assert!(color_close(find_el(&rt, key).effective_fill.unwrap(), hover));
            rt.pointer_down(x, y);
            rt.frame(0.5);
            assert!(color_close(find_el(&rt, key).effective_fill.unwrap(), press));
            rt.pointer_up(x, y);
            rt.frame(0.5);
        }
    }

    #[test]
    fn b212e_p172_owner_sees_edit_on_person_rows_and_viewer_does_not() {
        let (owner_rt, _rx) = run_usage("owner", "u-owner", (1280.0, 800.0));
        let owner_texts = collect_texts(&owner_rt);
        assert!(
            owner_texts.iter().any(|t| t == "no limit"),
            "P-172: expected 'no limit' on person rows without a budget; got {owner_texts:?}"
        );
        assert!(
            owner_texts.iter().any(|t| t == "limit $12.00"),
            "P-172: expected 'limit $12.00' on person row with budget; got {owner_texts:?}"
        );
        assert!(
            owner_rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-person-edit-u-alex")),
            "P-172: owner must see Edit button on non-owner person row"
        );
        assert!(
            owner_rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-person-edit-u-sam")),
            "P-172: owner must see Edit button on viewer person row"
        );
        assert!(
            !owner_rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-person-edit-u-owner")),
            "P-172: owner must not see Edit button on their own row"
        );

        let (viewer_rt, _rx2) = run_usage("viewer", "u-sam", (1280.0, 800.0));
        assert!(
            !viewer_rt.elements().iter().any(|e| {
                !e.exiting
                    && e.key.as_deref().is_some_and(|k| {
                        k.starts_with("spend-person-edit-")
                            || k.starts_with("spend-sess-edit-")
                            || k.starts_with("spend-team-edit-")
                    })
            }),
            "P-172: viewer must not see Edit buttons on person, team, or session rows"
        );
    }

    #[test]
    fn b212e_p172_person_edit_save_clear_and_cancel_dispatch_commands() {
        let (mut rt, mut rx) = run_usage("owner", "u-owner", (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 1.0;

        // Open editor for Alex Rivera (existing budget 12.0 -> prefilled "12")
        click_key(&mut rt, "spend-person-edit-u-alex", &mut clock);
        assert_eq!(rt.state.budget_edit.text, "12");
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-limit-save-person-u-alex")),
            "P-172: Save button must appear when editing person limit"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-limit-clear-person-u-alex")),
            "P-172: Clear button must appear when editing a person who has a budget"
        );

        // Invalid input disables Save and shows "More than $0"
        rt.update(|st, _| *st.budget_edit = TextEdit::new("0"));
        clock += 0.1;
        rt.frame(clock);
        assert!(
            collect_texts(&rt).iter().any(|t| t == "More than $0"),
            "P-172: non-positive budget should show 'More than $0'"
        );
        click_key(&mut rt, "spend-limit-save-person-u-alex", &mut clock);
        assert!(
            rx.try_recv().is_err(),
            "P-172: disabled Save must not dispatch a command"
        );

        // Valid input dispatches SetPersonBudget { person: "u-alex", budget: Some(25.5) }
        rt.update(|st, _| *st.budget_edit = TextEdit::new("25.50"));
        clock += 0.1;
        rt.frame(clock);
        click_key(&mut rt, "spend-limit-save-person-u-alex", &mut clock);
        match rx.try_recv().expect("expected SetPersonBudget command") {
            BackendCommand::SetPersonBudget { person, budget } => {
                assert_eq!(person, "u-alex");
                assert_eq!(budget, Some(25.5));
            }
            other => panic!("expected SetPersonBudget, got {other:?}"),
        }

        // Simulate failure -> inline error shown, editor stays open
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::SpendBudgetFailed {
                error: "Only the owner can do that".to_string(),
            });
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(!rt.state.usage_spend_ui.saving);
        assert!(
            collect_texts(&rt)
                .iter()
                .any(|t| t == "Only the owner can do that"),
            "P-172: save failure must display user-facing error inline"
        );

        // Clear dispatches SetPersonBudget { person: "u-alex", budget: None }
        click_key(&mut rt, "spend-limit-clear-person-u-alex", &mut clock);
        match rx.try_recv().expect("expected Clear SetPersonBudget command") {
            BackendCommand::SetPersonBudget { person, budget } => {
                assert_eq!(person, "u-alex");
                assert_eq!(budget, None);
            }
            other => panic!("expected SetPersonBudget(None), got {other:?}"),
        }

        // Simulate success -> editor closes and updated summary applies
        let updated: SpendSummary = serde_json::from_value(json!({
            "total": 0.77,
            "sessions": [],
            "teams": [],
            "people": [
                { "id": "u-owner", "name": "Owner", "spent": 0.77 },
                { "id": "u-alex", "name": "Alex Rivera", "spent": 0.12 }
            ]
        }))
        .unwrap();
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::Server(ServerEvent::SpendLoaded(updated)));
            st.apply_backend_event(BackendEvent::SpendBudgetSaved);
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(rt.state.usage_spend_ui.editing.is_none());
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-limit-save-person-u-alex")),
            "P-172: editor must close after SpendBudgetSaved"
        );
    }

    #[test]
    fn b212e_x16_spend_groups_team_sessions_like_web() {
        let (mut rt, mut rx) = run_usage("owner", "u-owner", (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 1.0;

        // Collapsed by default: Teams section, Team total row, and Other sessions;
        // team members (id 1 and id 2) are NOT duplicated in Other sessions.
        let texts = collect_texts(&rt);
        assert!(
            texts.iter().any(|t| t == "Teams"),
            "X-16: expected Teams section for linked sessions; got {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t == "Team total · Pi Pocket Polish Audit & Layout Stress"),
            "X-16: expected Team total row for lead session; got {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Other sessions"),
            "X-16: expected 'Other sessions' heading when teams are present; got {texts:?}"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-row-1")),
            "X-16: team lead session 1 must not appear in Other sessions"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-row-2")),
            "X-16: linked team member session 2 must not appear in Other sessions"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-row-3")),
            "X-16: standalone session 3 must appear in Other sessions"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-team-members-1")),
            "X-16: team members must start collapsed (matching web default)"
        );

        // Expanding the team reveals its members: lead shows "Team lead" (no Edit),
        // non-lead member shows "no limit" and Edit.
        click_key(&mut rt, "spend-team-toggle-1", &mut clock);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-team-members-1")),
            "X-16: clicking team toggle must expand members"
        );
        let open_texts = collect_texts(&rt);
        assert!(
            open_texts.iter().any(|t| t == "Team lead"),
            "X-16: lead member row must show 'Team lead'; got {open_texts:?}"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-edit-1")),
            "X-16: lead member row inside team must not have its own Edit button"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-edit-2")),
            "X-16: non-lead team member must have an Edit button for the owner"
        );

        // Editing the team total limit targets the lead session (id 1) with current budget 5.0
        click_key(&mut rt, "spend-team-edit-1", &mut clock);
        assert_eq!(rt.state.budget_edit.text, "5");
        rt.update(|st, _| *st.budget_edit = TextEdit::new("9.5"));
        clock += 0.1;
        rt.frame(clock);
        click_key(&mut rt, "spend-limit-save-sess-1", &mut clock);
        match rx.try_recv().expect("expected team lead SetSessionBudget") {
            BackendCommand::App(AppAction::SetSessionBudget { session, budget }) => {
                assert_eq!(session, 1);
                assert_eq!(budget, Some(9.5));
            }
            other => panic!("expected App(SetSessionBudget), got {other:?}"),
        }

        // Without teams, heading is "Sessions" (no "Teams" section)
        let (no_team_rt, _rx2) = {
            let mut st = DesktopState::new_with_demo(None, None, false);
            st.app.user.role = "owner".to_string();
            st.app.spend_summary = Some(
                serde_json::from_value(json!({
                    "total": 0.14,
                    "sessions": [
                        { "id": 3, "title": "Standalone Session", "spent": 0.14 }
                    ],
                    "teams": [],
                    "people": []
                }))
                .unwrap(),
            );
            st.app.active_modal = Some(ActiveModal::UsageSpend);
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1280.0, 800.0),
                Env::new(true, 1.0),
            );
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }
            (rt, ())
        };
        let no_team_texts = collect_texts(&no_team_rt);
        assert!(
            !no_team_texts.iter().any(|t| t == "Teams"),
            "X-16: no Teams heading when teams is empty"
        );
        assert!(
            no_team_texts.iter().any(|t| t == "Sessions"),
            "X-16: heading must be 'Sessions' when teams is empty"
        );
    }

    #[test]
    fn b212e_a11y_keyboard_and_layout_overflow_check() {
        for size in [(1280.0, 800.0), (900.0, 700.0)] {
            let (mut rt, _rx) = run_usage("owner", "u-owner", size);
            let ring_color = build_kit_cached_for_state(&rt.state).c.border_focus;
            let mut clock = 1.0;

            // Expand team and open person editor to check every new control at once
            click_key(&mut rt, "spend-team-toggle-1", &mut clock);
            click_key(&mut rt, "spend-person-edit-u-alex", &mut clock);

            assert_no_horizontal_overflow(
                &rt,
                "usage-spend-panel",
                &format!("UsageSpend {}x{}", size.0, size.1),
            );

            for key in [
                "spend-person-edit-u-sam",
                "spend-limit-save-person-u-alex",
                "spend-limit-clear-person-u-alex",
                "spend-limit-cancel-person-u-alex",
                "spend-team-toggle-1",
                "spend-team-edit-1",
                "spend-sess-edit-2",
                "spend-sess-edit-3",
            ] {
                let info = find_el(&rt, key);
                assert_eq!(
                    info.role, "button",
                    "control `{key}` must have button role"
                );
                assert!(
                    info.focusable,
                    "control `{key}` must be keyboard focusable"
                );
                let name = info
                    .accessible_name
                    .clone()
                    .or(info.label.clone())
                    .unwrap_or_default();
                assert!(
                    !name.trim().is_empty(),
                    "control `{key}` must have a non-empty accessible name"
                );
            }

            let bad_a11y: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::LabelInNameMismatch
                    )
                })
                .filter(|i| {
                    i.key.as_deref().is_some_and(|k| {
                        k.starts_with("spend-") || k.starts_with("usage-")
                    })
                })
                .collect();
            assert!(
                bad_a11y.is_empty(),
                "B2-12e: Usage & Spend controls must have zero a11y issues: {bad_a11y:#?}"
            );

            // Tab reaches spend-team-toggle-1 with the kit focus ring, and Space toggles it
            let mut reached = false;
            for _ in 0..40 {
                key_press(&mut rt, Key::Tab, &mut clock);
                if rt.presented_focus_key() == Some("spend-team-toggle-1") {
                    reached = true;
                    break;
                }
            }
            assert!(
                reached,
                "X-16: Tab must reach `spend-team-toggle-1`; final focus = {:?}",
                rt.presented_focus_key()
            );
            assert!(
                has_kit_focus_ring(&mut rt, clock, ring_color),
                "X-16: Tab-focused `spend-team-toggle-1` must paint the kit focus ring"
            );
            let before_open = rt.state.usage_spend_ui.expanded_teams.contains(&1);
            key_press(&mut rt, Key::Text(" ".into()), &mut clock);
            assert_ne!(
                rt.state.usage_spend_ui.expanded_teams.contains(&1),
                before_open,
                "X-16: Space must toggle focused team expand button"
            );
            // Return also toggles it back
            key_press(&mut rt, Key::Enter, &mut clock);
            assert_eq!(
                rt.state.usage_spend_ui.expanded_teams.contains(&1),
                before_open,
                "X-16: Return must toggle focused team expand button"
            );
        }
    }

    #[test]
    fn b212e_long_server_text_no_overflow() {
        let long_name = "VeryLongCollaboratorNameWithoutSpaces_".repeat(5);
        let long_title = "VeryLongTeamLeadSessionTitleWithoutBreaks_".repeat(5);
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.app.spend_summary = Some(
            serde_json::from_value(json!({
                "total": 1234.56,
                "sessions": [
                    { "id": 10, "title": long_title, "spent": 900.0, "budget": 1000.0 },
                    { "id": 11, "title": format!("Child_{long_title}"), "spent": 100.0 },
                    { "id": 12, "title": format!("Single_{long_title}"), "spent": 50.0, "budget": 75.0 }
                ],
                "teams": [
                    {
                        "lead": 10,
                        "spent": 1000.0,
                        "members": [
                            { "id": 10, "title": long_title, "spent": 900.0 },
                            { "id": 11, "title": format!("Child_{long_title}"), "spent": 100.0 }
                        ]
                    }
                ],
                "people": [
                    { "id": "u-owner", "name": "Owner", "spent": 1000.0 },
                    { "id": "u-long", "name": long_name, "spent": 234.56, "budget": 500.0 }
                ]
            }))
            .unwrap(),
        );
        st.usage_spend_ui.expanded_teams.insert(10);
        st.app.active_modal = Some(ActiveModal::UsageSpend);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (900.0, 700.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        assert_no_horizontal_overflow(&rt, "usage-spend-panel", "UsageSpend long server text 900x700");
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn subscription_snapshot_no_data(at: u64) -> pp_protocol::types::UsageSnapshot {
        serde_json::from_value(json!({
            "at": at,
            "providers": [
                {
                    "id": "anthropic",
                    "name": "Anthropic",
                    "kind": "subscription",
                    "status": "no-data",
                    "refreshable": true,
                    "windows": []
                },
                {
                    "id": "openrouter",
                    "name": "OpenRouter",
                    "kind": "key",
                    "status": "not-reported",
                    "windows": []
                }
            ]
        }))
        .expect("subscription no-data snapshot")
    }

    fn subscription_snapshot_populated(at: u64) -> pp_protocol::types::UsageSnapshot {
        serde_json::from_value(json!({
            "at": at,
            "providers": [
                {
                    "id": "anthropic",
                    "name": "Anthropic",
                    "kind": "subscription",
                    "status": "reported",
                    "asOf": at,
                    "refreshable": true,
                    "windows": [
                        {
                            "id": "5h",
                            "tag": "5h",
                            "label": "5-hour window",
                            "left": 59,
                            "resetAt": at + 3 * 3_600_000,
                            "state": "ok"
                        },
                        {
                            "id": "7d_sonnet",
                            "tag": "7d",
                            "label": "Weekly window (Sonnet)",
                            "left": 0,
                            "tiny": true,
                            "resetAt": at + 2 * 86_400_000,
                            "model": "sonnet",
                            "state": "low"
                        }
                    ],
                    "modelHolds": [
                        {
                            "modelId": "claude-opus-4-6",
                            "until": at + 72 * 60_000,
                            "reason": "Opus limit"
                        }
                    ]
                },
                {
                    "id": "openai-codex",
                    "name": "Codex",
                    "kind": "subscription",
                    "status": "reported",
                    "asOf": at - 120_000,
                    "refreshable": true,
                    "windows": [
                        {
                            "id": "5h",
                            "tag": "5h",
                            "label": "5-hour window",
                            "left": 80,
                            "resetAt": at - 5_000,
                            "state": "ok"
                        }
                    ]
                }
            ]
        }))
        .expect("populated subscription snapshot")
    }

    fn codex_hello(role: &str, module: &str) -> BackendEvent {
        let hello = serde_json::from_value(json!({
            "connection": "remote-1",
            "user": {"id":"u-owner", "name":"Alice", "role":role},
            "server": {"ui":[{"module": module}]}
        }))
        .unwrap();
        BackendEvent::Server(ServerEvent::Hello(Box::new(hello)))
    }

    fn codex_reply(request_id: uuid::Uuid) -> BackendEvent {
        BackendEvent::CodexUsageLoaded {
            request_id,
            result: Ok(pp_protocol::types::CodexUsage {
                at: 1_797_500_000_000,
                limits: serde_json::from_value(json!([
                    {"label":"5 hours", "percent":23, "level":"ok", "resetsAt":"2026-12-20T10:30:00.000Z"},
                    {"label":"Model X, Week", "percent":91, "level":"critical"}
                ]))
                .unwrap(),
            }),
        }
    }

    fn codex_request(
        rx: &mut mpsc::UnboundedReceiver<BackendCommand>,
        expect_fresh: bool,
    ) -> uuid::Uuid {
        let mut requests = drain_cmds(rx).into_iter().filter_map(|cmd| match cmd {
            BackendCommand::LoadCodexUsage {
                connection,
                request_id,
                fresh,
            } => {
                assert_eq!(fresh, expect_fresh);
                assert_eq!(connection, "remote-1");
                Some(request_id)
            }
            _ => None,
        });
        let request = requests.next().expect("one Codex request");
        assert!(requests.next().is_none());
        request
    }

    #[test]
    fn codex_usage_requires_explicit_intent_and_keeps_provider_accounts_separate() {
        for size in [(860.0, 560.0), (1440.0, 900.0)] {
            let (mut rt, mut rx) = run_usage("owner", "u-owner", size);
            rt.update(|s, _| {
                s.app.connection = pp_state::ConnectionStatus::Connected {
                    url: "https://remote.example".into(),
                };
                s.take_backend_event(codex_hello("owner", "subscription-usage"));
                s.open_usage_spend_modal();
                s.app.usage_snapshot = Some(serde_json::from_value(json!({
                    "at": 1_797_500_000_000_u64,
                    "providers": [
                        {"id":"openai", "name":"OpenAI", "kind":"key", "status":"reported",
                         "windows":[{"id":"api", "label":"API window", "left":34}]},
                        {"id":"openai-codex", "name":"Pi Codex", "kind":"subscription", "status":"no-data"}
                    ]
                })).unwrap());
                s.take_backend_event(BackendEvent::UsageLoaded);
            });
            let mut clock = 1.0;
            rt.frame(clock);
            let button = find_el(&rt, "usage-codex-check");
            assert_eq!(button.role, "button");
            assert!(button.focusable && button.target[3] >= 36.0);
            assert_eq!(button.accessible_name.as_deref(), Some("Check limits"));
            assert!(
                !drain_cmds(&mut rx)
                    .iter()
                    .any(|cmd| matches!(cmd, BackendCommand::LoadCodexUsage { .. }))
            );
            for _ in 0..10 {
                key_press(&mut rt, Key::Tab, &mut clock);
                if rt.presented_focus_key() == Some("usage-codex-check") {
                    break;
                }
            }
            assert_eq!(rt.presented_focus_key(), Some("usage-codex-check"));
            key_press(&mut rt, Key::Enter, &mut clock);
            assert!(find_el(&rt, "usage-codex-check").disabled);
            let id = codex_request(&mut rx, false);
            rt.update(|s, _| s.take_backend_event(codex_reply(id)));
            clock += 0.5;
            rt.frame(clock);
            let texts = collect_texts(&rt);
            for label in [
                "ChatGPT (Codex CLI)",
                "Model X, Week",
                "23% used",
                "91% used",
                "Resets 2026-12-20 10:30 UTC",
                "Refresh limits",
                "API window",
                "66% used",
                "Pi Codex",
                "No usage yet. Updates after next request.",
            ] {
                assert!(
                    texts.iter().any(|t| t == label),
                    "missing {label}: {texts:?}"
                );
            }
            assert!(!texts.iter().any(|t| t == "77% used"));
            let elements = rt.elements();
            let index = elements
                .iter()
                .position(|e| e.key.as_deref() == Some("usage-codex-bar-0"))
                .unwrap();
            let fill = elements.iter().find(|e| e.parent == Some(index)).unwrap();
            assert!((fill.rect[2] / elements[index].rect[2] - 0.23).abs() < 0.01);
            assert_no_horizontal_overflow(&rt, "usage-spend-panel", "Codex and Pi usage");
            click_key(&mut rt, "usage-codex-check", &mut clock);
            let second = codex_request(&mut rx, true);
            rt.update(|s, _| {
                s.take_backend_event(BackendEvent::CodexUsageLoaded {
                    request_id: second,
                    result: Err("Could not load ChatGPT limits. Try again."),
                });
            });
            rt.frame(clock + 0.5);
            let texts = collect_texts(&rt);
            assert!(texts.iter().any(|t| t == "Try again"));
            assert!(!texts.iter().any(|t| t == "23% used"));
        }
    }

    #[test]
    fn codex_usage_requires_owner_and_enabled_module_and_handles_offline() {
        let (mut rt, mut rx) = run_usage("owner", "u-owner", (900.0, 700.0));
        rt.update(|s, _| {
            s.app.connection = pp_state::ConnectionStatus::Connected {
                url: "https://remote.example".into(),
            };
        });
        for (i, (role, module)) in [
            ("viewer", "subscription-usage"),
            ("owner", "other-subscription-usage"),
            ("owner", "subscription-usage"),
        ]
        .into_iter()
        .enumerate()
        {
            rt.update(|s, _| {
                s.take_backend_event(codex_hello(role, module));
                if i == 2 {
                    let ext = serde_json::from_value(json!({
                        "modules":[{"file":"subscription-usage.ts", "enabled":false}]
                    }))
                    .unwrap();
                    s.take_backend_event(BackendEvent::Server(ServerEvent::ExtensionsLoaded(ext)));
                }
            });
            rt.frame(1.0 + i as f64);
            assert!(
                !collect_texts(&rt)
                    .iter()
                    .any(|t| t == "ChatGPT (Codex CLI)")
            );
        }
        rt.update(|s, _| {
            s.app.extensions = None;
            s.take_backend_event(BackendEvent::Server(ServerEvent::Disconnected {
                reason: String::new(),
            }));
        });
        rt.frame(5.0);
        assert!(find_el(&rt, "usage-codex-check").disabled);
        assert!(
            !drain_cmds(&mut rx)
                .iter()
                .any(|cmd| matches!(cmd, BackendCommand::LoadCodexUsage { .. }))
        );
    }

    #[test]
    fn codex_usage_reconnect_rechecks_conflicting_extension_metadata() {
        let (mut rt, mut rx) = run_usage("owner", "u-owner", (900.0, 700.0));
        rt.update(|s, _| {
            let url = "https://remote.example".into();
            s.app.connection = pp_state::ConnectionStatus::Connected { url };
            s.app.connection_id = Some("old".into());
            s.app.extensions = Some(Default::default());
            s.take_backend_event(codex_hello("owner", "subscription-usage"));
        });
        rt.frame(1.0);
        assert!(rt.find("usage-codex-check").is_none());
        let mut cmds = drain_cmds(&mut rx).into_iter();
        assert!(cmds.any(|c| matches!(c, BackendCommand::App(AppAction::LoadExtensions))));
        let ext = json!({"modules":[{"file":"subscription-usage.ts", "enabled":true}]});
        let event = ServerEvent::ExtensionsLoaded(serde_json::from_value(ext).unwrap());
        rt.update(|s, _| s.take_backend_event(BackendEvent::Server(event)));
        rt.frame(2.0);
        assert!(rt.find("usage-codex-check").is_some());
    }

    #[test]
    fn codex_usage_drops_late_replies_on_removal_switch_and_sign_out() {
        for change in ["remove", "switch", "sign out"] {
            let (mut rt, mut rx) = run_usage("owner", "u-owner", (900.0, 700.0));
            rt.update(|s, _| {
                s.app.server_url = "https://remote.example".into();
                s.app.connection = pp_state::ConnectionStatus::Connected {
                    url: s.app.server_url.clone(),
                };
                s.take_backend_event(codex_hello("owner", "subscription-usage"));
            });
            let mut clock = 1.0;
            rt.frame(clock);
            click_key(&mut rt, "usage-codex-check", &mut clock);
            let id = codex_request(&mut rx, false);
            rt.update(|s, _| {
                match change {
                    "remove" => s.take_backend_event(codex_hello("owner", "other")),
                    "switch" => {
                        s.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
                            url: "https://other.example".into(),
                        }))
                    }
                    _ => s.complete_sign_out(),
                }
                assert!(matches!(s.usage_spend_ui.codex, codex::ReportState::Idle));
                s.take_backend_event(codex_reply(id));
                assert!(matches!(s.usage_spend_ui.codex, codex::ReportState::Idle));
            });
        }
    }

    #[test]
    fn subscription_usage_open_loads_then_refreshes_and_renders_windows() {
        let now = 1_797_500_000_000;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.now_secs = 10.0;
        st.app.active_session = Some(101);
        st.app.rooms.entry(101).or_default().agent.model = Some(pp_protocol::types::ModelRef {
            provider: "anthropic".into(),
            model_id: "claude-sonnet-4-6".into(),
        });

        // Opening Usage loads snapshot + spend, does NOT refresh before snapshot arrives.
        st.run_named_action("usage-spend");
        let cmds_open = drain_cmds(&mut rx);
        assert!(
            cmds_open
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadUsage))),
            "opening Usage must dispatch LoadUsage; got {cmds_open:?}"
        );
        assert!(
            !cmds_open
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RefreshUsage(_)))),
            "must not dispatch RefreshUsage before snapshot arrives; got {cmds_open:?}"
        );

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(10.0);
        let assert_busy = |rt: &Runtime<DesktopState>| {
            let texts = collect_texts(rt);
            assert_eq!(texts.iter().filter(|t| t.starts_with("Checking")).count(), 1);
            assert!(texts.iter().any(|t| t == "Checking latest usage…"));
            assert!(!texts.iter().any(|t| t.contains("Click Refresh Usage")));
            assert!(find_el(rt, "usage-refresh-all").disabled);
        };
        assert_busy(&rt);

        // Snapshot arrives with a refreshable subscription provider -> auto-refreshes once.
        rt.update(|s, _| {
            s.now_secs = 10.0;
            s.apply_backend_event(BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(
                subscription_snapshot_no_data(now),
            )));
            s.apply_backend_event(BackendEvent::UsageLoaded);
        });
        rt.frame(10.1);

        let cmds_after_load = drain_cmds(&mut rx);
        let refresh_count = cmds_after_load
            .iter()
            .filter(|c| matches!(c, BackendCommand::App(AppAction::RefreshUsage(None))))
            .count();
        assert_eq!(
            refresh_count, 1,
            "refreshable provider must trigger exactly one RefreshUsage(None); got {cmds_after_load:?}"
        );
        assert!(rt.state.usage_spend_ui.refreshing);
        assert_busy(&rt);
        assert!(find_el(&rt, "usage-prov-refresh-anthropic").disabled);
        let refresh_btn = find_el(&rt, "usage-refresh-all");
        assert!(
            !refresh_btn.focusable,
            "usage-refresh-all must be disabled while checking"
        );

        // A stray SSE snapshot while refreshing must not trigger a loop.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(
                subscription_snapshot_no_data(now + 1_000),
            )));
        });
        assert!(
            drain_cmds(&mut rx).is_empty(),
            "subsequent snapshot must not re-trigger RefreshUsage"
        );

        // Refresh completes with live subscription windows + holds.
        let populated = subscription_snapshot_populated(now + 2_000);
        let refresh_result = UsageRefreshResult {
            at: populated.at,
            providers: populated.providers.clone(),
            refreshed: vec!["anthropic".into(), "openai-codex".into()],
            cooldown_ms: 0,
            failed: vec![],
        };
        rt.update(|s, _| {
            s.now_secs = 12.0;
            s.apply_backend_event(BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(
                populated,
            )));
            s.apply_backend_event(BackendEvent::UsageRefreshed(refresh_result));
        });
        rt.frame(12.1);

        assert!(!rt.state.usage_spend_ui.refreshing);
        let texts = collect_texts(&rt);
        for expected in [
            "Anthropic",
            "In this session",
            "Subscription",
            "5-hour window",
            "41% used",
            "Weekly window (Sonnet)",
            ">99% used",
            "Resets in 3 h",
            "claude-opus-4-6 limited · 1:12",
            "Reset · updates on next response",
            "as of just now",
        ] {
            assert!(
                texts.iter().any(|t| t == expected),
                "populated subscription modal must contain {expected:?}; got {texts:?}"
            );
        }
        assert!(!texts.iter().any(|t| t.starts_with("Checking")));
        assert!(texts.iter().any(|t| t.contains("Click Refresh Usage")));
        assert_no_horizontal_overflow(&rt, "usage-spend-panel", "subscription windows 1280x800");
        let bad_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                )
            })
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("usage-")))
            .collect();
        assert!(
            bad_a11y.is_empty(),
            "subscription usage controls must have zero a11y issues: {bad_a11y:#?}"
        );

        rt.update(|s, _| {
            s.app.spend_summary = Some(seeded_spend_summary());
            assert!(s.request_usage_refresh(None, true));
        });
        rt.frame(0.5);
        assert_busy(&rt);
        let texts = collect_texts(&rt);
        assert!(texts.iter().any(|t| t == "41% used"));
        assert!(texts.iter().any(|t| t == "limit $12.00"));
    }

    #[test]
    fn subscription_usage_open_does_not_refresh_when_no_provider_refreshable() {
        let now = 1_797_500_000_000u64;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.run_named_action("usage-spend");
        let _ = drain_cmds(&mut rx);

        let key_only: pp_protocol::types::UsageSnapshot = serde_json::from_value(json!({
            "at": now,
            "providers": [
                {
                    "id": "openrouter",
                    "name": "OpenRouter",
                    "kind": "key",
                    "status": "no-data",
                    "windows": []
                }
            ]
        }))
        .unwrap();

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(
                key_only,
            )));
            s.apply_backend_event(BackendEvent::UsageLoaded);
        });
        rt.frame(1.0);

        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RefreshUsage(_)))),
            "must NOT dispatch RefreshUsage when no provider is refreshable; got {cmds:?}"
        );
        assert!(!rt.state.usage_spend_ui.refreshing);
        let texts = collect_texts(&rt);
        assert!(
            texts
                .iter()
                .any(|t| t == "From last response · sends no requests."),
            "non-refreshable modal must show static note; got {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t == "No usage yet. Updates after next request."),
            "non-refreshable no-data provider must show passive hint; got {texts:?}"
        );
    }

    #[test]
    fn subscription_usage_cooldown_blocks_repeat_refresh_and_clears_after_wait() {
        let now = 1_797_500_000_000;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.now_secs = 100.0;
        st.app.usage_snapshot = Some(subscription_snapshot_populated(now));
        st.app.active_modal = Some(ActiveModal::UsageSpend);

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(100.0);
        let _ = drain_cmds(&mut rx);

        // Explicit refresh click dispatches RefreshUsage(None).
        let mut clock = 100.0;
        click_key(&mut rt, "usage-refresh-all", &mut clock);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RefreshUsage(None)))),
            "explicit Refresh Usage must dispatch RefreshUsage(None); got {cmds:?}"
        );

        // Server answers with cooldownMs: 45_000 and refreshed: [].
        let cooldown_res = UsageRefreshResult {
            at: now,
            providers: subscription_snapshot_populated(now).providers,
            refreshed: vec![],
            cooldown_ms: 45_000,
            failed: vec![],
        };
        rt.update(|s, _| {
            s.now_secs = 100.0;
            s.apply_backend_event(BackendEvent::UsageRefreshed(cooldown_res));
        });
        rt.frame(100.2);

        let texts = collect_texts(&rt);
        assert!(
            texts
                .iter()
                .any(|t| t == "Checked recently · try again in 45 s"),
            "cooldown note must appear after explicit cooldown response; got {texts:?}"
        );

        // Repeat manual refresh AND reopening Usage during cooldown are both blocked.
        rt.update(|s, _| {
            s.now_secs = 110.0;
            assert!(
                !s.request_usage_refresh(None, true),
                "manual refresh must be blocked during cooldown"
            );
            assert!(
                !s.request_usage_refresh(Some("anthropic".into()), true),
                "per-provider refresh must be blocked during cooldown"
            );
            s.open_usage_spend_modal();
            s.apply_backend_event(BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(
                subscription_snapshot_populated(now + 10_000),
            )));
        });
        let cmds_blocked = drain_cmds(&mut rx);
        assert!(
            !cmds_blocked
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RefreshUsage(_)))),
            "reopening Usage during cooldown must not send RefreshUsage; got {cmds_blocked:?}"
        );

        // Once cooldown elapses, tick_usage_cooldown clears it and refresh works again.
        rt.update(|s, tx| {
            s.now_secs = 146.0;
            assert!(s.tick_usage_cooldown(146.0, tx));
            assert_eq!(s.usage_spend_ui.cooldown_left_ms(146.0), 0);
            assert!(s.request_usage_refresh(None, true));
        });
        let cmds_after = drain_cmds(&mut rx);
        assert!(
            cmds_after
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RefreshUsage(None)))),
            "refresh must succeed once cooldown elapses; got {cmds_after:?}"
        );
    }

    #[test]
    fn subscription_usage_errors_surface_inline() {
        let now = 1_797_500_000_000;
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.app.usage_snapshot = Some(subscription_snapshot_no_data(now));
        st.app.active_modal = Some(ActiveModal::UsageSpend);

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(1.0);

        // 1) Provider-level failure with no windows known yet.
        let fail_no_data = UsageRefreshResult {
            at: now,
            providers: subscription_snapshot_no_data(now).providers,
            refreshed: vec![],
            cooldown_ms: 0,
            failed: vec!["anthropic".into()],
        };
        rt.update(|s, _| {
            s.usage_spend_ui.refreshing = true;
            s.apply_backend_event(BackendEvent::UsageRefreshed(fail_no_data));
        });
        rt.frame(1.1);
        assert!(!rt.state.usage_spend_ui.refreshing);
        let texts1 = collect_texts(&rt);
        assert!(
            texts1
                .iter()
                .any(|t| t == "Couldn’t check Anthropic · no usage known yet"),
            "failed provider with no windows must show exact error; got {texts1:?}"
        );

        // 2) Partial failure when another provider refreshed and windows exist.
        let partial_fail = UsageRefreshResult {
            at: now,
            providers: subscription_snapshot_populated(now).providers,
            refreshed: vec!["anthropic".into()],
            cooldown_ms: 0,
            failed: vec!["openai-codex".into()],
        };
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::UsageRefreshed(partial_fail));
        });
        rt.frame(1.2);
        let texts2 = collect_texts(&rt);
        assert!(
            texts2
                .iter()
                .any(|t| t == "Couldn’t refresh Codex · showing last known usage"),
            "partial failure must use 'refresh' and 'showing last known usage'; got {texts2:?}"
        );

        // 3) Transport/network error clears refreshing and surfaces fallback note.
        rt.update(|s, _| {
            s.usage_spend_ui.refreshing = true;
            s.apply_backend_event(BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(
                subscription_snapshot_populated(now),
            )));
            s.apply_backend_event(BackendEvent::UsageRefreshFailed {
                error: "connection refused".into(),
            });
        });
        rt.frame(1.3);
        assert!(!rt.state.usage_spend_ui.refreshing);
        let texts3 = collect_texts(&rt);
        assert!(
            texts3
                .iter()
                .any(|t| t == "Couldn’t check right now · showing last known usage"),
            "transport error must surface inline; got {texts3:?}"
        );
    }

    #[test]
    fn detail_only_deepseek_and_percent_windows_render_in_usage_sheet() {
        let now = 1_797_500_000_000u64;
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.now_secs = 10.0;
        st.app.active_session = Some(101);
        st.app.rooms.entry(101).or_default().agent.model = Some(pp_protocol::types::ModelRef {
            provider: "deepseek".into(),
            model_id: "deepseek-chat".into(),
        });
        st.app.active_modal = Some(ActiveModal::UsageSpend);

        let snap_ok: pp_protocol::types::UsageSnapshot = serde_json::from_value(json!({
            "at": now,
            "providers": [
                {
                    "id": "deepseek",
                    "name": "DeepSeek",
                    "kind": "key",
                    "status": "reported",
                    "asOf": now,
                    "refreshable": true,
                    "windows": [
                        {
                            "id": "balance",
                            "tag": "bal",
                            "label": "Prepaid balance",
                            "detail": "$9.25 left · available",
                            "state": "ok"
                        }
                    ]
                },
                {
                    "id": "xai",
                    "name": "xAI",
                    "kind": "subscription",
                    "status": "reported",
                    "asOf": now,
                    "refreshable": true,
                    "windows": [
                        {
                            "id": "7d",
                            "tag": "7d",
                            "label": "Weekly window",
                            "left": 82,
                            "detail": "SuperGrok · Grok Build 0%",
                            "resetAt": now + 5 * 86_400_000,
                            "state": "ok"
                        }
                    ]
                }
            ]
        }))
        .expect("deepseek ok + xai percent snapshot");
        st.app.usage_snapshot = Some(snap_ok);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.frame(10.0);

        let texts = collect_texts(&rt);
        for expected in [
            "DeepSeek",
            "Prepaid balance",
            "$9.25 left",
            "$9.25 left · available",
            "xAI",
            "Weekly window",
            "7d",
            "18% used",
            "SuperGrok · Grok Build 0% · Resets in 5 d",
        ] {
            assert!(
                texts.iter().any(|t| t == expected),
                "usage sheet must show {expected:?}; got {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|t| t == "—"),
            "detail-only balance window must not print em-dash fallback; got {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "bal"),
            "detail-only window must not render a tag badge; got {texts:?}"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("usage-win-bar-deepseek-0-balance")),
            "detail-only balance window must not render a progress bar"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("usage-win-bar-xai-0-7d")),
            "normal percent window must still render its progress bar"
        );
        assert_no_horizontal_overflow(&rt, "usage-spend-panel", "deepseek ok usage sheet 1280x800");

        // Now update DeepSeek to depleted (limited) prepaid balance.
        let snap_limited: pp_protocol::types::UsageSnapshot = serde_json::from_value(json!({
            "at": now + 1_000,
            "providers": [
                {
                    "id": "deepseek",
                    "name": "DeepSeek",
                    "kind": "key",
                    "status": "reported",
                    "asOf": now + 1_000,
                    "refreshable": true,
                    "windows": [
                        {
                            "id": "balance",
                            "tag": "",
                            "label": "Prepaid balance",
                            "detail": "$0.00 left · not enough for calls",
                            "state": "limited"
                        }
                    ]
                }
            ]
        }))
        .expect("deepseek limited snapshot");
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::UsageSnapshotLoaded(
                snap_limited,
            )));
        });
        rt.frame(11.0);

        let limited_texts = collect_texts(&rt);
        for expected in [
            "DeepSeek",
            "Limited",
            "Prepaid balance",
            "$0.00 left",
            "$0.00 left · not enough for calls",
        ] {
            assert!(
                limited_texts.iter().any(|t| t == expected),
                "limited DeepSeek sheet must show {expected:?}; got {limited_texts:?}"
            );
        }
        assert!(
            !limited_texts
                .iter()
                .any(|t| t == "—" || t.contains("% used")),
            "limited DeepSeek row must not show em-dash or percent; got {limited_texts:?}"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("usage-win-bar-deepseek-0-balance")),
            "limited detail-only window must not render a progress bar"
        );
        let bad_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                )
            })
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("usage-")))
            .collect();
        assert!(
            bad_a11y.is_empty(),
            "DeepSeek usage controls must have zero a11y issues: {bad_a11y:#?}"
        );
    }

    #[test]
    fn desktop_dialog_usage_spend_roomy_layout_bars_footer_and_viewports() {
        for viewport in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.app.user.role = "owner".into();
            st.app.usage_snapshot = Some(
                serde_json::from_value(json!({
                    "at": 1_700_000_000_000_u64,
                    "providers": [
                        {
                            "id": "anthropic",
                            "name": "Anthropic",
                            "kind": "subscription",
                            "status": "reported",
                            "asOf": 1_700_000_000_000_u64,
                            "refreshable": true,
                            "windows": [
                                {
                                    "id": "5h",
                                    "tag": "5h",
                                    "label": "5-hour window",
                                    "left": 58,
                                    "resetAt": 1_700_007_200_000_u64,
                                    "state": "ok"
                                }
                            ]
                        }
                    ]
                }))
                .expect("usage snapshot"),
            );
            st.app.spend_summary = Some(
                serde_json::from_value::<SpendSummary>(json!({
                    "total": 14.50,
                    "people": [
                        { "id": "u-other", "name": "Alex", "spent": 6.25, "budget": 20.0 }
                    ],
                    "sessions": [
                        { "id": 1, "title": "Desktop dialogs", "spent": 14.50, "budget": 50.0 }
                    ],
                    "teams": []
                }))
                .expect("spend summary"),
            );
            st.app.active_modal = Some(ActiveModal::UsageSpend);

            let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }

            let panel = find_el(&rt, "usage-spend-panel").rect;
            let scroll = find_el(&rt, "usage-spend-scroll").rect;
            let footer = find_el(&rt, "usage-spend-footer").rect;
            let done = find_el(&rt, "usage-spend-done");
            let win_bar = find_el(&rt, "usage-win-bar-anthropic-0-5h");
            assert_eq!(win_bar.role, "progressbar");
            assert!(
                win_bar
                    .label
                    .as_deref()
                    .is_some_and(|label| label.starts_with("anthropic "))
            );
            let edit_btn = find_el(&rt, "spend-person-edit-u-other");

            if viewport.0 >= 1440.0 {
                assert!(
                    panel[2] >= 780.0,
                    "Usage & Spend panel should be roomy (>= 780 pt) at {viewport:?}, got {:.1}",
                    panel[2]
                );
            }
            assert!(
                panel[2] <= viewport.0 - 24.0 && panel[3] <= viewport.1 - 24.0,
                "Usage & Spend panel must stay clamped inside {viewport:?}, got {panel:?}"
            );
            assert!(
                scroll[1] + scroll[3] <= footer[1] + 1.5
                    && footer[1] + footer[3] <= panel[1] + panel[3] + 1.5,
                "Usage & Spend scroll body must stay fixed above footer at {viewport:?}"
            );
            assert!(
                win_bar.rect[3] >= 10.0,
                "Usage rate-limit progress bar must be >= 10 pt tall, got {:.1}",
                win_bar.rect[3]
            );
            assert!(
                edit_btn.target[3] >= 36.0,
                "Usage inline Edit button must be >= 36 pt tall, got {:?}",
                edit_btn.target
            );
            assert!(
                done.target[3] >= 36.0 && done.rect[0] > footer[0] + footer[2] * 0.5,
                "Usage Done footer button must be >= 36 pt tall and right-aligned"
            );
            assert_no_horizontal_overflow(
                &rt,
                "usage-spend-panel",
                &format!("UsageSpend desktop layout {viewport:?}"),
            );

            rt.click("usage-spend-done");
            rt.frame(1.5);
            assert!(
                rt.state.app.active_modal.is_none(),
                "Usage Done button must close modal at {viewport:?}"
            );
        }
    }
}
