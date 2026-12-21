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

use pp_protocol::types::{
    GuardStatus, HushStatus, HushTier, LocalClassifierStatus, LocalModelStatus,
};
use pp_state::{ActiveModal, AppAction};
use rune::{Color, El, Icon, ScrollSpec, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{DesktopState, SettingsSection, assistant_enabled, pip_available};
use crate::assistant_shortcut::{host_key_platform, shortcut_text};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::server_compat::{ServerFeature, server_feature_available};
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
const PIPPEN_ABOUT: &str = "Spoken replies: PiP reads its answers aloud. English only for now.";
const PIPPEN_SIZE_FALLBACK_MB: u32 = 38;
const PIPPEN_CREDIT: &str = "ONNX Runtime (MIT) runs the Pippen 18.2M FP16 voice model (about 38 MB) on the CPU. Its weights and tokenizer are licensed under CC-BY-4.0, derived from Kyutai's pocket-tts-without-voice-cloning and the Mimi decoder, fine-tuned on synthetic Pippen speech only: no real human voice was recorded or cloned. It comes from the TannerMidd/pippen-voice release on GitHub, checked against pinned SHA-256 sums.";
const ASSISTANT_ABOUT: &str = "Hush (dictation) and Pippen voice run locally — no audio leaves this machine. Pippen voice supports English only for now; Hush adds 25 European languages on its Multilingual tier.";
const ASK_VOICE: &str = "Spoken replies need Pippen voice. Ask the owner to set this up.";
const NEEDS_VOICE: &str = "Requires Pippen voice · this device";
const NO_PIP: &str = "Assistant mode also needs PiP, which is off here: turn it on in Extensions.";
const NOT_YOURS: &str = "The mic in the message box uses Hush. Assistant mode talks to PiP, which is the owner's alone here.";
const PULSE_ABOUT: &str = "Local classifier: run outcomes, stall checks, memory, PiP search, relay screening. English only for now. Images and custom schemas still need a cloud classifier.";
const PULSE_OWNER_ONLY: &str = "Managed by the owner.";
const LANCET_ABOUT: &str = "Checks risky tool calls before they run.";
const LANCET_MODULE_OFF_NOTE: &str = "Off in Pi Pocket: tool calls run unchecked here.";
const LANCET_PI_OFF: &str =
    "Off in Pi's own settings (~/.pi/lancet-guard.json), so it does not run here either.";
const LANCET_OFF_TEXT: &str = "bash, background, write, and edit calls run without its check in every session here until it is on again.";
const LANCET_SIZE: &str = "≈113 MB";
const ASK_OWNER_GUARD: &str = "Ask the owner to set this up.";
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

static SPEAKER_ICON: Icon = Icon {
    name: "speaker",
    view: 24.0,
    body: r#"<path d="M4 9.5h3L12 5v14l-5-4.5H4z M15.5 8.5a5 5 0 010 7 M18.5 5.5a9 9 0 010 13" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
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

/// Multi-step "Get assistant ready" progress (`web/pocket-models.js` `run`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantSetupRun {
    pub active: bool,
    pub spoken: bool,
    /// Current step: `"hush"`, `"pippen"`, or `"done"`.
    pub stage: &'static str,
    pub failed_at: Option<&'static str>,
    pub error: Option<String>,
}

/// UI state of the Pocket Models sheet, stored behind `Box` on `DesktopState`.
#[derive(Debug)]
pub struct HushSheetState {
    pub status: Option<HushStatus>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub confirm_remove: bool,
    /// Pippen voice (local TTS) status (`GET /api/x/pippen-voice/status`).
    pub pippen_status: Option<LocalModelStatus>,
    pub pippen_loading: bool,
    pub pippen_busy: bool,
    pub pippen_off: bool,
    pub pippen_error: Option<String>,
    pub pippen_confirm_remove: bool,
    /// Whether "Get assistant ready" includes Pippen voice + Spoken replies (default `true`).
    pub include_spoken_replies: bool,
    /// Active or recently finished "Get assistant ready" orchestration.
    pub assistant_setup: Option<AssistantSetupRun>,
    /// Local Pulse Nano classifier status (owner-only).
    pub pulse_status: Option<LocalClassifierStatus>,
    pub pulse_loading: bool,
    pub pulse_busy: bool,
    pub pulse_error: Option<String>,
    pub pulse_confirm_remove: bool,
    /// Lancet Guard card: the owner asked to turn the module off and must confirm.
    pub guard_confirm_off: bool,
}

impl Default for HushSheetState {
    fn default() -> Self {
        Self {
            status: None,
            loading: false,
            busy: false,
            error: None,
            confirm_remove: false,
            pippen_status: None,
            pippen_loading: false,
            pippen_busy: false,
            pippen_off: false,
            pippen_error: None,
            pippen_confirm_remove: false,
            include_spoken_replies: true,
            assistant_setup: None,
            pulse_status: None,
            pulse_loading: false,
            pulse_busy: false,
            pulse_error: None,
            pulse_confirm_remove: false,
            guard_confirm_off: false,
        }
    }
}

impl HushSheetState {
    pub fn status_updated(&mut self, status: HushStatus) {
        if let Some(run) = self.assistant_setup.as_mut()
            && !run.active
            && run.failed_at == Some("hush")
            && status.model.state == "ready"
        {
            run.failed_at = None;
            run.error = None;
        }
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

    pub fn pippen_status_updated(&mut self, status: LocalModelStatus) {
        if let Some(run) = self.assistant_setup.as_mut()
            && !run.active
            && run.failed_at == Some("pippen")
            && status.state == "ready"
        {
            run.failed_at = None;
            run.error = None;
        }
        self.pippen_status = Some(status);
        self.pippen_loading = false;
        self.pippen_busy = false;
        self.pippen_off = false;
        self.pippen_error = None;
        self.pippen_confirm_remove = false;
    }

    pub fn pippen_marked_off(&mut self) {
        self.pippen_status = None;
        self.pippen_loading = false;
        self.pippen_busy = false;
        self.pippen_off = true;
        self.pippen_confirm_remove = false;
    }

    pub fn pippen_failed(&mut self, error: String) {
        self.pippen_loading = false;
        self.pippen_busy = false;
        self.pippen_error = Some(error);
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

impl DesktopState {
    /// Starts the owner's one-click "Get assistant ready" setup flow (`web/pocket-models.js` `getAssistantReady`):
    /// sets up Hush, then (when `include_spoken`) Pippen voice, and turns on Spoken replies.
    pub fn start_assistant_setup(&mut self, include_spoken: bool) {
        if !is_owner(self) {
            return;
        }
        if self
            .hush_ui
            .assistant_setup
            .as_ref()
            .is_some_and(|r| r.active)
        {
            return;
        }
        self.hush_ui.error = None;
        self.hush_ui.pippen_error = None;
        self.hush_ui.assistant_setup = Some(AssistantSetupRun {
            active: true,
            spoken: include_spoken,
            stage: "hush",
            failed_at: None,
            error: None,
        });
        self.advance_assistant_setup_run();
    }

    /// Advances an active "Get assistant ready" setup run when Hush or Pippen status updates.
    pub fn advance_assistant_setup_run(&mut self) {
        let Some(run) = self.hush_ui.assistant_setup.clone() else {
            return;
        };
        if !run.active {
            return;
        }

        let hush_state = self.hush_ui.status.as_ref().map(|s| s.model.state.as_str());
        let pippen_state = self
            .hush_ui
            .pippen_status
            .as_ref()
            .map(|s| s.state.as_str());

        match run.stage {
            "hush" => match hush_state {
                Some("ready") => {
                    if run.spoken {
                        if let Some(r) = self.hush_ui.assistant_setup.as_mut() {
                            r.stage = "pippen";
                        }
                        self.advance_assistant_setup_run();
                    } else if let Some(r) = self.hush_ui.assistant_setup.as_mut() {
                        r.stage = "done";
                        r.active = false;
                    }
                }
                Some("installing") => {}
                Some("failed") | Some("unavailable") => {
                    let detail = self
                        .hush_ui
                        .status
                        .as_ref()
                        .map(|s| s.model.detail.clone())
                        .unwrap_or_else(|| "Hush setup failed.".to_string());
                    self.fail_assistant_setup_step("hush", detail);
                }
                _ => {
                    if !self.hush_ui.busy {
                        self.hush_ui.busy = true;
                        self.hush_ui.error = None;
                        self.send_command(BackendCommand::HushSetup);
                    }
                }
            },
            "pippen" => match pippen_state {
                Some("ready") => {
                    self.app.assistant_speak = true;
                    self.save_prefs();
                    if let Some(r) = self.hush_ui.assistant_setup.as_mut() {
                        r.stage = "done";
                        r.active = false;
                    }
                }
                Some("installing") => {}
                Some("failed") | Some("unavailable") => {
                    let detail = self
                        .hush_ui
                        .pippen_status
                        .as_ref()
                        .map(|s| s.detail.clone())
                        .unwrap_or_else(|| "Pippen voice setup failed.".to_string());
                    self.fail_assistant_setup_step("pippen", detail);
                }
                _ => {
                    if !self.hush_ui.pippen_busy {
                        self.hush_ui.pippen_busy = true;
                        self.hush_ui.pippen_error = None;
                        self.send_command(BackendCommand::PippenSetup);
                    }
                }
            },
            _ => {}
        }
    }

    pub fn fail_assistant_setup_step(&mut self, step: &'static str, error: String) {
        if let Some(run) = self.hush_ui.assistant_setup.as_mut()
            && run.active
        {
            run.active = false;
            run.failed_at = Some(step);
            run.error = Some(error);
        }
    }
}

fn is_owner(s: &DesktopState) -> bool {
    s.app.user.role.eq_ignore_ascii_case("owner")
}

fn can_view_status(s: &DesktopState) -> bool {
    !s.app.user.role.eq_ignore_ascii_case("viewer")
}

/// Opens the Pocket Models sheet and asks the server for Hush, Pippen voice (when the person may
/// read them), and Pulse Nano status (for the owner).
pub fn open_pocket_models_sheet(st: &mut DesktopState) {
    st.hush_ui.error = None;
    st.hush_ui.confirm_remove = false;
    st.hush_ui.pippen_error = None;
    st.hush_ui.pippen_confirm_remove = false;
    st.hush_ui.pulse_error = None;
    st.hush_ui.pulse_confirm_remove = false;
    st.hush_ui.guard_confirm_off = false;
    st.app.active_modal = Some(ActiveModal::Hush);
    if can_view_status(st) {
        st.hush_ui.loading = st.hush_ui.status.is_none();
        st.send_command(BackendCommand::LoadHushStatus);
        if server_feature_available(st, ServerFeature::VoiceReadAloud) {
            if st.hush_ui.pippen_status.is_none()
                && let Some(known) = st.assistant.pippen_status.clone()
            {
                st.hush_ui.pippen_status = Some(known);
            }
            st.hush_ui.pippen_loading =
                st.hush_ui.pippen_status.is_none() && !st.hush_ui.pippen_off;
            st.send_command(BackendCommand::LoadPippenStatus);
        } else {
            st.hush_ui.pippen_loading = false;
        }
    } else {
        st.hush_ui.loading = false;
        st.hush_ui.pippen_loading = false;
    }
    if is_owner(st) {
        st.dispatch(AppAction::LoadExtensions);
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
                progress_bar(
                    format!(
                        "{model_name} setup: {}%, {} of {} MB",
                        p.percent, p.done_mb, p.total_mb
                    ),
                    p.percent as f32 / 100.0,
                    12.0,
                    pp_design::ProgressTone::Accent,
                    k,
                )
                .key(format!("{key_prefix}-progress-bar")),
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuardKind {
    Loading,
    Off,
    PiOff,
    Missing,
    Installing,
    Ready,
    Failed,
    Unavailable,
}

fn guard_model_state(guard: &GuardStatus) -> Option<&str> {
    guard.model.as_ref().and_then(|v| {
        v.get("state")
            .and_then(|x| x.as_str())
            .or_else(|| v.as_str())
    })
}

fn guard_model_detail(guard: &GuardStatus) -> Option<&str> {
    guard
        .model
        .as_ref()
        .and_then(|v| v.get("detail").and_then(|x| x.as_str()))
}

fn guard_module_enabled(s: &DesktopState) -> bool {
    s.app
        .extensions
        .as_ref()
        .and_then(|ext| {
            ext.modules
                .iter()
                .find(|m| m.file == "guard.ts")
                .map(|m| m.enabled)
        })
        .unwrap_or(s.app.guard.enabled)
}

fn guard_has_signal(s: &DesktopState) -> bool {
    let g = &s.app.guard;
    s.app.extensions.is_some()
        || g.available
        || g.enabled
        || g.ready
        || g.detail.is_some()
        || g.model.is_some()
        || g.mode.is_some()
}

fn guard_base(guard: &GuardStatus) -> &str {
    match guard_model_state(guard) {
        Some(ms) if ms.eq_ignore_ascii_case("downloading") => "downloading",
        Some(ms) if ms.eq_ignore_ascii_case("ready") || ms.eq_ignore_ascii_case("installed") => {
            "ready"
        }
        Some(ms) if ms.eq_ignore_ascii_case("missing") => "missing",
        Some(ms) if ms.eq_ignore_ascii_case("failed") || ms.eq_ignore_ascii_case("error") => {
            "failed"
        }
        Some(_) => "unavailable",
        None if guard.available => "ready",
        None => "unavailable",
    }
}

fn guard_kind(s: &DesktopState) -> GuardKind {
    if !guard_has_signal(s) {
        return GuardKind::Loading;
    }
    let guard = &s.app.guard;
    match guard_base(guard) {
        "downloading" => GuardKind::Installing,
        "missing" => GuardKind::Missing,
        "failed" => GuardKind::Failed,
        "unavailable" => GuardKind::Unavailable,
        "ready" => {
            if !guard_module_enabled(s) {
                GuardKind::Off
            } else if !guard.enabled {
                GuardKind::PiOff
            } else if !guard.available {
                GuardKind::Failed
            } else {
                GuardKind::Ready
            }
        }
        _ => GuardKind::Unavailable,
    }
}

fn guard_is_set_up(s: &DesktopState) -> bool {
    match guard_model_state(&s.app.guard) {
        Some(ms) => ms.eq_ignore_ascii_case("ready"),
        None => s.app.guard.available,
    }
}

fn guard_state_chip(
    kind: GuardKind,
    t: &PocketTokens,
) -> (&'static str, Color, Color, &'static Icon) {
    match kind {
        GuardKind::Loading => ("Checking", t.muted, t.well, &icons::CHECK),
        GuardKind::Off => ("Off", t.muted, t.well, &icons::CHECK),
        GuardKind::PiOff => ("Off in Pi", t.warn, t.warn_soft, &icons::ALERT),
        GuardKind::Missing => ("Not set up", t.muted, t.well, &icons::CHECK),
        GuardKind::Installing => ("Setting up", t.brand, t.brand_soft, &icons::CHECK),
        GuardKind::Ready => ("Ready", t.ok, t.ok_soft, &icons::CHECK),
        GuardKind::Failed => ("Failed", t.err, t.err_soft, &icons::ALERT),
        GuardKind::Unavailable => ("Unavailable", t.muted, t.well, &icons::ALERT),
    }
}

fn render_lancet_status_body(
    s: &DesktopState,
    kind: GuardKind,
    base: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Vec<El> {
    let guard = &s.app.guard;
    let ready_base = base == "ready";
    let model_detail = guard_model_detail(guard).unwrap_or("").trim().to_string();
    let guard_detail = guard.detail.as_deref().unwrap_or("").trim().to_string();
    let module_on = guard_module_enabled(s);
    let owner = is_owner(s);
    let mut out = Vec::new();

    let facts = [
        ("Version", "—".to_string()),
        (
            if ready_base { "On disk" } else { "Size" },
            LANCET_SIZE.to_string(),
        ),
        ("Model", "LANCET Nano".to_string()),
    ];
    out.push(facts_row("guard-facts", &facts, k, t));

    match kind {
        GuardKind::Loading => {
            out.push(
                text("Checking Lancet Guard…")
                    .key("guard-checking")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
        GuardKind::Installing => {
            out.push(render_progress_box(
                "guard",
                "Lancet Guard",
                "downloading",
                &model_detail,
                CAN_CLOSE,
                k,
                t,
            ));
        }
        GuardKind::Failed => {
            let detail = if ready_base {
                guard_detail.as_str()
            } else {
                model_detail.as_str()
            };
            if !detail.is_empty() {
                out.push(error_box("guard-failure", &failure_text(detail), k, t));
            }
        }
        GuardKind::Off => {
            out.push(
                col().key("guard-off-note").w_full().min_w(0.0).child(
                    text(LANCET_MODULE_OFF_NOTE)
                        .font(k.ty.small)
                        .color(t.warn)
                        .flow(),
                ),
            );
        }
        GuardKind::PiOff => {
            out.push(
                col()
                    .key("guard-pi-off-note")
                    .w_full()
                    .min_w(0.0)
                    .child(text(LANCET_PI_OFF).font(k.ty.small).color(t.warn).flow()),
            );
        }
        GuardKind::Missing | GuardKind::Unavailable => {
            let detail = if model_detail.is_empty() {
                guard_detail.as_str()
            } else {
                model_detail.as_str()
            };
            if !detail.is_empty() {
                out.push(
                    col().key("guard-note").w_full().min_w(0.0).child(
                        text(failure_text(detail))
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
                );
            }
        }
        GuardKind::Ready => {}
    }

    if owner {
        let show_setup = kind == GuardKind::Missing || base == "failed";
        if show_setup || ready_base {
            let mut actions = row()
                .key("guard-actions")
                .w_full()
                .min_w(0.0)
                .pt(2.0)
                .gap(10.0)
                .items_center()
                .flex_wrap();
            if show_setup {
                let (vis, acc) = if base == "failed" {
                    ("Retry", "Retry Lancet Guard")
                } else {
                    ("Set up", "Set up Lancet Guard")
                };
                actions = actions.child(action_button_named(
                    "guard-setup",
                    vis,
                    acc,
                    ButtonTone::Primary,
                    false,
                    k,
                    t,
                    |st| {
                        st.hush_ui.guard_confirm_off = false;
                        st.dispatch(AppAction::InstallGuardModel);
                    },
                ));
            }
            if ready_base {
                actions = actions.child(action_button_named(
                    "guard-manage",
                    "Manage in Extensions →",
                    "Manage in Extensions →",
                    ButtonTone::Secondary,
                    false,
                    k,
                    t,
                    |st| {
                        st.hush_ui.guard_confirm_off = false;
                        st.app.active_modal = Some(ActiveModal::Extensions);
                        st.ext_tab = 0;
                        st.app.selected_extension_file = Some("guard.ts".to_string());
                        st.dispatch(AppAction::LoadExtensions);
                    },
                ));
                let toggle_text = if module_on { "Guard on" } else { "Guard off" };
                let toggle_body = row()
                    .key("guard-toggle")
                    .min_h(38.0)
                    .px(16.0)
                    .py(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(if module_on {
                        t.brand_soft
                    } else {
                        t.card_raised
                    })
                    .border(
                        1.0,
                        if module_on {
                            t.brand.alpha(0.5)
                        } else {
                            t.hair_strong
                        },
                    )
                    .hover_fill(if module_on { t.brand_soft } else { k.c.hover })
                    .press_fill(k.c.pressed)
                    .child(text(toggle_text).font(k.ty.ui_medium).color(if module_on {
                        t.brand
                    } else {
                        t.text
                    }));
                actions = actions.child(sheet_toggle(
                    toggle_body,
                    format!("{toggle_text} · Lancet Guard"),
                    None,
                    module_on,
                    k,
                    move |st| {
                        if module_on {
                            st.hush_ui.guard_confirm_off = true;
                        } else {
                            st.hush_ui.guard_confirm_off = false;
                            st.dispatch(AppAction::SetExtensionEnabled {
                                file: "guard.ts".to_string(),
                                enabled: true,
                            });
                        }
                    },
                ));
            }
            out.push(actions);
        }

        if s.hush_ui.guard_confirm_off && module_on && ready_base {
            out.push(
                col()
                    .key("guard-off-confirm")
                    .w_full()
                    .min_w(0.0)
                    .padding(16.0)
                    .gap(12.0)
                    .radius(t.r_card)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.55))
                    .child(
                        text("Turn off Lancet Guard?")
                            .font(k.ty.ui_medium)
                            .color(t.warn),
                    )
                    .child(text(LANCET_OFF_TEXT).font(k.ty.ui).color(t.text).flow())
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(10.0)
                            .items_center()
                            .justify_end()
                            .flex_wrap()
                            .child(action_button_named(
                                "guard-off-cancel",
                                "Keep it",
                                "Keep it on · Lancet Guard",
                                ButtonTone::Secondary,
                                false,
                                k,
                                t,
                                |st| {
                                    st.hush_ui.guard_confirm_off = false;
                                },
                            ))
                            .child(action_button_named(
                                "guard-off-confirm-yes",
                                "Turn off",
                                "Turn off Lancet Guard",
                                ButtonTone::Danger,
                                false,
                                k,
                                t,
                                |st| {
                                    if !is_owner(st)
                                        || !std::mem::take(&mut st.hush_ui.guard_confirm_off)
                                        || !guard_module_enabled(st)
                                    {
                                        return;
                                    }
                                    st.dispatch(AppAction::SetExtensionEnabled {
                                        file: "guard.ts".to_string(),
                                        enabled: false,
                                    });
                                },
                            )),
                    ),
            );
        }
    } else if matches!(kind, GuardKind::Missing | GuardKind::Failed) {
        out.push(
            text(ASK_OWNER_GUARD)
                .key("guard-ask")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    out
}

fn render_lancet_card(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let kind = guard_kind(s);
    let base = guard_base(&s.app.guard);
    let chip = guard_state_chip(kind, t);
    let children = render_lancet_status_body(s, kind, base, k, t);
    model_card(
        "lancet-card",
        &icons::SHIELD,
        "Lancet Guard",
        None,
        chip,
        LANCET_ABOUT,
        children,
        k,
        t,
    )
}

fn pippen_state_chip(status: &LocalModelStatus, t: &PocketTokens) -> (&'static str, Color, Color) {
    let ready = status.state == "ready";
    if ready && status.update_available {
        ("Update", t.warn, t.warn_soft)
    } else {
        match status.state.as_str() {
            "ready" => ("Ready", t.ok, t.ok_soft),
            "installing" => ("Setting up", t.brand, t.brand_soft),
            "failed" => ("Failed", t.err, t.err_soft),
            "unavailable" => ("Unavailable", t.muted, t.well),
            _ => ("Not set up", t.muted, t.well),
        }
    }
}

fn render_pippen_status_body(
    s: &DesktopState,
    status: &LocalModelStatus,
    k: &Kit,
    t: &PocketTokens,
) -> Vec<El> {
    let owner = is_owner(s);
    let state = status.state.as_str();
    let installing = state == "installing";
    let unavailable = state == "unavailable";
    let ready = state == "ready";
    let failed = state == "failed";
    let update_available = ready && status.update_available;
    let run_working = s
        .hush_ui
        .assistant_setup
        .as_ref()
        .is_some_and(|r| r.active && r.spoken);
    let working = s.hush_ui.pippen_busy || installing || run_working;

    let mut out = Vec::new();

    let size_mb = if status.size_mb > 0 {
        status.size_mb
    } else {
        PIPPEN_SIZE_FALLBACK_MB
    };
    let version = status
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
    let facts = [
        ("Version", version),
        (size_label, size),
        ("Licence", "CC-BY-4.0".to_string()),
    ];
    out.push(facts_row("pippen-facts", &facts, k, t));

    if installing {
        out.push(render_progress_box(
            "pippen",
            "Pippen voice",
            state,
            &status.detail,
            if owner { CAN_CLOSE } else { OWNER_SETTING_UP },
            k,
            t,
        ));
    } else if failed && !status.detail.trim().is_empty() {
        out.push(error_box(
            "pippen-failure",
            &failure_text(&status.detail),
            k,
            t,
        ));
    } else if (unavailable || state == "missing") && !status.detail.trim().is_empty() {
        out.push(
            col().key("pippen-note").w_full().min_w(0.0).child(
                text(status.detail.trim())
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        );
    }

    if let Some(update_error) = status
        .update_error
        .as_deref()
        .filter(|e| !e.trim().is_empty())
    {
        out.push(error_box(
            "pippen-update-error",
            &format!("Update failed: {}", failure_text(update_error)),
            k,
            t,
        ));
    }

    if let Some(err) = s.hush_ui.pippen_error.as_deref() {
        out.push(error_box("pippen-action-error", err, k, t));
    }

    if !owner {
        if ready && !status.detail.trim().is_empty() {
            out.push(
                text(status.detail.trim())
                    .key("pippen-status-detail")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
        out.push(
            col()
                .key("pippen-read-only")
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
                            "Only the owner can set up, update, or remove Pippen voice."
                        } else {
                            "Ask the owner to set this up."
                        }
                    } else {
                        "Only people who can send messages use it."
                    })
                    .font(k.ty.ui)
                    .color(t.muted)
                    .flow(),
                ),
        );
        out.push(
            text(PIPPEN_CREDIT)
                .key("pippen-credit")
                .font(k.ty.small)
                .color(t.faint)
                .flow(),
        );
        return out;
    }

    let show_setup = matches!(state, "missing" | "failed") && !unavailable && !installing;
    let show_update = update_available && !installing;
    let show_remove = (ready || update_available) && !installing;
    let mut actions = row()
        .key("pippen-actions")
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
            ("Retry", "Retry Pippen voice")
        } else {
            ("Set up", "Set up Pippen voice")
        };
        actions = actions.child(action_button_named(
            "pippen-setup",
            vis,
            acc,
            ButtonTone::Primary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.pippen_busy = true;
                st.hush_ui.pippen_error = None;
                st.hush_ui.pippen_confirm_remove = false;
                st.send_command(BackendCommand::PippenSetup);
            },
        ));
    }

    if show_update {
        has_actions = true;
        let latest = status.latest_version.trim();
        let (vis, acc) = if latest.is_empty() {
            ("Update".to_string(), "Update Pippen voice".to_string())
        } else {
            let v = format!("Update to v{latest}");
            (v.clone(), format!("{v} (Pippen voice)"))
        };
        actions = actions.child(action_button_named(
            "pippen-update",
            &vis,
            &acc,
            ButtonTone::Primary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.pippen_busy = true;
                st.hush_ui.pippen_error = None;
                st.hush_ui.pippen_confirm_remove = false;
                st.send_command(BackendCommand::PippenSetup);
            },
        ));
    }

    if show_remove {
        has_actions = true;
        actions = actions.child(action_button_named(
            "pippen-remove",
            "Remove",
            "Remove Pippen voice",
            ButtonTone::Secondary,
            working,
            k,
            t,
            |st| {
                st.hush_ui.pippen_confirm_remove = true;
            },
        ));
    }

    if has_actions {
        out.push(actions);
    }

    if s.hush_ui.pippen_confirm_remove {
        let text_body = format!(
            "Its files are deleted from this server. Setting it up again downloads about {size_mb} MB."
        );
        out.push(
            col()
                .key("pippen-remove-confirm")
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .gap(12.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .child(
                    text("Remove Pippen voice's model?")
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
                            "pippen-remove-cancel",
                            "Cancel",
                            "Cancel removing Pippen voice",
                            ButtonTone::Secondary,
                            false,
                            k,
                            t,
                            |st| {
                                st.hush_ui.pippen_confirm_remove = false;
                            },
                        ))
                        .child(action_button_named(
                            "pippen-remove-confirm-yes",
                            "Remove",
                            "Remove Pippen voice's model",
                            ButtonTone::Danger,
                            false,
                            k,
                            t,
                            |st| {
                                st.hush_ui.pippen_confirm_remove = false;
                                st.hush_ui.pippen_busy = true;
                                st.hush_ui.pippen_error = None;
                                st.send_command(BackendCommand::PippenRemove);
                            },
                        )),
                ),
        );
    }

    out.push(
        text(PIPPEN_CREDIT)
            .key("pippen-credit")
            .font(k.ty.small)
            .color(t.faint)
            .flow(),
    );

    out
}

fn render_pippen_card(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let status = s
        .hush_ui
        .pippen_status
        .as_ref()
        .or(s.assistant.pippen_status.as_ref());
    let waiting_in_run = s
        .hush_ui
        .assistant_setup
        .as_ref()
        .is_some_and(|r| r.active && r.spoken && r.stage == "hush");

    let chip = if waiting_in_run {
        ("Waiting", t.muted, t.well, &icons::CHECK)
    } else {
        match status {
            Some(st) => {
                let (word, fg, bg) = pippen_state_chip(st, t);
                let icon = if st.state == "failed" {
                    &icons::ALERT
                } else {
                    &icons::CHECK
                };
                (word, fg, bg, icon)
            }
            None if !can_view_status(s) => ("Unavailable", t.muted, t.well, &icons::ALERT),
            None if s.hush_ui.pippen_off => ("Off", t.muted, t.well, &icons::CHECK),
            None if s.hush_ui.pippen_loading => ("Checking", t.muted, t.well, &icons::CHECK),
            None => ("Not set up", t.muted, t.well, &icons::CHECK),
        }
    };

    let children = match status {
        Some(st) => render_pippen_status_body(s, st, k, t),
        None => {
            let mut out = Vec::new();
            let facts = [
                ("Version", "—".to_string()),
                ("Size", format!("≈{PIPPEN_SIZE_FALLBACK_MB} MB")),
                ("Licence", "CC-BY-4.0".to_string()),
            ];
            out.push(facts_row("pippen-facts", &facts, k, t));
            if let Some(err) = s.hush_ui.pippen_error.as_deref() {
                out.push(error_box("pippen-load-error", err, k, t));
            } else if waiting_in_run {
                out.push(
                    text("Starts when Hush is set up.")
                        .key("pippen-waiting-note")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            } else if s.hush_ui.pippen_loading && can_view_status(s) {
                out.push(
                    text("Checking Pippen voice…")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            } else if !can_view_status(s) {
                out.push(
                    text("Only people who can send messages use it.")
                        .key("pippen-read-only")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            } else if is_owner(s) {
                out.push(
                    text(format!(
                        "Downloads ~{PIPPEN_SIZE_FALLBACK_MB} MB and enables the extension."
                    ))
                    .key("pippen-off-note")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
                );
                out.push(
                    row()
                        .key("pippen-actions")
                        .w_full()
                        .min_w(0.0)
                        .pt(2.0)
                        .gap(10.0)
                        .items_center()
                        .flex_wrap()
                        .child(action_button_named(
                            "pippen-setup",
                            "Set up",
                            "Set up Pippen voice",
                            ButtonTone::Primary,
                            s.hush_ui.pippen_busy || waiting_in_run,
                            k,
                            t,
                            |st| {
                                st.hush_ui.pippen_busy = true;
                                st.hush_ui.pippen_error = None;
                                st.send_command(BackendCommand::PippenSetup);
                            },
                        )),
                );
            } else {
                out.push(
                    text("Ask the owner to set this up.")
                        .key("pippen-read-only")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            }
            out.push(
                text(PIPPEN_CREDIT)
                    .key("pippen-credit")
                    .font(k.ty.small)
                    .color(t.faint)
                    .flow(),
            );
            out
        }
    };

    model_card(
        "pippen-card",
        &SPEAKER_ICON,
        "Pippen voice",
        None,
        chip,
        PIPPEN_ABOUT,
        children,
        k,
        t,
    )
}

fn render_spoken_replies_row(s: &DesktopState, voice_ready: bool, k: &Kit, t: &PocketTokens) -> El {
    let on = voice_ready && s.app.assistant_speak;
    let disabled = !voice_ready || !s.app.assistant_mode;
    let desc = if voice_ready {
        "PiP reads answers aloud · this device"
    } else {
        NEEDS_VOICE
    };

    let pill_label = if on { "On" } else { "Off" };
    let toggle_body = row()
        .key("models-spoken-replies-toggle")
        .min_h(34.0)
        .px(14.0)
        .py(6.0)
        .items_center()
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
            text(pill_label)
                .font(k.ty.ui_medium)
                .color(if on { t.brand } else { t.text }),
        );
    let control = if disabled {
        sheet_button(toggle_body, "Spoken replies", true, k, |_| {})
    } else {
        sheet_toggle(toggle_body, "Spoken replies", None, on, k, |st| {
            st.app.assistant_speak = !st.app.assistant_speak;
            st.save_prefs();
        })
    };

    row()
        .key("models-spoken-replies-row")
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Spoken replies").font(k.ty.ui_medium).color(t.text))
                .child(text(desc).font(k.ty.small).color(t.muted).flow()),
        )
        .child(control)
}

fn render_assistant_hero(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let owner = is_owner(s);
    let pip = pip_available(s);
    let hush = s.hush_ui.status.as_ref();
    let voice = s
        .hush_ui
        .pippen_status
        .as_ref()
        .or(s.assistant.pippen_status.as_ref());
    let hush_ready = hush.is_some_and(|h| h.model.state == "ready");
    let voice_ready = voice.is_some_and(|v| v.state == "ready");
    let run = s.hush_ui.assistant_setup.as_ref();
    let run_active = run.is_some_and(|r| r.active);
    let working = run_active
        || hush.is_some_and(|h| h.model.state == "installing")
        || voice.is_some_and(|v| v.state == "installing");
    let failed_at = if run_active {
        None
    } else {
        run.and_then(|r| r.failed_at).filter(|&step| match step {
            "hush" => !hush_ready,
            "pippen" => !voice_ready,
            _ => false,
        })
    };

    let (title, summary): (String, String) = if !can_view_status(s) {
        (
            "Dictation is not for viewers".to_string(),
            VIEW_ONLY.to_string(),
        )
    } else if working {
        let step_text = if hush.is_some_and(|h| h.model.state == "installing") {
            "Setting up Hush…"
        } else if voice.is_some_and(|v| v.state == "installing") {
            "Setting up Pippen voice…"
        } else {
            "Getting assistant ready…"
        };
        (
            "Getting ready".to_string(),
            format!(
                "{step_text} {}",
                if owner { CAN_CLOSE } else { OWNER_SETTING_UP }
            ),
        )
    } else if let Some(step) = failed_at {
        let title = if step == "hush" {
            "Dictation did not set up"
        } else {
            "Spoken replies did not set up"
        };
        let detail = run
            .and_then(|r| r.error.as_deref())
            .filter(|e| !e.trim().is_empty())
            .unwrap_or("Check the model card below and try again.");
        (title.to_string(), detail.to_string())
    } else if hush_ready {
        let title = if pip && (voice_ready || owner) {
            "Ready to talk"
        } else {
            "Dictation is ready"
        };
        let summary = if !pip {
            if owner { NO_PIP } else { NOT_YOURS }.to_string()
        } else if voice_ready {
            "Dictation and spoken replies run locally.".to_string()
        } else if owner {
            "Dictation runs locally. Spoken replies not set up.".to_string()
        } else {
            ASK_VOICE.to_string()
        };
        (title.to_string(), summary)
    } else if owner {
        (
            "Talk to PiP, on this server".to_string(),
            ASSISTANT_ABOUT.to_string(),
        )
    } else {
        ("Dictation is not set up".to_string(), ASK_OWNER.to_string())
    };

    let mic_badge = el()
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .fill(if hush_ready { t.brand_soft } else { t.well })
        .border(
            1.0,
            if hush_ready {
                t.brand.alpha(0.35)
            } else {
                t.hair
            },
        )
        .child(
            icons::svg(&HUSH_ICON, 14.0, if hush_ready { t.brand } else { t.muted }).a11y_hidden(),
        );
    let speaker_badge = el()
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .fill(if voice_ready { t.brand_soft } else { t.well })
        .border(
            1.0,
            if voice_ready {
                t.brand.alpha(0.35)
            } else {
                t.hair
            },
        )
        .child(
            icons::svg(
                &SPEAKER_ICON,
                14.0,
                if voice_ready { t.brand } else { t.muted },
            )
            .a11y_hidden(),
        );

    let mut hero = col()
        .key("models-assistant-hero")
        .role("group")
        .label("Assistant")
        .w_full()
        .min_w(0.0)
        .padding(20.0)
        .gap(14.0)
        .radius(t.r_card)
        .fill(t.card_raised)
        .border(
            1.0,
            if failed_at.is_some() {
                t.err.alpha(0.45)
            } else {
                t.hair_strong
            },
        )
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .flex_wrap()
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(mic_badge)
                        .child(speaker_badge),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text("Assistant").font(k.ty.small_medium).color(t.brand))
                        .child(text(title).font(k.ty.body_medium).color(t.text).flow()),
                ),
        )
        .child(text(summary).font(k.ty.ui).color(t.muted).flow());

    if owner && !working && can_view_status(s) {
        if let Some(step) = failed_at {
            let spoken = run.map_or(step != "hush", |r| r.spoken);
            hero = hero.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .items_center()
                    .flex_wrap()
                    .child(action_button_named(
                        "models-assistant-retry",
                        "Try again",
                        "Try setting up Assistant again",
                        ButtonTone::Primary,
                        false,
                        k,
                        t,
                        move |st| st.start_assistant_setup(spoken),
                    )),
            );
        } else if !hush_ready {
            let include_spoken = s.hush_ui.include_spoken_replies || voice_ready;
            let mut setup_row = row()
                .key("models-assistant-setup-controls")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .flex_wrap()
                .child(action_button_named(
                    "models-get-assistant-ready",
                    "Get assistant ready",
                    "Get assistant ready",
                    ButtonTone::Primary,
                    false,
                    k,
                    t,
                    move |st| st.start_assistant_setup(include_spoken),
                ));
            if !voice_ready {
                let inc = s.hush_ui.include_spoken_replies;
                let inc_body = row()
                    .key("models-include-spoken")
                    .min_h(36.0)
                    .px(12.0)
                    .py(6.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(if inc { t.brand_soft } else { t.card })
                    .border(
                        1.0,
                        if inc {
                            t.brand.alpha(0.45)
                        } else {
                            t.hair_strong
                        },
                    )
                    .hover_fill(if inc { t.brand_soft } else { k.c.hover })
                    .child(
                        text(if inc {
                            "Include spoken replies (≈38 MB): On"
                        } else {
                            "Include spoken replies (≈38 MB): Off"
                        })
                        .font(k.ty.small_medium)
                        .color(if inc { t.brand } else { t.muted }),
                    );
                setup_row = setup_row.child(sheet_toggle(
                    inc_body,
                    "Include spoken replies (about 38 MB)",
                    None,
                    inc,
                    k,
                    |st| {
                        st.hush_ui.include_spoken_replies = !st.hush_ui.include_spoken_replies;
                    },
                ));
            }
            hero = hero.child(setup_row);
        } else if !voice_ready {
            hero = hero.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .items_center()
                    .flex_wrap()
                    .child(action_button_named(
                        "models-setup-spoken-replies",
                        "Set up spoken replies (≈38 MB)",
                        "Set up spoken replies",
                        ButtonTone::Secondary,
                        false,
                        k,
                        t,
                        |st| st.start_assistant_setup(true),
                    )),
            );
        }
    }

    if pip && hush_ready && can_view_status(s) && !working {
        hero = hero.child(render_spoken_replies_row(s, voice_ready, k, t));
    }

    if pip && can_view_status(s) {
        let platform = host_key_platform();
        let sc = s.resolved_assistant_shortcut(platform);
        let sc_label = shortcut_text(&sc, platform);
        let mut sc_actions = row().gap(8.0).items_center().flex_wrap();
        if hush_ready && !working && assistant_enabled(s) {
            sc_actions = sc_actions.child(action_button_named(
                "models-assistant-try",
                "Try it",
                "Try Assistant mode",
                ButtonTone::Secondary,
                false,
                k,
                t,
                |st| st.open_assistant(),
            ));
        }
        sc_actions = sc_actions.child(action_button_named(
            "models-assistant-shortcut-change",
            "Change",
            "Change Assistant shortcut",
            ButtonTone::Secondary,
            false,
            k,
            t,
            |st| {
                st.open_settings_section(SettingsSection::Assistant);
            },
        ));
        hero = hero.child(
            row()
                .key("models-assistant-shortcut")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .justify_between()
                .flex_wrap()
                .child(
                    text(format!("Hold {sc_label} to talk"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                )
                .child(sc_actions),
        );
    }

    hero
}

/// Renders the unified Pocket Models modal card (`ActiveModal::Hush`).
pub fn render_hush_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let hush_status = s.hush_ui.status.as_ref();
    let pippen_status = s
        .hush_ui
        .pippen_status
        .as_ref()
        .or(s.assistant.pippen_status.as_ref());
    let pulse_status = s.hush_ui.pulse_status.as_ref().or(s
        .app
        .server_meta
        .local_classifier
        .as_ref());

    let subtitle = if is_owner(s) {
        if hush_status.is_some()
            || pippen_status.is_some()
            || pulse_status.is_some()
            || guard_has_signal(s)
        {
            let ready_count = usize::from(hush_status.is_some_and(|h| h.model.state == "ready"))
                + usize::from(pippen_status.is_some_and(|p| p.state == "ready"))
                + usize::from(pulse_status.is_some_and(|p| p.state == "ready"))
                + usize::from(guard_is_set_up(s));
            format!("{ready_count} of 4 set up · on this server")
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
                    if server_feature_available(st, ServerFeature::VoiceReadAloud) {
                        st.hush_ui.pippen_loading = true;
                        st.hush_ui.pippen_error = None;
                        st.send_command(BackendCommand::LoadPippenStatus);
                    }
                }
                if is_owner(st) {
                    st.hush_ui.guard_confirm_off = false;
                    st.hush_ui.pulse_loading = true;
                    st.hush_ui.pulse_error = None;
                    st.dispatch(AppAction::LoadExtensions);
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

    let mut body = col()
        .key("hush-body")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(24.0)
        .gap(20.0)
        .child(render_assistant_hero(s, k, &t))
        .child(render_hush_card(s, k, &t));
    if server_feature_available(s, ServerFeature::VoiceReadAloud) {
        body = body.child(render_pippen_card(s, k, &t));
    }
    body = body
        .child(render_pulse_card(s, k, &t))
        .child(render_lancet_card(s, k, &t));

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

    #[test]
    fn pippen_voice_card_states_non_owner_safety_and_assistant_hero() {
        let step = |rt: &mut Runtime<DesktopState>, clock: &mut f64| {
            for _ in 0..3 {
                *clock += 0.25;
                rt.frame(*clock);
            }
        };
        let has_key = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(key))
        };

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.server_meta.pip = true;
        st.app.server_meta.extensions =
            vec!["hush".into(), "pippen-voice".into(), "pulse-nano".into()];
        st.on_hush_status_loaded(status("missing", ""));
        st.on_pippen_status_loaded(LocalModelStatus {
            state: "missing".into(),
            detail: String::new(),
            model: "supertonic-2".into(),
            size_mb: 38,
            version: None,
            latest_version: "1.0.0".into(),
            update_available: false,
            update_error: None,
        });
        st.app.active_modal = Some(ActiveModal::Hush);

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        step(&mut rt, &mut clock);

        assert_no_horizontal_overflow(&rt, "hush-modal-card", "Pippen missing owner");
        assert!(has_key(&rt, "models-assistant-hero"));
        assert!(has_key(&rt, "models-get-assistant-ready"));
        assert!(has_key(&rt, "pippen-card"));
        assert!(has_key(&rt, "pippen-setup"));

        // Clicking "Get assistant ready" kicks off Hush setup first (step 1 of 2).
        while rx.try_recv().is_ok() {}
        click_key(&mut rt, "models-get-assistant-ready", &mut clock);
        let cmds: Vec<BackendCommand> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::HushSetup)),
            "Get assistant ready must start Hush setup first: {cmds:?}"
        );

        // Once Hush becomes ready, multi-step setup advances to Pippen voice!
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::HushStatusLoaded(Box::new(status(
                "ready", "",
            ))));
        });
        step(&mut rt, &mut clock);
        let cmds: Vec<BackendCommand> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::PippenSetup)),
            "Hush ready during Get assistant ready must advance to PippenSetup: {cmds:?}"
        );

        // Pippen installing progress shows explicit X of Y MB + % bar.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::PippenStatusLoaded(Box::new(
                LocalModelStatus {
                    state: "installing".into(),
                    detail: "Downloading the voice: 18 of 38 MB…".into(),
                    model: "supertonic-2".into(),
                    size_mb: 38,
                    version: None,
                    latest_version: "1.0.0".into(),
                    update_available: false,
                    update_error: None,
                },
            )));
        });
        step(&mut rt, &mut clock);
        assert!(has_text(&rt, "18 of 38 MB"));
        assert!(has_text(&rt, "47%"));
        assert_no_horizontal_overflow(&rt, "hush-modal-card", "Pippen installing");

        // Pippen becomes ready -> finishes multi-step setup and enables spoken replies!
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::PippenStatusLoaded(Box::new(
                LocalModelStatus {
                    state: "ready".into(),
                    detail: String::new(),
                    model: "supertonic-2".into(),
                    size_mb: 38,
                    version: Some("1.0.0".into()),
                    latest_version: "1.0.0".into(),
                    update_available: false,
                    update_error: None,
                },
            )));
        });
        step(&mut rt, &mut clock);
        assert!(
            rt.state.app.assistant_speak,
            "Completing Get assistant ready with spoken replies must enable assistant_speak"
        );
        assert!(has_key(&rt, "models-assistant-try"));
        assert!(has_key(&rt, "pippen-remove"));

        // Arm & confirm Remove sends BackendCommand::PippenRemove.
        while rx.try_recv().is_ok() {}
        click_key(&mut rt, "pippen-remove", &mut clock);
        assert!(has_key(&rt, "pippen-remove-confirm-yes"));
        click_key(&mut rt, "pippen-remove-confirm-yes", &mut clock);
        let cmds: Vec<BackendCommand> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::PippenRemove)),
            "Confirming Pippen remove must emit PippenRemove: {cmds:?}"
        );

        // Non-owner steerer sees read-only Pippen card (no setup/remove buttons).
        rt.update(|s, _| {
            s.app.user.role = "steerer".into();
        });
        step(&mut rt, &mut clock);
        assert!(has_key(&rt, "pippen-card"));
        assert!(!has_key(&rt, "pippen-remove"));
        assert!(!has_key(&rt, "pippen-setup"));

        // Viewer sees only read-only notices and no setup/remove/refresh actions.
        rt.update(|s, _| {
            s.app.user.role = "viewer".into();
        });
        step(&mut rt, &mut clock);
        assert!(has_key(&rt, "pippen-read-only"));
        assert!(!has_key(&rt, "pippen-setup"));
        assert!(!has_key(&rt, "pippen-remove"));
        assert!(!has_key(&rt, "hush-refresh"));
    }
    fn guard_status(
        enabled: bool,
        available: bool,
        model: Option<serde_json::Value>,
        detail: &str,
    ) -> GuardStatus {
        GuardStatus {
            enabled,
            available,
            ready: available,
            detail: (!detail.is_empty()).then(|| detail.to_string()),
            mode: None,
            model,
            ..GuardStatus::default()
        }
    }

    fn extensions_with_guard(enabled: bool) -> ExtensionsResponse {
        ExtensionsResponse {
            modules: vec![ExtensionModuleRow {
                file: "guard.ts".into(),
                title: "Lancet Guard".into(),
                source: "built-in".into(),
                path: None,
                summary: String::new(),
                enabled,
                required: false,
                pip: None,
                extensions: Vec::new(),
                web: None,
                error: None,
            }],
            guard: Default::default(),
            drop_ins: None,
        }
    }

    fn set_guard(
        rt: &mut Runtime<DesktopState>,
        clock: &mut f64,
        guard: GuardStatus,
        module_on: bool,
    ) {
        rt.update(|s, _| {
            s.app.guard = guard;
            s.app.extensions = Some(extensions_with_guard(module_on));
        });
        settle(rt, clock);
    }

    #[test]
    fn p166_guard_card_states_setup_manage_and_off_confirmation() {
        let (mut st, mut rx) = hush_state("owner", Some(ready_status()));
        st.app.guard = guard_status(
            true,
            true,
            Some(serde_json::json!({ "state": "ready" })),
            "",
        );
        st.app.extensions = Some(extensions_with_guard(true));
        let mut rt = run(st);
        let mut clock = 1.0;

        assert!(has_text(&rt, "Lancet Guard"));
        assert!(has_text(&rt, "LANCET Nano"));
        assert!(has_text(&rt, "≈113 MB"));
        assert!(has_text(&rt, "Checks risky tool calls before they run."));
        assert!(has_text(&rt, "2 of 4 set up · on this server"));
        assert!(has_text(&rt, "Guard on"));
        assert_button_props(&rt, "guard-manage", "Manage in Extensions");
        assert_button_props(&rt, "guard-toggle", "Guard on · Lancet Guard");

        // Manage opens the Extensions modal on guard.ts and reloads the module list.
        click_key(&mut rt, "guard-manage", &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Extensions));
        assert_eq!(rt.state.ext_tab, 0);
        assert_eq!(
            rt.state.app.selected_extension_file.as_deref(),
            Some("guard.ts")
        );
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::App(AppAction::LoadExtensions)
        )));
        rt.update(|s, _| s.app.active_modal = Some(ActiveModal::Hush));
        settle(&mut rt, &mut clock);

        // Turning off asks first; Keep it cancels without a command.
        click_key(&mut rt, "guard-toggle", &mut clock);
        assert!(has_text(&rt, "Turn off Lancet Guard?"));
        assert!(has_text(&rt, LANCET_OFF_TEXT));
        assert_button_props(&rt, "guard-off-cancel", "Keep it on · Lancet Guard");
        assert_button_props(&rt, "guard-off-confirm-yes", "Turn off");
        assert!(drain(&mut rx).is_empty());

        click_key(&mut rt, "guard-off-cancel", &mut clock);
        assert!(!has_text(&rt, "Turn off Lancet Guard?"));
        assert!(drain(&mut rx).is_empty());

        click_key(&mut rt, "guard-toggle", &mut clock);
        click_key(&mut rt, "guard-off-confirm-yes", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            has_command(&cmds, |c| matches!(
                c,
                BackendCommand::App(AppAction::SetExtensionEnabled { file, enabled })
                    if file == "guard.ts" && !*enabled
            )),
            "confirming off must disable guard.ts, got {cmds:?}"
        );
        assert!(!has_text(&rt, "Turn off Lancet Guard?"));

        // Module off while the model is ready: Off note and switch back on without confirm.
        set_guard(
            &mut rt,
            &mut clock,
            guard_status(
                true,
                true,
                Some(serde_json::json!({ "state": "ready" })),
                "",
            ),
            false,
        );
        assert!(has_text(&rt, "Off"));
        assert!(has_text(&rt, LANCET_MODULE_OFF_NOTE));
        assert!(has_text(&rt, "Guard off"));
        assert_button_props(&rt, "guard-manage", "Manage in Extensions");
        click_key(&mut rt, "guard-toggle", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            has_command(&cmds, |c| matches!(
                c,
                BackendCommand::App(AppAction::SetExtensionEnabled { file, enabled })
                    if file == "guard.ts" && *enabled
            )),
            "turning back on must enable guard.ts, got {cmds:?}"
        );
        assert!(!has_text(&rt, "Turn off Lancet Guard?"));

        // Missing model: Not set up with detail, Set up dispatches InstallGuardModel.
        set_guard(
            &mut rt,
            &mut clock,
            guard_status(
                false,
                true,
                Some(serde_json::json!({
                    "state": "missing",
                    "detail": "Installs specpi-lancet-guard and downloads the LANCET Nano model (~113 MB)."
                })),
                "",
            ),
            false,
        );
        assert!(has_text(&rt, "Not set up"));
        assert!(has_text(&rt, "Installs specpi-lancet-guard"));
        assert_button_props(&rt, "guard-setup", "Set up Lancet Guard");
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("guard-toggle"))
        );
        click_key(&mut rt, "guard-setup", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            has_command(&cmds, |c| matches!(
                c,
                BackendCommand::App(AppAction::InstallGuardModel)
            )),
            "Set up must post /api/guard/model, got {cmds:?}"
        );

        // Failed model download: error text and Retry.
        set_guard(
            &mut rt,
            &mut clock,
            guard_status(
                false,
                true,
                Some(serde_json::json!({
                    "state": "failed",
                    "detail": "Lancet Guard setup failed: network down"
                })),
                "",
            ),
            false,
        );
        assert!(has_text(&rt, "Lancet Guard setup failed: network down"));
        assert_button_props(&rt, "guard-setup", "Retry Lancet Guard");

        // Downloading model: progress bar with MB and percent.
        set_guard(
            &mut rt,
            &mut clock,
            guard_status(
                false,
                true,
                Some(serde_json::json!({
                    "state": "downloading",
                    "detail": "Downloading the model: 31 of 113 MB…"
                })),
                "",
            ),
            false,
        );
        assert!(has_text(&rt, "Setting up"));
        assert!(has_text(&rt, "31 of 113 MB"));
        assert!(has_text(&rt, "27%"));
        assert!(find_live(&rt, "guard-progress-bar").rect[3] >= 10.0);
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("guard-setup"))
        );

        // Ready model, guard.ts on, but Pi's own setting off: Off in Pi note, switch still shown.
        set_guard(
            &mut rt,
            &mut clock,
            guard_status(
                false,
                true,
                Some(serde_json::json!({ "state": "ready" })),
                "",
            ),
            true,
        );
        assert!(has_text(&rt, "Off in Pi"));
        assert!(has_text(&rt, LANCET_PI_OFF));
        assert_button_props(&rt, "guard-toggle", "Guard on · Lancet Guard");

        // Ready model and module on, but guard unavailable: Failed with detail, controls stay.
        set_guard(
            &mut rt,
            &mut clock,
            guard_status(
                true,
                false,
                Some(serde_json::json!({ "state": "ready" })),
                "Lancet Guard could not load its classifier.",
            ),
            true,
        );
        assert!(has_text(&rt, "Failed"));
        assert!(has_text(&rt, "Lancet Guard could not load its classifier."));
        assert_button_props(&rt, "guard-manage", "Manage in Extensions");
        assert_button_props(&rt, "guard-toggle", "Guard on · Lancet Guard");

        // Unavailable: explicit state with detail.
        set_guard(
            &mut rt,
            &mut clock,
            guard_status(
                false,
                false,
                Some(serde_json::json!({
                    "state": "unavailable",
                    "detail": "Lancet Guard is not supported on this platform."
                })),
                "",
            ),
            false,
        );
        assert!(has_text(&rt, "Unavailable"));
        assert!(has_text(&rt, "not supported on this platform"));
    }

    #[test]
    fn p166_guard_card_permissions_and_refresh() {
        // Non-owner with missing guard sees read-only facts and the ask line, no actions.
        let (mut st, mut rx) = hush_state("editor", Some(ready_status()));
        st.app.guard = guard_status(
            false,
            true,
            Some(serde_json::json!({ "state": "missing", "detail": "Not installed." })),
            "",
        );
        st.app.extensions = Some(extensions_with_guard(false));
        st.app.active_modal = None;
        open_pocket_models_sheet(&mut st);
        let cmds = drain(&mut rx);
        assert!(
            !has_command(&cmds, |c| matches!(
                c,
                BackendCommand::App(AppAction::LoadExtensions)
            )),
            "non-owner must not reload extensions"
        );
        let rt = run(st);
        assert!(has_text(&rt, "Lancet Guard"));
        assert!(has_text(&rt, ASK_OWNER_GUARD));
        for key in ["guard-setup", "guard-manage", "guard-toggle"] {
            assert!(
                rt.elements().iter().all(|e| e.key.as_deref() != Some(key)),
                "non-owner must not see {key}"
            );
        }

        // Non-owner with a ready guard gets no controls and no off confirmation.
        let (mut st, mut rx) = hush_state("viewer", Some(ready_status()));
        st.app.guard = guard_status(
            true,
            true,
            Some(serde_json::json!({ "state": "ready" })),
            "",
        );
        st.app.extensions = Some(extensions_with_guard(true));
        let mut rt = run(st);
        assert!(has_text(&rt, "Ready"));
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("guard-toggle"))
        );
        rt.update(|s, _| s.hush_ui.guard_confirm_off = true);
        rt.frame(1.0);
        assert!(
            !has_text(&rt, "Turn off Lancet Guard?"),
            "non-owner must never see the off confirmation"
        );
        assert!(drain(&mut rx).is_empty());

        // Owner open and Refresh dispatch LoadExtensions.
        let (mut st, mut rx) = hush_state("owner", Some(ready_status()));
        st.app.guard = guard_status(
            true,
            true,
            Some(serde_json::json!({ "state": "ready" })),
            "",
        );
        st.app.extensions = Some(extensions_with_guard(true));
        st.app.active_modal = None;
        open_pocket_models_sheet(&mut st);
        let cmds = drain(&mut rx);
        assert!(
            has_command(&cmds, |c| matches!(
                c,
                BackendCommand::App(AppAction::LoadExtensions)
            )),
            "owner opening Pocket Models must reload extensions for the guard card"
        );
        let mut rt = run(st);
        let mut clock = 1.0;
        rt.update(|s, _| s.hush_ui.guard_confirm_off = true);
        settle(&mut rt, &mut clock);
        click_key(&mut rt, "hush-refresh", &mut clock);
        let cmds = drain(&mut rx);
        assert!(has_command(&cmds, |c| matches!(
            c,
            BackendCommand::App(AppAction::LoadExtensions)
        )));
        assert!(!rt.state.hush_ui.guard_confirm_off);
    }

    #[test]
    fn p166_guard_card_no_overflow_800x600_and_a11y() {
        let cases: Vec<(&str, GuardStatus, bool)> = vec![
            (
                "missing",
                guard_status(
                    false,
                    true,
                    Some(serde_json::json!({
                        "state": "missing",
                        "detail": "Installs specpi-lancet-guard and downloads the LANCET Nano model (~113 MB)."
                    })),
                    "",
                ),
                false,
            ),
            (
                "ready",
                guard_status(
                    true,
                    true,
                    Some(serde_json::json!({ "state": "ready" })),
                    "",
                ),
                true,
            ),
            (
                "installing",
                guard_status(
                    false,
                    true,
                    Some(serde_json::json!({
                        "state": "downloading",
                        "detail": "Downloading the model: 31 of 113 MB…"
                    })),
                    "",
                ),
                false,
            ),
            (
                "failed",
                guard_status(
                    false,
                    true,
                    Some(serde_json::json!({
                        "state": "failed",
                        "detail": "Lancet Guard setup failed: network down"
                    })),
                    "",
                ),
                false,
            ),
            (
                "off",
                guard_status(
                    true,
                    true,
                    Some(serde_json::json!({ "state": "ready" })),
                    "",
                ),
                false,
            ),
            (
                "pi-off",
                guard_status(
                    false,
                    true,
                    Some(serde_json::json!({ "state": "ready" })),
                    "",
                ),
                true,
            ),
        ];

        for (label, guard, module_on) in cases {
            let (mut st, _rx) = hush_state("owner", Some(ready_status()));
            st.app.guard = guard;
            st.app.extensions = Some(extensions_with_guard(module_on));
            if label == "ready" || label == "pi-off" {
                st.hush_ui.guard_confirm_off = label == "pi-off";
            }
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (800.0, 600.0),
                Env::new(true, 1.0),
            );
            let mut clock = 0.0;
            settle(&mut rt, &mut clock);

            assert_no_horizontal_overflow(
                &rt,
                "hush-modal-card",
                &format!("Pocket Models guard card 800x600 ({label})"),
            );
            let bad: Vec<String> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    i.key.as_deref().is_some_and(|k| k.starts_with("guard-"))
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
                bad.is_empty(),
                "guard card a11y issues at 800x600 ({label}): {bad:#?}"
            );
        }
    }
}
