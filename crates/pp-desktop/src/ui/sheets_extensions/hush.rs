//! Native Pocket Models sheet (`ActiveModal::Hush`, P-151 / ALPHA7).
//!
//! Mirrors the web app's Pocket Models sheet (`web/sheets/models.js`) for the local models
//! supported on desktop:
//! - **Hush** (local dictation): model status, real download progress (`percent` and `X of Y MB`
//!   parsed from the server's status detail), tiers (Lite Moonshine, Accurate Parakeet v2,
//!   Multilingual Parakeet v3), Set up / Update / Remove, and tier choice.
//! - **Pulse Nano** (local classifier, owner-only): status from `GET /api/classifier/local` and
//!   `hello.server.localClassifier`, Set up / Update / Remove, progress step readout, and
//!   "Use as classifier" toggle.
//!
//! Only the owner changes model files; other people see Hush read-only and Pulse Nano as
//! owner-only.

use pp_protocol::types::{HushStatus, HushTier, LocalClassifierStatus};
use pp_state::{ActiveModal, AppAction};
use rune::{Color, El, Icon, ScrollSpec, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::sheets_settings::widgets::{
    badge_pill, badge_pill_icon, close_modal, modal_header, progress_bar, sheet_button,
    sheet_toggle,
};
use crate::ui::working_mark::{WorkingKind, working_mark};
use crate::ui::{icons, motion};
use crate::worker::BackendCommand;

/// Server classifier spec for the local Pulse Nano bundle (`src/server/local-classifier.ts`).
pub(crate) const LOCAL_CLASSIFIER_SPEC: &str = "local/pulse-nano";

const SHEET_TITLE: &str = "Pocket Models";
const SHEET_SUBTITLE: &str = "Local models on this server";
const HUSH_ABOUT: &str = "Local dictation: speech to text on this server. English on Lite and Accurate; 25 European languages on Multilingual.";
const PULSE_ABOUT: &str = "Local classifier: run outcomes, stall checks, memory, PiP search, relay screening. English only for now. Images and custom schemas still need a cloud classifier.";
const PULSE_OWNER_ONLY: &str = "Managed by the owner.";
const PULSE_REMOVE_TEXT: &str = "Its files are deleted from this server, and the features that use it stop until another classifier is chosen.";
const CAN_CLOSE: &str = "You can close this sheet; setup goes on.";
const OWNER_SETTING_UP: &str = "The owner is setting it up.";
const ASK_OWNER: &str = "Ask the owner to set up dictation in Pocket Models.";
const VIEW_ONLY: &str =
    "Hush is for the owner and the people who can send messages here; you can view only.";
const TIMEOUT_FAILURE: &str =
    "Setup failed: the download ran past the server's time limit. Try again.";
const LITE_CREDIT: &str =
    "Moonshine Base (MIT) and Silero VAD (MIT) via ONNX Runtime (~74 MB, SHA-256 verified).";
const ACCURATE_CREDIT: &str = "ONNX Runtime (MIT) runs NVIDIA's Parakeet TDT 0.6B v2 speech model on the CPU, quantized to 4 bits for Pi Pocket from the ONNX export at istupakov/parakeet-tdt-0.6b-v2-onnx. The model is by NVIDIA Corporation, licensed under CC-BY-4.0 (huggingface.co/nvidia/parakeet-tdt-0.6b-v2); NVIDIA does not endorse Pi Pocket. Silero VAD (MIT) finds where each phrase ends. The files come from the TannerMidd/hush-models release on GitHub, checked against pinned SHA-256 sums.";
const MULTILINGUAL_CREDIT: &str = "ONNX Runtime (MIT) runs NVIDIA's Parakeet TDT 0.6B v3 speech model (25 European languages) on the CPU, using the INT8 ONNX export (onnx-asr-v0.13 revision) at huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx. The model is by NVIDIA Corporation, licensed under CC-BY-4.0 (huggingface.co/nvidia/parakeet-tdt-0.6b-v3); NVIDIA does not endorse Pi Pocket. Silero VAD (MIT) finds where each phrase ends. The files come from the TannerMidd/hush-models release on GitHub, checked against pinned SHA-256 sums.";

static HUSH_ICON: Icon = Icon {
    name: "mic",
    view: 24.0,
    body: r#"<path d="M12 2a3 3 0 00-3 3v7a3 3 0 006 0V5a3 3 0 00-3-3z M19 10v2a7 7 0 01-14 0v-2 M12 19v3" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Real download progress parsed from a server status `detail` string (`"<done> of <total> MB"`),
/// matching `web/pocket-models.js`'s `downloadProgress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DownloadProgress {
    pub done_mb: u32,
    pub total_mb: u32,
    pub percent: u8,
}

/// Parses `"Downloading the model: 31 of 74 MB…"` while `state` is `"installing"` or
/// `"downloading"`. Returns `None` when the server has not sent real byte progress so the UI
/// never invents fake percentages.
pub(crate) fn parse_download_progress(state: &str, detail: &str) -> Option<DownloadProgress> {
    if !matches!(state, "installing" | "downloading") {
        return None;
    }
    let bytes = detail.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start1 = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let rest = detail.get(i..)?;
            if let Some(after_of) = rest.strip_prefix(" of ") {
                let digits2_len = after_of.bytes().take_while(u8::is_ascii_digit).count();
                if digits2_len > 0
                    && after_of
                        .get(digits2_len..)
                        .is_some_and(|tail| tail.starts_with(" MB"))
                {
                    let done_mb = detail[start1..i].parse::<u32>().ok()?;
                    let total_mb = after_of[..digits2_len].parse::<u32>().ok()?;
                    let percent = if total_mb > 0 {
                        (((done_mb as u64) * 100 + (total_mb as u64) / 2) / (total_mb as u64))
                            .min(100) as u8
                    } else {
                        0
                    };
                    return Some(DownloadProgress {
                        done_mb,
                        total_mb,
                        percent,
                    });
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

/// UI state of the Pocket Models sheet, stored behind `Box` on `DesktopState`.
#[derive(Debug, Default)]
pub struct HushSheetState {
    pub status: Option<HushStatus>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub confirm_remove: bool,
    /// Local Pulse Nano classifier status (owner-only).
    pub pulse_status: Option<LocalClassifierStatus>,
    pub pulse_loading: bool,
    pub pulse_busy: bool,
    pub pulse_error: Option<String>,
    pub pulse_confirm_remove: bool,
}

impl HushSheetState {
    pub fn status_updated(&mut self, status: HushStatus) {
        self.status = Some(status);
        self.loading = false;
        self.busy = false;
        self.error = None;
        self.confirm_remove = false;
    }

    pub fn failed(&mut self, error: String) {
        self.loading = false;
        self.busy = false;
        self.error = Some(error);
    }

    pub fn pulse_status_updated(&mut self, status: LocalClassifierStatus) {
        self.pulse_status = Some(status);
        self.pulse_loading = false;
        self.pulse_busy = false;
        self.pulse_error = None;
        self.pulse_confirm_remove = false;
    }

    /// Applies an updated `hello.server.localClassifier` snapshot pushed by the server during
    /// setup/removal without clobbering an unrelated card error when state did not advance.
    pub fn sync_pulse_from_hello(&mut self, status: LocalClassifierStatus) {
        let prev_state = self.pulse_status.as_ref().map(|s| s.state.as_str());
        let changed = self.pulse_status.as_ref() != Some(&status);
        let clear_error = matches!(status.state.as_str(), "ready" | "downloading")
            && prev_state != Some(status.state.as_str());
        self.pulse_status = Some(status);
        self.pulse_loading = false;
        if changed {
            self.pulse_busy = false;
            self.pulse_confirm_remove = false;
        }
        if clear_error {
            self.pulse_error = None;
        }
    }

    pub fn pulse_failed(&mut self, error: String) {
        self.pulse_loading = false;
        self.pulse_busy = false;
        self.pulse_error = Some(error);
    }
}

fn is_owner(s: &DesktopState) -> bool {
    s.app.user.role.eq_ignore_ascii_case("owner")
}

fn can_view_status(s: &DesktopState) -> bool {
    !s.app.user.role.eq_ignore_ascii_case("viewer")
}

/// Opens the Pocket Models sheet and asks the server for Hush status (when the person may read
/// it) and Pulse Nano status (for the owner).
pub fn open_pocket_models_sheet(st: &mut DesktopState) {
    st.hush_ui.error = None;
    st.hush_ui.confirm_remove = false;
    st.hush_ui.pulse_error = None;
    st.hush_ui.pulse_confirm_remove = false;
    st.app.active_modal = Some(ActiveModal::Hush);
    if can_view_status(st) {
        st.hush_ui.loading = st.hush_ui.status.is_none();
        st.send_command(BackendCommand::LoadHushStatus);
    } else {
        st.hush_ui.loading = false;
    }
    if is_owner(st) {
        if st.hush_ui.pulse_status.is_none()
            && let Some(local) = st.app.server_meta.local_classifier.clone()
        {
            st.hush_ui.pulse_status = Some(local);
        }
        st.hush_ui.pulse_loading = st.hush_ui.pulse_status.is_none();
        st.send_command(BackendCommand::LoadLocalClassifier);
    } else {
        st.hush_ui.pulse_loading = false;
    }
}

/// Existing Hush entry point alias: opens the unified Pocket Models sheet.
pub fn open_hush_sheet(st: &mut DesktopState) {
    open_pocket_models_sheet(st);
}

fn failure_text(detail: &str) -> String {
    if detail
        .to_ascii_lowercase()
        .contains("aborted due to timeout")
    {
        TIMEOUT_FAILURE.to_string()
    } else {
        detail.to_string()
    }
}

fn hush_state_chip(status: &HushStatus, t: &PocketTokens) -> (&'static str, Color, Color) {
    let ready = status.model.state == "ready";
    if ready && status.model.update_available {
        ("Update", t.warn, t.warn_soft)
    } else {
        match status.model.state.as_str() {
            "ready" => ("Ready", t.ok, t.ok_soft),
            "installing" => ("Setting up", t.brand, t.brand_soft),
            "failed" => ("Failed", t.err, t.err_soft),
            "unavailable" => ("Unavailable", t.muted, t.well),
            _ => ("Not set up", t.muted, t.well),
        }
    }
}

fn pulse_state_chip(
    status: &LocalClassifierStatus,
    t: &PocketTokens,
) -> (&'static str, Color, Color) {
    let ready = status.state == "ready";
    if ready && status.update_available == Some(true) {
        ("Update", t.warn, t.warn_soft)
    } else {
        match status.state.as_str() {
            "ready" => ("Ready", t.ok, t.ok_soft),
            "downloading" => ("Setting up", t.brand, t.brand_soft),
            "failed" => ("Failed", t.err, t.err_soft),
            "unavailable" => ("Unavailable", t.muted, t.well),
            _ => ("Not set up", t.muted, t.well),
        }
    }
}

fn format_size_mb(size_mb: f64) -> String {
    if (size_mb.fract()).abs() < 0.05 {
        format!("{} MB", size_mb.round() as u64)
    } else {
        format!("{size_mb:.1} MB")
    }
}

fn choose_words(chosen: Option<&str>) -> String {
    match chosen.map(str::trim).filter(|c| !c.is_empty()) {
        Some(spec) => format!("Currently using {spec}."),
        None => "No classifier selected yet.".to_string(),
    }
}

fn tier_facts(tier: &HushTier) -> String {
    format!(
        "{} · {} MB · about {} MB of memory",
        tier.engine, tier.size_mb, tier.ram_mb
    )
}

fn selected_engine(status: &HushStatus) -> String {
    status
        .tiers
        .iter()
        .find(|tier| tier.id == status.tier)
        .map(|tier| tier.engine.clone())
        .filter(|engine| !engine.trim().is_empty())
        .unwrap_or_else(|| "Moonshine".to_string())
}

#[allow(clippy::too_many_arguments)]
fn action_button_named(
    key: &str,
    label: &str,
    accessible_name: &str,
    tone: ButtonTone,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .min_h(38.0)
        .px(16.0)
        .py(8.0)
        .items_center()
        .radius(t.r_control);
    let (fill, border, fg) = match tone {
        ButtonTone::Primary => (t.brand_fill, t.brand_fill, t.brand_fill_ink),
        ButtonTone::Danger => (t.err_soft, t.err.alpha(0.45), t.err),
        ButtonTone::Secondary => (t.card, t.hair_strong, t.text),
    };
    body = body.fill(fill).border(1.0, border);
    if !disabled {
        body = body.motion(motion::control()).hover_fill(match tone {
            ButtonTone::Primary => t.brand_fill_hover,
            ButtonTone::Danger => t.err.alpha(0.22),
            ButtonTone::Secondary => k.c.hover,
        });
        body = body.press_fill(match tone {
            ButtonTone::Primary => t.brand_fill_pressed,
            ButtonTone::Danger => t.err.alpha(0.32),
            ButtonTone::Secondary => k.c.pressed,
        });
    }
    sheet_button(
        body.child(text(label).font(k.ty.ui_medium).color(fg)),
        accessible_name,
        disabled,
        k,
        on_press,
    )
}

fn action_button(
    key: &str,
    label: &str,
    tone: ButtonTone,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    action_button_named(key, label, label, tone, disabled, k, t, on_press)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonTone {
    Primary,
    Secondary,
    Danger,
}

fn error_box(key: &str, message: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key(key)
        .role("alert")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .child(text(message).font(k.ty.ui).color(t.err).flow())
}

fn facts_row(key: &str, facts: &[(&str, String)], k: &Kit, t: &PocketTokens) -> El {
    let mut row_el = row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .gap(24.0)
        .flex_wrap()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);
    for (label, value) in facts {
        row_el = row_el.child(
            col()
                .key(format!(
                    "{key}-{}",
                    label.to_ascii_lowercase().replace(' ', "-")
                ))
                .gap(3.0)
                .child(text(*label).font(k.ty.small).color(t.muted))
                .child(text(value.as_str()).font(k.ty.ui_medium).color(t.text)),
        );
    }
    row_el
}

#[allow(clippy::too_many_arguments)]
fn render_progress_box(
    key_prefix: &str,
    model_name: &str,
    state: &str,
    detail: &str,
    note: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let progress = parse_download_progress(state, detail);
    let detail_trimmed = detail.trim();
    let line = if detail_trimmed.is_empty() {
        "Preparing…".to_string()
    } else {
        detail_trimmed.to_string()
    };

    let mut head = row()
        .key(format!("{key_prefix}-progress-head"))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(working_mark(
            WorkingKind::Spinner,
            14.0,
            t.brand,
            &format!("{key_prefix}-progress-spinner"),
            t,
        ))
        .child(
            text("Setting up…")
                .font(k.ty.ui_medium)
                .color(t.brand)
                .grow(1.0)
                .flow(),
        );

    let mut box_el = col()
        .key(format!("{key_prefix}-progress"))
        .role("status")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(10.0)
        .radius(t.r_card)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.35));

    if let Some(p) = progress {
        head = head
            .child(
                text(format!("{} of {} MB", p.done_mb, p.total_mb))
                    .key(format!("{key_prefix}-progress-mb"))
                    .font(k.ty.mono)
                    .color(t.text),
            )
            .child(
                text(format!("{}%", p.percent))
                    .key(format!("{key_prefix}-progress-percent"))
                    .font(k.ty.body_medium)
                    .color(t.brand),
            );
        box_el = box_el
            .child(head)
            .child(
                progress_bar(p.percent as f32 / 100.0, 12.0, t.brand, t)
                    .key(format!("{key_prefix}-progress-bar"))
                    .role("progressbar")
                    .label(format!(
                        "{model_name} setup: {}%, {} of {} MB",
                        p.percent, p.done_mb, p.total_mb
                    )),
            )
            .child(text(line).font(k.ty.ui_compact).color(t.text).flow());
    } else {
        box_el = box_el
            .child(head)
            .child(text(line).font(k.ty.ui_compact).color(t.text).flow());
    }

    box_el.child(text(note).font(k.ty.caption()).color(t.muted).flow())
}

#[allow(clippy::too_many_arguments)]
fn model_card(
    key: &str,
    icon: &'static Icon,
    title: &str,
    tag: Option<&str>,
    chip: (&'static str, Color, Color, &'static Icon),
    about: &str,
    children: Vec<El>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (chip_word, chip_fg, chip_bg, chip_icon) = chip;
    let icon_badge = el()
        .size(32.0, 32.0)
        .center()
        .radius(t.r_control)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.28))
        .child(icons::svg(icon, 16.0, t.brand).a11y_hidden());

    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .items_center()
        .flex_wrap()
        .child(icon_badge)
        .child(text(title).font(k.ty.body_medium).color(t.text));

    if let Some(tag_text) = tag {
        head = head.child(badge_pill(tag_text, t.muted, t.well, k, t));
    }

    head = head.child(badge_pill_icon(
        chip_icon, 12.5, chip_word, chip_fg, chip_bg, k, t,
    ));

    let mut card = col()
        .key(key)
        .role("group")
        .label(title)
        .w_full()
        .min_w(0.0)
        .padding(20.0)
        .gap(14.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(head)
        .child(text(about).font(k.ty.ui).color(t.muted).flow());

    for child in children {
        card = card.child(child);
    }

    card
}

fn render_hush_status_body(
    s: &DesktopState,
    status: &HushStatus,
    k: &Kit,
    t: &PocketTokens,
) -> Vec<El> {
    let owner = is_owner(s);
    let state = status.model.state.as_str();
    let installing = state == "installing";
    let unavailable = state == "unavailable";
    let ready = state == "ready";
    let failed = state == "failed";
    let update_available = ready && status.model.update_available;
    let working = s.hush_ui.busy || installing;

    let mut out = Vec::new();

    let size_mb = if status.model.size_mb > 0 {
        status.model.size_mb
    } else {
        status
            .tiers
            .iter()
            .find(|tier| tier.id == status.tier)
            .map_or(0, |tier| tier.size_mb)
    };

    // Facts: Version, On disk / Size, Engine.
    let version = status
        .model
        .version
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .map(|v| format!("v{v}"))
        .unwrap_or_else(|| "—".to_string());
    let size_label = if ready || update_available {
        "On disk"
    } else {
        "Size"
    };
    let size = if ready || update_available {
        format!("{size_mb} MB")
    } else {
        format!("≈{size_mb} MB")
    };
    let engine = selected_engine(status);
    let facts = [("Version", version), (size_label, size), ("Engine", engine)];
    out.push(facts_row("hush-facts", &facts, k, t));

    // Status detail: real progress bar + percent + MB while installing, failure text, or server note.
    if installing {
        out.push(render_progress_box(
            "hush",
            "Hush",
            state,
            &status.model.detail,
            if owner { CAN_CLOSE } else { OWNER_SETTING_UP },
            k,
            t,
        ));
    } else if failed && !status.model.detail.trim().is_empty() {
        out.push(error_box(
            "hush-failure",
            &failure_text(&status.model.detail),
            k,
            t,
        ));
    } else if unavailable && !status.model.detail.trim().is_empty() {
        out.push(
            col().key("hush-unavailable").w_full().min_w(0.0).child(
                text(status.model.detail.trim())
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        );
    }

    if let Some(update_error) = status
        .model
        .update_error
        .as_deref()
        .filter(|e| !e.trim().is_empty())
    {
        out.push(error_box(
            "hush-update-error",
            &format!("Update failed: {}", failure_text(update_error)),
            k,
            t,
        ));
    }

    if let Some(err) = s.hush_ui.error.as_deref() {
        out.push(error_box("hush-action-error", err, k, t));
    }

    if !owner {
        if matches!(state, "missing" | "ready") && !status.model.detail.trim().is_empty() {
            out.push(
                text(status.model.detail.trim())
                    .key("hush-status-detail")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
        out.push(
            col()
                .key("hush-read-only")
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(12.0)
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(if can_view_status(s) {
                        if ready || update_available {
                            "Only the owner can set up, update, or remove Hush."
                        } else {
                            ASK_OWNER
                        }
                    } else {
                        VIEW_ONLY
                    })
                    .font(k.ty.ui)
                    .color(t.muted)
                    .flow(),
                ),
        );
        return out;
    }

    // Tier choice: Lite, Accurate, Multilingual (and any server-sent tiers).
    if status.tiers.len() >= 2 {
        let tiers_disabled = working || unavailable;
        let mut tier_col = col()
            .key("hush-tiers")
            .role("group")
            .label("Hush model")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(text("Hush model").font(k.ty.ui_medium).color(t.text));
        for tier in &status.tiers {
            let on = tier.id == status.tier;
            let facts = tier_facts(tier);
            let on_disk = tier.installed && !on;
            let line_one = if on_disk {
                format!("{} On disk", tier.label)
            } else {
                tier.label.clone()
            };
            let label = format!("{line_one} {facts}");
            let body = col()
                .key(format!("hush-tier-{}", tier.id))
                .w_full()
                .min_w(0.0)
                .min_h(52.0)
                .px(16.0)
                .py(12.0)
                .gap(4.0)
                .radius(t.r_control)
                .fill(if on { t.brand_soft } else { t.card_raised })
                .border(
                    1.0,
                    if on {
                        t.brand.alpha(0.5)
                    } else {
                        t.hair_strong
                    },
                )
                .hover_fill(if on { t.brand_soft } else { k.c.hover })
                .child(
                    text(line_one)
                        .font(k.ty.ui_medium)
                        .color(if on { t.brand } else { t.text }),
                )
                .child(text(facts).font(k.ty.caption()).color(t.muted).flow());
            if tiers_disabled {
                tier_col = tier_col.child(sheet_button(body, &label, true, k, |_| {}));
            } else {
                let tier_id = tier.id.clone();
                let active = on;
                tier_col =
                    tier_col.child(sheet_toggle(body, label.clone(), None, on, k, move |st| {
                        if active || tier_id.is_empty() || st.hush_ui.busy {
                            return;
                        }
                        st.hush_ui.busy = true;
                        st.hush_ui.error = None;
                        st.hush_ui.confirm_remove = false;
                        st.send_command(BackendCommand::HushSetTier {
                            tier: tier_id.clone(),
                        });
                    }));
            }
        }
        out.push(tier_col);
    }

    // Actions: Set up / Retry, Update, Remove (no Cancel button: server has no cancel route).
    let show_setup = matches!(state, "missing" | "failed") && !unavailable && !installing;
    let show_update = update_available && !installing;
    let show_remove = (ready || update_available) && !installing;
    let mut actions = row()
        .key("hush-actions")
        .w_full()
        .min_w(0.0)
        .pt(2.0)
        .gap(10.0)
        .items_center()
        .flex_wrap();
    let mut has_actions = false;

    if show_setup {
        has_actions = true;
        let (vis, acc) = if failed {
            ("Retry", "Retry Hush")
        } else {
            ("Set up", "Set up Hush")
        };
        actions = actions.child(action_button_named(
            "hush-setup",
            vis,
            acc,
            ButtonTone::Primary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.busy = true;
                st.hush_ui.error = None;
                st.hush_ui.confirm_remove = false;
                st.send_command(BackendCommand::HushSetup);
            },
        ));
    }

    if show_update {
        has_actions = true;
        let latest = status.model.latest_version.trim();
        let label = if latest.is_empty() {
            "Update".to_string()
        } else {
            format!("Update to v{latest}")
        };
        actions = actions.child(action_button(
            "hush-update",
            &label,
            ButtonTone::Primary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.busy = true;
                st.hush_ui.error = None;
                st.hush_ui.confirm_remove = false;
                st.send_command(BackendCommand::HushSetup);
            },
        ));
    }

    if show_remove {
        has_actions = true;
        actions = actions.child(action_button_named(
            "hush-remove",
            "Remove",
            "Remove Hush",
            ButtonTone::Secondary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.confirm_remove = true;
            },
        ));
    }

    if has_actions {
        out.push(actions);
    }

    if s.hush_ui.confirm_remove {
        let installed_tiers = status.tiers.iter().filter(|tier| tier.installed).count();
        let text_body = if installed_tiers > 1 {
            format!(
                "All installed models are deleted from this server. Setting it up again downloads about {size_mb} MB."
            )
        } else {
            format!(
                "Its files are deleted from this server. Setting it up again downloads about {size_mb} MB."
            )
        };
        out.push(
            col()
                .key("hush-remove-confirm")
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .gap(12.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .child(
                    text("Remove Hush's model?")
                        .font(k.ty.ui_medium)
                        .color(t.warn),
                )
                .child(text(text_body).font(k.ty.ui).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(10.0)
                        .items_center()
                        .justify_end()
                        .flex_wrap()
                        .child(action_button_named(
                            "hush-remove-cancel",
                            "Cancel",
                            "Cancel removing Hush",
                            ButtonTone::Secondary,
                            false,
                            k,
                            t,
                            |st| {
                                st.hush_ui.confirm_remove = false;
                            },
                        ))
                        .child(action_button_named(
                            "hush-remove-confirm-yes",
                            "Remove",
                            "Remove Hush's model",
                            ButtonTone::Danger,
                            false,
                            k,
                            t,
                            |st| {
                                st.hush_ui.confirm_remove = false;
                                st.hush_ui.busy = true;
                                st.hush_ui.error = None;
                                st.send_command(BackendCommand::HushRemove);
                            },
                        )),
                ),
        );
    }

    let credit = match status.tier.as_str() {
        "lite" => Some(("hush-lite-credit", LITE_CREDIT)),
        "accurate" => Some(("hush-accurate-credit", ACCURATE_CREDIT)),
        "multilingual" => Some(("hush-multilingual-credit", MULTILINGUAL_CREDIT)),
        _ => None,
    };
    if let Some((key, credit)) = credit {
        out.push(text(credit).key(key).font(k.ty.small).color(t.faint).flow());
    }

    out
}

fn render_hush_card(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let status = s.hush_ui.status.as_ref();
    let chip = match status {
        Some(st) => {
            let (word, fg, bg) = hush_state_chip(st, t);
            let icon = if st.model.state == "failed" {
                &icons::ALERT
            } else {
                &icons::CHECK
            };
            (word, fg, bg, icon)
        }
        None if s.hush_ui.loading && can_view_status(s) => {
            ("Checking", t.muted, t.well, &icons::CHECK)
        }
        None if !can_view_status(s) => ("Unavailable", t.muted, t.well, &icons::ALERT),
        None => ("Not loaded", t.muted, t.well, &icons::CHECK),
    };

    let children = match status {
        Some(st) => render_hush_status_body(s, st, k, t),
        None => {
            if let Some(err) = s.hush_ui.error.as_deref() {
                vec![error_box("hush-load-error", err, k, t)]
            } else if s.hush_ui.loading && can_view_status(s) {
                vec![
                    text("Checking Hush…")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ]
            } else if !is_owner(s) {
                vec![
                    text(if can_view_status(s) {
                        ASK_OWNER
                    } else {
                        VIEW_ONLY
                    })
                    .key("hush-read-only")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
                ]
            } else {
                vec![
                    text("Hush status is not loaded yet.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ]
            }
        }
    };

    model_card(
        "hush-card",
        &HUSH_ICON,
        "Hush",
        None,
        chip,
        HUSH_ABOUT,
        children,
        k,
        t,
    )
}

fn render_pulse_status_body(
    s: &DesktopState,
    status: &LocalClassifierStatus,
    k: &Kit,
    t: &PocketTokens,
) -> Vec<El> {
    let state = status.state.as_str();
    let downloading = state == "downloading";
    let unavailable = state == "unavailable";
    let ready = state == "ready";
    let failed = state == "failed";
    let update_available = ready && status.update_available == Some(true);
    let working = s.hush_ui.pulse_busy || downloading;
    let used = s.app.server_meta.classifier_model.as_deref() == Some(LOCAL_CLASSIFIER_SPEC);

    let mut out = Vec::new();

    // Facts: Version, On disk / Size, Runs on.
    let version = status
        .version
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .map(|v| format!("v{v}"))
        .unwrap_or_else(|| "—".to_string());
    let size_label = if ready { "On disk" } else { "Size" };
    let size = if ready {
        format_size_mb(status.size_mb.unwrap_or(123.0))
    } else {
        "≈123 MB".to_string()
    };
    let facts = [
        ("Version", version),
        (size_label, size),
        ("Runs on", "CPU".to_string()),
    ];
    out.push(facts_row("pulse-facts", &facts, k, t));

    if downloading {
        out.push(render_progress_box(
            "pulse",
            "Pulse Nano",
            state,
            &status.detail,
            CAN_CLOSE,
            k,
            t,
        ));
    } else if failed && !status.detail.trim().is_empty() {
        out.push(error_box(
            "pulse-failure",
            &failure_text(&status.detail),
            k,
            t,
        ));
    } else if (unavailable || state == "missing") && !status.detail.trim().is_empty() {
        out.push(
            col().key("pulse-note").w_full().min_w(0.0).child(
                text(status.detail.trim())
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        );
    } else if ready && !used {
        out.push(
            col().key("pulse-choose-note").w_full().min_w(0.0).child(
                text(choose_words(s.app.server_meta.classifier_model.as_deref()))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        );
    }

    if let Some(err) = s.hush_ui.pulse_error.as_deref() {
        out.push(error_box("pulse-action-error", err, k, t));
    }

    // Actions: Set up / Retry, Update, Remove, Use as classifier (no Cancel button).
    let show_setup = matches!(state, "missing" | "failed") && !unavailable && !downloading;
    let show_update = update_available && !downloading;
    let show_remove = ready && !downloading;
    let mut actions = row()
        .key("pulse-actions")
        .w_full()
        .min_w(0.0)
        .pt(2.0)
        .gap(10.0)
        .items_center()
        .flex_wrap();
    let mut has_actions = false;

    if show_setup {
        has_actions = true;
        let (vis, acc) = if failed {
            ("Retry", "Retry Pulse Nano")
        } else {
            ("Set up", "Set up Pulse Nano")
        };
        actions = actions.child(action_button_named(
            "pulse-setup",
            vis,
            acc,
            ButtonTone::Primary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.pulse_busy = true;
                st.hush_ui.pulse_error = None;
                st.hush_ui.pulse_confirm_remove = false;
                st.send_command(BackendCommand::SetupLocalClassifier);
            },
        ));
    }

    if show_update {
        has_actions = true;
        let latest = status
            .latest_version
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        let (vis, acc) = if latest.is_empty() {
            ("Update".to_string(), "Update Pulse Nano".to_string())
        } else {
            let v = format!("Update to v{latest}");
            (v.clone(), format!("{v} (Pulse Nano)"))
        };
        actions = actions.child(action_button_named(
            "pulse-update",
            &vis,
            &acc,
            ButtonTone::Primary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.pulse_busy = true;
                st.hush_ui.pulse_error = None;
                st.hush_ui.pulse_confirm_remove = false;
                st.send_command(BackendCommand::SetupLocalClassifier);
            },
        ));
    }

    if show_remove {
        has_actions = true;
        actions = actions.child(action_button_named(
            "pulse-remove",
            "Remove",
            "Remove Pulse Nano",
            ButtonTone::Secondary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.pulse_confirm_remove = true;
            },
        ));

        let toggle_body = row()
            .key("pulse-use-toggle")
            .min_h(38.0)
            .px(16.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(if used { t.brand_soft } else { t.card_raised })
            .border(
                1.0,
                if used {
                    t.brand.alpha(0.5)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(if used { t.brand_soft } else { k.c.hover })
            .press_fill(k.c.pressed)
            .child(
                text("Use as classifier")
                    .font(k.ty.ui_medium)
                    .color(if used { t.brand } else { t.text }),
            );
        if working {
            actions = actions.child(sheet_button(
                toggle_body,
                "Use as classifier",
                true,
                k,
                |_| {},
            ));
        } else {
            actions = actions.child(sheet_toggle(
                toggle_body,
                "Use as classifier",
                None,
                used,
                k,
                move |st| {
                    let next_on = st.app.server_meta.classifier_model.as_deref()
                        != Some(LOCAL_CLASSIFIER_SPEC);
                    st.app.server_meta.classifier_model = if next_on {
                        Some(LOCAL_CLASSIFIER_SPEC.to_string())
                    } else {
                        None
                    };
                    st.dispatch(AppAction::UpdateServerSetting {
                        key: "classifierModel".to_string(),
                        value: if next_on {
                            Value::String(LOCAL_CLASSIFIER_SPEC.to_string())
                        } else {
                            Value::Null
                        },
                    });
                },
            ));
        }
    }

    if has_actions {
        out.push(actions);
    }

    if s.hush_ui.pulse_confirm_remove {
        out.push(
            col()
                .key("pulse-remove-confirm")
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .gap(12.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .child(
                    text("Remove Pulse Nano's model?")
                        .font(k.ty.ui_medium)
                        .color(t.warn),
                )
                .child(text(PULSE_REMOVE_TEXT).font(k.ty.ui).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(10.0)
                        .items_center()
                        .justify_end()
                        .flex_wrap()
                        .child(action_button_named(
                            "pulse-remove-cancel",
                            "Cancel",
                            "Cancel removing Pulse Nano",
                            ButtonTone::Secondary,
                            false,
                            k,
                            t,
                            |st| {
                                st.hush_ui.pulse_confirm_remove = false;
                            },
                        ))
                        .child(action_button_named(
                            "pulse-remove-confirm-yes",
                            "Remove",
                            "Remove Pulse Nano's model",
                            ButtonTone::Danger,
                            false,
                            k,
                            t,
                            |st| {
                                st.hush_ui.pulse_confirm_remove = false;
                                st.hush_ui.pulse_busy = true;
                                st.hush_ui.pulse_error = None;
                                st.send_command(BackendCommand::RemoveLocalClassifier);
                            },
                        )),
                ),
        );
    }

    out
}

fn render_pulse_card(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    if !is_owner(s) {
        return model_card(
            "pulse-card",
            &icons::SPARKLE,
            "Pulse Nano",
            None,
            ("Owner only", t.muted, t.well, &icons::ALERT),
            PULSE_OWNER_ONLY,
            Vec::new(),
            k,
            t,
        );
    }

    let status = s
        .hush_ui
        .pulse_status
        .as_ref()
        .or(s.app.server_meta.local_classifier.as_ref());

    let chip = match status {
        Some(st) => {
            let (word, fg, bg) = pulse_state_chip(st, t);
            let icon = if st.state == "failed" {
                &icons::ALERT
            } else {
                &icons::CHECK
            };
            (word, fg, bg, icon)
        }
        None if s.hush_ui.pulse_loading => ("Checking", t.muted, t.well, &icons::CHECK),
        None => ("Not loaded", t.muted, t.well, &icons::CHECK),
    };

    let children = match status {
        Some(st) => render_pulse_status_body(s, st, k, t),
        None => {
            if let Some(err) = s.hush_ui.pulse_error.as_deref() {
                vec![error_box("pulse-load-error", err, k, t)]
            } else if s.hush_ui.pulse_loading {
                vec![
                    text("Checking Pulse Nano…")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ]
            } else {
                vec![
                    text("Pulse Nano status is not loaded yet.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ]
            }
        }
    };

    model_card(
        "pulse-card",
        &icons::SPARKLE,
        "Pulse Nano",
        Some("Experimental"),
        chip,
        PULSE_ABOUT,
        children,
        k,
        t,
    )
}

/// Renders the unified Pocket Models modal card (`ActiveModal::Hush`).
pub fn render_hush_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let hush_status = s.hush_ui.status.as_ref();
    let pulse_status = s.hush_ui.pulse_status.as_ref().or(s
        .app
        .server_meta
        .local_classifier
        .as_ref());

    let subtitle = if is_owner(s) {
        if hush_status.is_some() || pulse_status.is_some() {
            let ready_count = usize::from(hush_status.is_some_and(|h| h.model.state == "ready"))
                + usize::from(pulse_status.is_some_and(|p| p.state == "ready"));
            format!("{ready_count} of 2 set up · on this server")
        } else {
            SHEET_SUBTITLE.to_string()
        }
    } else {
        "The owner sets these up".to_string()
    };

    let refresh = (can_view_status(s) || is_owner(s)).then(|| {
        action_button(
            "hush-refresh",
            "Refresh",
            ButtonTone::Secondary,
            false,
            k,
            &t,
            |st: &mut DesktopState| {
                if can_view_status(st) {
                    st.hush_ui.loading = true;
                    st.hush_ui.error = None;
                    st.send_command(BackendCommand::LoadHushStatus);
                }
                if is_owner(st) {
                    st.hush_ui.pulse_loading = true;
                    st.hush_ui.pulse_error = None;
                    st.send_command(BackendCommand::LoadLocalClassifier);
                }
            },
        )
    });

    let header = modal_header(
        "hush",
        &HUSH_ICON,
        SHEET_TITLE,
        Some(&subtitle),
        refresh,
        k,
        &t,
    );

    let body = col()
        .key("hush-body")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(24.0)
        .gap(20.0)
        .child(render_hush_card(s, k, &t))
        .child(render_pulse_card(s, k, &t));

    let footer = row()
        .key("hush-footer")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("Local models run directly on this server.")
                .font(k.ty.caption())
                .color(t.muted)
                .grow(1.0)
                .flow(),
        )
        .child(action_button(
            "hush-done",
            "Done",
            ButtonTone::Secondary,
            false,
            k,
            &t,
            close_modal,
        ));

    col()
        .key("hush-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("hush-scroll")
                .w_full()
                .min_w(0.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(footer)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ExtSseEvent, ExtensionModuleRow, ExtensionUiModuleInfo, ExtensionWebInfo,
        ExtensionsResponse, HushStatus, HushTier, LocalModelStatus, ServerEvent,
    };
    use pp_state::ActiveModal;
    use rune::{A11yAuditRule, Env, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    use super::*;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn tier(
        id: &str,
        label: &str,
        engine: &str,
        size_mb: u32,
        ram_mb: u32,
        installed: bool,
    ) -> HushTier {
        HushTier {
            id: id.into(),
            label: label.into(),
            engine: engine.into(),
            size_mb,
            ram_mb,
            installed,
        }
    }

    fn status(state: &str, detail: &str) -> HushStatus {
        HushStatus {
            model: LocalModelStatus {
                state: state.into(),
                detail: detail.into(),
                model: "moonshine-base-int8".into(),
                size_mb: 74,
                version: None,
                latest_version: "0.3.1".into(),
                update_available: false,
                update_error: None,
            },
            tier: "lite".into(),
            tiers: vec![
                tier("lite", "Lite", "Moonshine", 74, 250, false),
                tier("accurate", "Accurate", "Parakeet", 344, 700, false),
                tier(
                    "multilingual",
                    "Multilingual",
                    "Parakeet v3",
                    671,
                    1900,
                    false,
                ),
            ],
        }
    }

    fn ready_status() -> HushStatus {
        let mut s = status("ready", "Set up (v0.3.1). Dictation runs on this server.");
        s.model.version = Some("0.3.1".into());
        s.tiers[0].installed = true;
        s
    }

    fn hush_state(
        role: &str,
        status: Option<HushStatus>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = role.into();
        st.app.server_meta.ui.push(ExtensionUiModuleInfo {
            module: "hush".into(),
            title: "Hush".into(),
            url: "/x/hush/1/index.js".into(),
            tools: Vec::new(),
        });
        st.hush_ui.status = status;
        st.app.active_modal = Some(ActiveModal::Hush);
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn scroll_into_hush_view(rt: &mut Runtime<DesktopState>, target_key: &str, clock: &mut f64) {
        if !rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("hush-scroll"))
        {
            return;
        }
        for _ in 0..16 {
            let body = rect_of(rt, "hush-scroll");
            let target = rect_of(rt, target_key);
            if target[1] >= body[1] && target[1] + target[3] <= body[1] + body[3] {
                return;
            }
            let (cx, cy) = (body[0] + body[2] * 0.5, body[1] + body[3] * 0.5);
            let dy = if target[1] < body[1] { 160.0 } else { -160.0 };
            rt.wheel(cx, cy, dy);
            *clock += 0.1;
            rt.frame(*clock);
        }
        settle(rt, clock);
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        scroll_into_hush_view(rt, key, clock);
        let _ = rect_of(rt, key);
        rt.click(key);
        *clock += 0.1;
        rt.frame(*clock);
        settle(rt, clock);
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        all_texts(rt).iter().any(|t| t.contains(needle))
    }

    fn find_live(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected live element `{key}`"))
    }

    fn assert_button_props(rt: &Runtime<DesktopState>, key: &str, name_prefix: &str) {
        let el = find_live(rt, key);
        assert_eq!(el.role, "button", "`{key}` must be a button");
        assert!(el.focusable, "`{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "`{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(name_prefix),
            "`{key}` accessible name {name:?} must start with {name_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(bad.is_empty(), "`{key}` has a11y issues: {bad:#?}");
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn has_command(cmds: &[BackendCommand], pred: impl Fn(&BackendCommand) -> bool) -> bool {
        cmds.iter().any(pred)
    }

    #[test]
    fn p151_missing_owner_sees_tiers_setup_and_remove_rules() {
        let (st, mut rx) = hush_state(
            "owner",
            Some(status(
                "missing",
                "Set up downloads the Moonshine Base model (about 74 MB).",
            )),
        );
        let mut rt = run(st);
        let mut clock = 1.0;

        assert_no_horizontal_overflow(&rt, "hush-modal-card", "hush 1280x800");
        assert!(has_text(&rt, "Hush"));
        assert!(has_text(&rt, "Not set up"));
        assert!(has_text(
            &rt,
            "English on Lite and Accurate; 25 European languages on Multilingual."
        ));
        assert!(has_text(&rt, "Moonshine · 74 MB · about 250 MB of memory"));
        assert!(has_text(&rt, "Parakeet · 344 MB · about 700 MB of memory"));
        assert!(has_text(
            &rt,
            "Parakeet v3 · 671 MB · about 1900 MB of memory"
        ));
        assert!(has_text(&rt, "≈74 MB"));
        assert!(has_text(&rt, "Moonshine Base (MIT)"));
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("hush-lite-credit"))
        );

        for (key, name) in [
            ("hush-close", "Close"),
            ("hush-refresh", "Refresh"),
            ("hush-setup", "Set up"),
            ("hush-tier-lite", "Lite"),
            ("hush-tier-accurate", "Accurate"),
            ("hush-tier-multilingual", "Multilingual"),
        ] {
            assert_button_props(&rt, key, name);
        }
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hush-remove"))
        );

        click_key(&mut rt, "hush-setup", &mut clock);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::HushSetup
        )));
        assert!(rt.state.hush_ui.busy);
    }

    #[test]
    fn p151_tier_choice_sends_put_setting() {
        let (st, mut rx) = hush_state("owner", Some(status("missing", "Set up downloads…")));
        let mut rt = run(st);
        let mut clock = 1.0;

        click_key(&mut rt, "hush-tier-accurate", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            has_command(&cmds, |c| matches!(
                c,
                BackendCommand::HushSetTier { tier } if tier == "accurate"
            )),
            "expected HushSetTier accurate, got {cmds:?}"
        );
        assert!(rt.state.hush_ui.busy);

        // A tier already chosen does nothing.
        let (st, mut rx) = hush_state("owner", Some(status("missing", "Set up downloads…")));
        let mut rt = run(st);
        let mut clock = 1.0;
        click_key(&mut rt, "hush-tier-lite", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            !has_command(&cmds, |c| matches!(c, BackendCommand::HushSetTier { .. })),
            "active tier must not send a setting, got {cmds:?}"
        );
    }

    #[test]
    fn p151_installing_shows_progress_and_disables_tier_choices() {
        let (st, mut rx) = hush_state(
            "owner",
            Some(status("installing", "Downloading vocab.json…")),
        );
        let mut rt = run(st);
        let mut clock = 1.0;

        assert!(has_text(&rt, "Setting up…"));
        assert!(has_text(&rt, "Downloading vocab.json…"));
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hush-setup"))
        );
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hush-remove"))
        );

        // The tier choices are disabled controls with names.
        for key in [
            "hush-tier-lite",
            "hush-tier-accurate",
            "hush-tier-multilingual",
        ] {
            let el = find_live(&rt, key);
            assert_eq!(el.role, "button", "{key} must be a button");
            assert!(
                el.accessible_name
                    .or(el.label)
                    .is_some_and(|n| !n.trim().is_empty()),
                "{key} must keep an accessible name when disabled"
            );
        }
        click_key(&mut rt, "hush-tier-accurate", &mut clock);
        assert!(
            !has_command(&drain(&mut rx), |c| matches!(
                c,
                BackendCommand::HushSetTier { .. }
            )),
            "disabled tier choice must not send a command"
        );
    }

    #[test]
    fn p151_failed_shows_failure_and_timeout_words() {
        let (st, _rx) = hush_state(
            "owner",
            Some(status("failed", "Setup failed: network down")),
        );
        let rt = run(st);
        assert!(has_text(&rt, "Setup failed: network down"));
        assert_button_props(&rt, "hush-setup", "Retry");

        let (st, _rx) = hush_state(
            "owner",
            Some(status(
                "failed",
                "Setup failed: The operation was aborted due to timeout",
            )),
        );
        let rt = run(st);
        assert!(has_text(&rt, TIMEOUT_FAILURE));
        assert!(has_text(
            &rt,
            "Setup failed: the download ran past the server's time limit. Try again."
        ));
        assert!(!TIMEOUT_FAILURE.contains("30") && !TIMEOUT_FAILURE.contains("10 minutes"));
    }

    #[test]
    fn p151_update_available_shows_update_button() {
        let mut s = ready_status();
        s.model.version = Some("0.3.0".into());
        s.model.update_available = true;
        s.model.detail = "Set up (v0.3.0). Update to v0.3.1 available.".into();
        let (st, mut rx) = hush_state("owner", Some(s));
        let mut rt = run(st);
        let mut clock = 1.0;

        let label = find_live(&rt, "hush-update")
            .accessible_name
            .or_else(|| find_live(&rt, "hush-update").label)
            .unwrap_or_default();
        assert_eq!(label, "Update to v0.3.1");
        assert_button_props(&rt, "hush-update", "Update to v0.3.1");
        assert!(has_text(&rt, "Update"));

        click_key(&mut rt, "hush-update", &mut clock);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::HushSetup
        )));
    }

    #[test]
    fn p151_remove_asks_confirm_and_sends_remove() {
        let (st, mut rx) = hush_state("owner", Some(ready_status()));
        let mut rt = run(st);
        let mut clock = 1.0;

        assert_button_props(&rt, "hush-remove", "Remove");
        click_key(&mut rt, "hush-remove", &mut clock);
        assert!(has_text(&rt, "Remove Hush's model?"));
        assert!(has_text(
            &rt,
            "Its files are deleted from this server. Setting it up again downloads about 74 MB."
        ));
        assert_button_props(&rt, "hush-remove-cancel", "Cancel");
        assert_button_props(&rt, "hush-remove-confirm-yes", "Remove");

        click_key(&mut rt, "hush-remove-cancel", &mut clock);
        assert!(!has_text(&rt, "Remove Hush's model?"));
        assert!(drain(&mut rx).is_empty());

        click_key(&mut rt, "hush-remove", &mut clock);
        click_key(&mut rt, "hush-remove-confirm-yes", &mut clock);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::HushRemove
        )));
        assert!(rt.state.hush_ui.busy);
    }

    #[test]
    fn p151_remove_confirm_names_all_models_when_multiple_installed() {
        let mut s = ready_status();
        s.tiers[1].installed = true;
        s.tiers[2].installed = true;
        let (st, _rx) = hush_state("owner", Some(s));
        let mut rt = run(st);
        let mut clock = 1.0;
        click_key(&mut rt, "hush-remove", &mut clock);
        assert!(has_text(
            &rt,
            "All installed models are deleted from this server. Setting it up again downloads about 74 MB."
        ));
        assert!(!has_text(&rt, "Both its models"));
    }

    #[test]
    fn p151_three_tiers_choose_multilingual_and_show_installed_marker() {
        let mut s = status(
            "missing",
            "Set up downloads the Moonshine Base model (about 74 MB).",
        );
        s.tiers[2].installed = true;
        let (st, mut rx) = hush_state("owner", Some(s));
        let mut rt = run(st);
        let mut clock = 1.0;

        assert!(has_text(&rt, "Multilingual On disk"));
        assert_button_props(&rt, "hush-tier-multilingual", "Multilingual");
        click_key(&mut rt, "hush-tier-multilingual", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            has_command(&cmds, |c| matches!(
                c,
                BackendCommand::HushSetTier { tier } if tier == "multilingual"
            )),
            "expected HushSetTier multilingual, got {cmds:?}"
        );
    }

    #[test]
    fn p151_credit_follows_chosen_tier() {
        let mut s = ready_status();
        s.tier = "accurate".into();
        s.tiers[1].installed = true;
        let (st, _rx) = hush_state("owner", Some(s));
        let rt = run(st);
        assert!(has_text(&rt, "Parakeet TDT 0.6B v2 speech model"));
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("hush-accurate-credit"))
        );
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hush-multilingual-credit"))
        );

        let mut s = ready_status();
        s.tier = "multilingual".into();
        s.tiers[2].installed = true;
        s.model.size_mb = 671;
        s.model.version = Some("1.0.0".into());
        let (st, _rx) = hush_state("owner", Some(s));
        let rt = run(st);
        assert!(has_text(&rt, "Parakeet TDT 0.6B v3 speech model"));
        assert!(has_text(&rt, "onnx-asr-v0.13 revision"));
        assert!(has_text(
            &rt,
            "CC-BY-4.0 (huggingface.co/nvidia/parakeet-tdt-0.6b-v3)"
        ));
        assert!(has_text(&rt, "ONNX Runtime (MIT)"));
        assert!(has_text(&rt, "Parakeet v3"));
        assert!(has_text(&rt, "671 MB"));
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("hush-multilingual-credit"))
        );
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hush-accurate-credit"))
        );
    }

    #[test]
    fn p151_unknown_tier_renders_from_server_fields() {
        let mut s = status("missing", "Set up downloads a model.");
        s.tier = "future".into();
        s.model.size_mb = 999;
        s.tiers
            .push(tier("future", "Future", "FutureEngine", 999, 4000, true));
        let (st, mut rx) = hush_state("owner", Some(s));
        let mut rt = run(st);
        let mut clock = 1.0;

        assert!(has_text(
            &rt,
            "FutureEngine · 999 MB · about 4000 MB of memory"
        ));
        assert!(has_text(&rt, "FutureEngine"));
        assert!(has_text(&rt, "≈999 MB"));
        assert_button_props(&rt, "hush-tier-future", "Future");
        for key in [
            "hush-lite-credit",
            "hush-accurate-credit",
            "hush-multilingual-credit",
        ] {
            assert!(
                rt.elements().iter().all(|e| e.key.as_deref() != Some(key)),
                "unknown tier must not get {key}"
            );
        }
        click_key(&mut rt, "hush-tier-future", &mut clock);
        assert!(
            !has_command(&drain(&mut rx), |c| matches!(
                c,
                BackendCommand::HushSetTier { .. }
            )),
            "active unknown tier must not send a setting"
        );
    }

    #[test]
    fn p151_non_owner_is_read_only_and_viewer_has_no_actions() {
        let (st, _rx) = hush_state(
            "editor",
            Some(status(
                "missing",
                "Set up downloads the Moonshine Base model (about 74 MB).",
            )),
        );
        let rt = run(st);
        for key in [
            "hush-setup",
            "hush-remove",
            "hush-tier-lite",
            "hush-tier-accurate",
        ] {
            assert!(
                rt.elements().iter().all(|e| e.key.as_deref() != Some(key)),
                "non-owner must not see {key}"
            );
        }
        assert!(has_text(&rt, ASK_OWNER));
        assert!(has_text(&rt, "Set up downloads the Moonshine Base model"));

        let (st, _rx) = hush_state("viewer", Some(ready_status()));
        let rt = run(st);
        for key in [
            "hush-setup",
            "hush-remove",
            "hush-tier-lite",
            "hush-tier-accurate",
            "hush-refresh",
        ] {
            assert!(
                rt.elements().iter().all(|e| e.key.as_deref() != Some(key)),
                "viewer must not see {key}"
            );
        }
        assert!(has_text(&rt, VIEW_ONLY));
        assert!(has_text(&rt, "Ready"));
    }

    #[test]
    fn p151_state_events_update_sheet_and_ext_status_is_recorded() {
        let (mut st, mut rx) = hush_state("owner", Some(status("missing", "Set up downloads…")));
        st.app.active_modal = Some(ActiveModal::Hush);

        let payload =
            serde_json::to_value(status("installing", "Downloading model files…")).unwrap();
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtEvent(ExtSseEvent {
            module: "hush".into(),
            event: "status".into(),
            data: payload,
        })));
        assert_eq!(
            st.hush_ui.status.as_ref().map(|s| s.model.state.as_str()),
            Some("installing")
        );
        assert!(
            st.app.ext_statuses.contains_key("hush"),
            "hush status event must be kept in AppState::ext_statuses"
        );

        st.hush_ui.busy = true;
        st.apply_backend_event(BackendEvent::HushFailed {
            error: "Setup is under way.".into(),
        });
        assert_eq!(st.hush_ui.error.as_deref(), Some("Setup is under way."));
        assert!(!st.hush_ui.busy);

        let rt = run(st);
        assert!(has_text(&rt, "Setup is under way."));

        let mut rt = rt;
        rt.state
            .apply_backend_event(BackendEvent::HushStatusLoaded(Box::new(ready_status())));
        assert_eq!(
            rt.state
                .hush_ui
                .status
                .as_ref()
                .map(|s| s.model.state.as_str()),
            Some("ready")
        );
        assert!(rt.state.hush_ui.error.is_none());
        assert!(!rt.state.hush_ui.busy);
        let _ = drain(&mut rx);
    }

    #[test]
    fn p151_open_hush_sheet_loads_status_for_steerers_only() {
        let (mut st, mut rx) = hush_state("owner", None);
        st.app.active_modal = None;
        open_hush_sheet(&mut st);
        assert_eq!(st.app.active_modal, Some(ActiveModal::Hush));
        assert!(st.hush_ui.loading);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::LoadHushStatus
        )));

        let (mut st, mut rx) = hush_state("viewer", None);
        st.app.active_modal = None;
        open_hush_sheet(&mut st);
        assert_eq!(st.app.active_modal, Some(ActiveModal::Hush));
        assert!(!st.hush_ui.loading);
        assert!(drain(&mut rx).is_empty(), "viewer must not request status");
    }

    #[test]
    fn p151_extensions_inspector_opens_hush_sheet_instead_of_web_link() {
        let (mut st, mut rx) = hush_state("owner", None);
        st.app.active_modal = Some(ActiveModal::Extensions);
        st.app.extensions = Some(ExtensionsResponse {
            modules: vec![ExtensionModuleRow {
                file: "hush.ts".into(),
                title: "Hush".into(),
                source: "built-in".into(),
                path: None,
                summary: "Dictation on this server.".into(),
                enabled: true,
                required: false,
                pip: None,
                extensions: Vec::new(),
                web: Some(ExtensionWebInfo {
                    settings: true,
                    ..Default::default()
                }),
                error: None,
            }],
            guard: Default::default(),
            drop_ins: None,
        });
        st.app.selected_extension_file = Some("hush.ts".into());
        let mut rt = run(st);
        let mut clock = 1.0;

        assert!(has_text(&rt, "Desktop screen: Hush"));
        assert!(!has_text(&rt, crate::ext_ui::OPEN_IN_WEB_LABEL));
        assert_button_props(&rt, "ext-open-native-hush.ts", "Open Hush");

        click_key(&mut rt, "ext-open-native-hush.ts", &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Hush));
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::LoadHushStatus
        )));
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::LoadLocalClassifier
        )));
    }

    fn pulse_status(state: &str, detail: &str) -> LocalClassifierStatus {
        LocalClassifierStatus {
            spec: LOCAL_CLASSIFIER_SPEC.into(),
            available: state == "ready",
            runtime_available: state != "unavailable",
            state: state.into(),
            version: if state == "ready" {
                Some("0.5.0".into())
            } else {
                None
            },
            latest_version: Some("0.5.0".into()),
            update_available: Some(false),
            backbone: Some("modernbert-tiny".into()),
            size_mb: if state == "ready" { Some(123.0) } else { None },
            detail: detail.into(),
        }
    }

    #[test]
    fn alpha7_parse_download_progress_handles_real_and_non_progress_details() {
        assert_eq!(
            parse_download_progress("installing", "Downloading the model: 31 of 74 MB…"),
            Some(DownloadProgress {
                done_mb: 31,
                total_mb: 74,
                percent: 42,
            })
        );
        assert_eq!(
            parse_download_progress("installing", "Downloading the model: 0 of 74 MB…"),
            Some(DownloadProgress {
                done_mb: 0,
                total_mb: 74,
                percent: 0,
            })
        );
        assert_eq!(
            parse_download_progress("installing", "Downloading the model: 74 of 74 MB…"),
            Some(DownloadProgress {
                done_mb: 74,
                total_mb: 74,
                percent: 100,
            })
        );
        assert_eq!(
            parse_download_progress("installing", "Downloading the model: 80 of 74 MB…"),
            Some(DownloadProgress {
                done_mb: 80,
                total_mb: 74,
                percent: 100,
            })
        );
        assert_eq!(
            parse_download_progress("installing", "Downloading the model: 10 of 0 MB…"),
            Some(DownloadProgress {
                done_mb: 10,
                total_mb: 0,
                percent: 0,
            })
        );
        assert_eq!(
            parse_download_progress("installing", "Installing onnxruntime-node 1.24.3…"),
            None
        );
        assert_eq!(
            parse_download_progress(
                "downloading",
                "Downloading backbone.int8.onnx (118.4 MB, 1/5)…"
            ),
            None
        );
        assert_eq!(
            parse_download_progress("ready", "Downloading the model: 31 of 74 MB…"),
            None
        );
    }

    #[test]
    fn alpha7_hush_real_download_progress_and_no_cancel_button() {
        let (st, _rx) = hush_state(
            "owner",
            Some(status("installing", "Downloading the model: 31 of 74 MB…")),
        );
        let rt = run(st);

        assert!(has_text(&rt, "Pocket Models"));
        assert!(has_text(&rt, "Setting up…"));
        assert!(has_text(&rt, "42%"));
        assert!(has_text(&rt, "Downloading the model: 31 of 74 MB…"));
        assert!(has_text(&rt, CAN_CLOSE));
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("hush-progress-bar")),
            "determinate Hush download must render progress bar"
        );
        assert!(
            !all_texts(&rt).iter().any(|t| t == "Cancel"),
            "no Cancel button while installing (owner decision)"
        );

        // Indeterminate step must NOT invent fake percentages or render a determinate bar.
        let (st2, _rx2) = hush_state(
            "owner",
            Some(status("installing", "Installing onnxruntime-node 1.24.3…")),
        );
        let rt2 = run(st2);
        assert!(has_text(&rt2, "Installing onnxruntime-node 1.24.3…"));
        assert!(
            rt2.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hush-progress-bar")),
            "indeterminate step must not render fake determinate bar"
        );
        assert!(
            rt2.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hush-progress-percent")),
            "indeterminate step must not invent fake percent"
        );
    }

    #[test]
    fn alpha7_pulse_nano_lifecycle_setup_progress_ready_toggle_and_remove() {
        use pp_protocol::types::{HelloPayload, ServerMeta, UserInfo};

        let (mut st, mut rx) = hush_state("owner", Some(ready_status()));
        st.hush_ui.pulse_status = Some(pulse_status(
            "missing",
            "Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand).",
        ));
        let mut rt = run(st);
        let mut clock = 1.0;

        assert!(has_text(&rt, "Pocket Models"));
        assert!(has_text(&rt, "Pulse Nano"));
        assert!(has_text(&rt, "Experimental"));
        assert!(has_text(&rt, "≈123 MB"));
        assert!(has_text(&rt, "CPU"));
        assert_button_props(&rt, "pulse-setup", "Set up");
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("pulse-remove"))
        );

        // Click Set up -> sends SetupLocalClassifier, sets busy, disables button.
        click_key(&mut rt, "pulse-setup", &mut clock);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::SetupLocalClassifier
        )));
        assert!(rt.state.hush_ui.pulse_busy);
        let setup_el = find_live(&rt, "pulse-setup");
        assert!(
            setup_el.disabled,
            "pulse-setup must be disabled while setup request is in flight"
        );

        // Server pushes live progress via Hello SSE event (`server.localClassifier`).
        let meta = ServerMeta {
            local_classifier: Some(pulse_status(
                "downloading",
                "Downloading backbone.int8.onnx (118.4 MB, 1/5)…",
            )),
            ..ServerMeta::default()
        };
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::Hello(Box::new(
                HelloPayload {
                    connection: "conn-1".into(),
                    user: UserInfo {
                        id: "u-owner".into(),
                        name: "Owner".into(),
                        role: "owner".into(),
                        sessions: None,
                    },
                    users: Vec::new(),
                    models: Vec::new(),
                    guard: Default::default(),
                    server: meta,
                    folder_favorites: Vec::new(),
                    themes: Vec::new(),
                },
            ))));
        });
        settle(&mut rt, &mut clock);
        assert!(has_text(&rt, "Setting up…"));
        assert!(has_text(
            &rt,
            "Downloading backbone.int8.onnx (118.4 MB, 1/5)…"
        ));
        assert!(has_text(&rt, CAN_CLOSE));
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("pulse-setup")),
            "pulse-setup hides while server reports downloading"
        );
        assert!(
            !all_texts(&rt).iter().any(|t| t == "Cancel"),
            "no Cancel button while downloading Pulse Nano"
        );

        // Failure event -> shows error box and Retry.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::LocalClassifierLoaded(Box::new(pulse_status(
                "failed",
                "Pulse Nano setup failed: network down",
            ))));
        });
        settle(&mut rt, &mut clock);
        assert!(has_text(&rt, "Pulse Nano setup failed: network down"));
        assert_button_props(&rt, "pulse-setup", "Retry");

        // Ready state -> shows version, size, Remove, and Use as classifier toggle.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::LocalClassifierLoaded(Box::new(pulse_status(
                "ready",
                "Pulse Nano v0.5.0 is installed (123 MB, offline CPU).",
            ))));
        });
        settle(&mut rt, &mut clock);
        assert!(has_text(&rt, "v0.5.0"));
        assert!(has_text(&rt, "123 MB"));
        assert!(has_text(&rt, "No classifier selected yet."));
        assert_button_props(&rt, "pulse-remove", "Remove");
        assert_button_props(&rt, "pulse-use-toggle", "Use as classifier");

        // Toggle "Use as classifier" on -> dispatches UpdateServerSetting classifierModel.
        click_key(&mut rt, "pulse-use-toggle", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            has_command(&cmds, |c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "classifierModel" && value.as_str() == Some(LOCAL_CLASSIFIER_SPEC)
            )),
            "expected UpdateServerSetting classifierModel=local/pulse-nano, got {cmds:?}"
        );
        assert_eq!(
            rt.state.app.server_meta.classifier_model.as_deref(),
            Some(LOCAL_CLASSIFIER_SPEC)
        );

        // Remove flow: Cancel then Confirm.
        click_key(&mut rt, "pulse-remove", &mut clock);
        assert!(has_text(&rt, "Remove Pulse Nano's model?"));
        assert!(has_text(&rt, PULSE_REMOVE_TEXT));
        assert_button_props(&rt, "pulse-remove-cancel", "Cancel");
        assert_button_props(&rt, "pulse-remove-confirm-yes", "Remove");

        click_key(&mut rt, "pulse-remove-cancel", &mut clock);
        assert!(!has_text(&rt, "Remove Pulse Nano's model?"));
        assert!(drain(&mut rx).is_empty());

        click_key(&mut rt, "pulse-remove", &mut clock);
        click_key(&mut rt, "pulse-remove-confirm-yes", &mut clock);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::RemoveLocalClassifier
        )));
        assert!(rt.state.hush_ui.pulse_busy);

        // Server responds with missing after removal -> clears classifier_model selection.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::LocalClassifierLoaded(Box::new(pulse_status(
                "missing",
                "Pulse Nano is not set up yet.",
            ))));
        });
        settle(&mut rt, &mut clock);
        assert_eq!(rt.state.app.server_meta.classifier_model, None);
        assert!(!rt.state.hush_ui.pulse_busy);
    }

    #[test]
    fn alpha7_pulse_nano_non_owner_is_locked_and_does_not_fetch() {
        let (mut st, mut rx) = hush_state("editor", Some(ready_status()));
        st.app.active_modal = None;
        open_pocket_models_sheet(&mut st);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::LoadHushStatus
        )));
        assert!(
            !has_command(&cmds, |c| matches!(c, BackendCommand::LoadLocalClassifier)),
            "non-owner must not call GET /api/classifier/local"
        );

        let rt = run(st);
        assert!(has_text(&rt, "Pulse Nano"));
        assert!(has_text(&rt, "Owner only"));
        assert!(has_text(&rt, PULSE_OWNER_ONLY));
        for key in ["pulse-setup", "pulse-remove", "pulse-use-toggle"] {
            assert!(
                rt.elements().iter().all(|e| e.key.as_deref() != Some(key)),
                "non-owner must not see {key}"
            );
        }
    }

    #[test]
    fn alpha7_pocket_models_narrow_viewport_focus_a11y_and_reduced_motion() {
        use rune::{Key, KeyEvent, Mods};

        // 1. Narrow viewport (420x800): no horizontal overflow, zero a11y audit issues.
        let (mut st, _rx) = hush_state(
            "owner",
            Some(status("installing", "Downloading the model: 31 of 74 MB…")),
        );
        st.hush_ui.pulse_status = Some(pulse_status(
            "missing",
            "Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand).",
        ));
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (420.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        assert_no_horizontal_overflow(&rt, "hush-modal-card", "pocket models 420x800");
        let a11y_bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("hush-") || k.starts_with("pulse-"))
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::DuplicateSiblingName
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            a11y_bad.is_empty(),
            "Pocket Models must have zero a11y issues on narrow viewport: {a11y_bad:#?}"
        );

        // 2. Keyboard Tab reaches header refresh, close, and pulse-setup.
        let mut seen = Vec::new();
        for _ in 0..24 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if let Some(k) = rt.presented_focus_key() {
                seen.push(k.to_string());
            }
        }
        for expected in ["hush-refresh", "hush-close", "pulse-setup"] {
            assert!(
                seen.iter().any(|k| k == expected),
                "Tab must reach `{expected}`, visited: {seen:?}"
            );
        }

        // 3. Reduced motion holds the progress spinner still.
        let prev_still = crate::ui::working_mark::draws_still();
        crate::ui::working_mark::draw_still(false);
        let (mut st_rm, _rx_rm) = hush_state(
            "owner",
            Some(status("installing", "Downloading the model: 31 of 74 MB…")),
        );
        st_rm.app.motion = pp_state::MotionPref::Reduced;
        let mut rt_rm = Runtime::new(st_rm, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        rt_rm.set_system_reduced_motion(true);
        rt_rm.frame(0.0);
        let snap1 = rt_rm.frame_snapshot(0.1).snapshot.commands;
        let snap2 = rt_rm.frame_snapshot(0.9).snapshot.commands;
        crate::ui::working_mark::draw_still(prev_still);
        assert_eq!(
            snap1, snap2,
            "reduced motion must keep Pocket Models progress spinner still across frames"
        );
    }

    #[test]
    fn desktop_dialog_pocket_models_layout_progress_targets_and_footer() {
        for viewport in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            let (mut st, _rx) = hush_state(
                "owner",
                Some(status("installing", "Downloading the model: 31 of 74 MB…")),
            );
            st.hush_ui.pulse_status = Some(pulse_status(
                "missing",
                "Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand).",
            ));
            let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
            let mut clock = 0.0;
            settle(&mut rt, &mut clock);

            assert_no_horizontal_overflow(
                &rt,
                "hush-modal-card",
                &format!("Pocket Models desktop layout {viewport:?}"),
            );

            // Large, clear progress bar (>= 10 pt tall) with explicit "X of Y MB" and percent labels.
            let bar = find_live(&rt, "hush-progress-bar");
            assert!(
                bar.rect[3] >= 10.0,
                "Hush progress bar must be large and clear (>= 10 pt tall), got {:.1}",
                bar.rect[3]
            );
            assert!(
                has_text(&rt, "31 of 74 MB"),
                "Hush progress header must show explicit X of Y MB label"
            );
            assert!(has_text(&rt, "42%"));

            // Roomy tier cards (>= 48 pt) and action buttons (>= 36 pt).
            let tier = find_live(&rt, "hush-tier-lite");
            assert!(
                tier.rect[3] >= 48.0,
                "Hush tier card must be roomy (>= 48 pt tall), got {:.1}",
                tier.rect[3]
            );
            let setup = find_live(&rt, "pulse-setup");
            assert!(
                setup.target[3] >= 36.0,
                "Pulse Nano Set up button must be >= 36 pt tall, got {:?}",
                setup.target
            );

            // Fixed footer sits below scroll body with right-aligned Done button that closes modal.
            let card = rect_of(&rt, "hush-panel");
            let scroll = rect_of(&rt, "hush-scroll");
            let footer = rect_of(&rt, "hush-footer");
            let done = find_live(&rt, "hush-done");
            assert!(
                scroll[1] + scroll[3] <= footer[1] + 1.5
                    && footer[1] + footer[3] <= card[1] + card[3] + 1.5,
                "Hush scroll body must stay above fixed footer at {viewport:?}"
            );
            assert!(
                done.target[3] >= 36.0 && done.rect[0] > footer[0] + footer[2] * 0.5,
                "Hush Done button must be >= 36 pt tall and right-aligned"
            );
            assert_button_props(&rt, "hush-done", "Done");

            click_key(&mut rt, "hush-done", &mut clock);
            assert!(
                rt.state.app.active_modal.is_none(),
                "Hush Done button must close modal at {viewport:?}"
            );
        }
    }
}
