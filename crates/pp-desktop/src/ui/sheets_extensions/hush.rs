//! Native Hush dictation setup sheet (`ActiveModal::Hush`, P-151).
//!
//! Mirrors the Hush card in the web app's Pocket Models sheet: the model status, the tiers the
//! server sends (Lite Moonshine, Accurate Parakeet v2, Multilingual Parakeet v3), Set up /
//! Update / Remove, and the tier choice. Only the owner changes model files; other people see
//! the status read-only.

use pp_protocol::types::{HushStatus, HushTier};
use pp_state::ActiveModal;
use rune::{Color, El, Icon, ScrollSpec, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill_icon, modal_header, sheet_button, sheet_toggle,
};
use crate::worker::BackendCommand;

const HUSH_ABOUT: &str = "Local dictation: speech to text on this server. English on Lite and Accurate; 25 European languages on Multilingual.";
const HUSH_SUBTITLE: &str = "Local dictation on this server";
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

/// UI state of the Hush sheet, stored behind `Box` on `DesktopState`.
#[derive(Debug, Default)]
pub struct HushSheetState {
    pub status: Option<HushStatus>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub confirm_remove: bool,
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
}

fn is_owner(s: &DesktopState) -> bool {
    s.app.user.role.eq_ignore_ascii_case("owner")
}

fn can_view_status(s: &DesktopState) -> bool {
    !s.app.user.role.eq_ignore_ascii_case("viewer")
}

/// Opens the Hush sheet and asks the server for its status (when the person may read it).
pub fn open_hush_sheet(st: &mut DesktopState) {
    st.hush_ui.error = None;
    st.hush_ui.confirm_remove = false;
    st.app.active_modal = Some(ActiveModal::Hush);
    if can_view_status(st) {
        st.hush_ui.loading = st.hush_ui.status.is_none();
        st.send_command(BackendCommand::LoadHushStatus);
    } else {
        st.hush_ui.loading = false;
    }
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

fn state_chip(status: &HushStatus, t: &PocketTokens) -> (&'static str, Color, Color) {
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

fn action_button(
    key: &str,
    label: &str,
    tone: ButtonTone,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .min_h(24.0)
        .px(12.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control);
    let (fill, border, fg) = match tone {
        ButtonTone::Primary => (t.brand_fill, t.brand_fill, t.brand_fill_ink),
        ButtonTone::Danger => (t.err_soft, t.err.alpha(0.45), t.err),
        ButtonTone::Secondary => (t.card, t.hair_strong, t.text),
    };
    body = body.fill(fill).border(1.0, border);
    if !disabled {
        body = body.hover_fill(if matches!(tone, ButtonTone::Primary) {
            t.brand_fill_hover
        } else {
            k.c.hover
        });
    }
    sheet_button(
        body.child(text(label).font(k.ty.small_medium).color(fg)),
        label,
        disabled,
        k,
        on_press,
    )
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
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .radius(8.0)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .child(text(message).font(k.ty.small).color(t.err).flow())
}

fn render_status_body(s: &DesktopState, status: &HushStatus, k: &Kit, t: &PocketTokens) -> Vec<El> {
    let owner = is_owner(s);
    let state = status.model.state.as_str();
    let installing = state == "installing";
    let unavailable = state == "unavailable";
    let ready = state == "ready";
    let failed = state == "failed";
    let update_available = ready && status.model.update_available;
    let working = s.hush_ui.busy || installing;

    let (chip_word, chip_fg, chip_bg) = state_chip(status, t);
    let mut out = vec![
        row()
            .key("hush-state-row")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .child(badge_pill_icon(
                if failed { &icons::ALERT } else { &icons::CHECK },
                12.5,
                chip_word,
                chip_fg,
                chip_bg,
                k,
                t,
            ))
            .child(
                text(HUSH_ABOUT)
                    .font(k.ty.small)
                    .color(t.muted)
                    .grow(1.0)
                    .flow(),
            ),
    ];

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
    let size = if ready || update_available {
        format!("{size_mb} MB")
    } else {
        format!("≈{size_mb} MB")
    };
    let engine = selected_engine(status);
    let facts = [("Version", version), ("On disk", size), ("Engine", engine)];
    let mut facts_row = row().key("hush-facts").w_full().gap(16.0).flex_wrap();
    for (label, value) in facts {
        facts_row = facts_row.child(
            col()
                .key(format!(
                    "hush-fact-{}",
                    label.to_ascii_lowercase().replace(' ', "-")
                ))
                .gap(1.0)
                .child(text(label).font(k.ty.small).color(t.muted))
                .child(text(value).font(k.ty.small_medium).color(t.text)),
        );
    }
    out.push(facts_row);

    // Status detail: progress step while installing, failure text, or the server's sentence.
    if installing && !status.model.detail.trim().is_empty() {
        out.push(
            col()
                .key("hush-progress")
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(4.0)
                .radius(8.0)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.35))
                .child(text("Setting up…").font(k.ty.small_medium).color(t.brand))
                .child(
                    text(status.model.detail.trim())
                        .font(k.ty.small)
                        .color(t.text)
                        .flow(),
                ),
        );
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
                .padding(10.0)
                .radius(8.0)
                .fill(t.card)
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
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
                ),
        );
        return out;
    }

    // Tier choice: Lite vs Accurate.
    if status.tiers.len() >= 2 {
        let tiers_disabled = working || unavailable;
        let mut tier_col = col()
            .key("hush-tiers")
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(text("Hush model").font(k.ty.small_medium).color(t.muted));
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
                .min_h(24.0)
                .px(11.0)
                .py(6.0)
                .gap(1.0)
                .radius(t.r_control)
                .fill(if on { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if on {
                        t.brand.alpha(0.5)
                    } else {
                        t.hair_strong
                    },
                )
                .hover_fill(if on { t.brand_soft } else { k.c.hover })
                .child(text(line_one).font(k.ty.small_medium).color(if on {
                    t.brand
                } else {
                    t.text
                }))
                .child(text(facts).font(k.ty.small).color(t.muted));
            if tiers_disabled {
                let dimmed = k.disabled_dim(body, true);
                tier_col = tier_col.child(sheet_button(dimmed, &label, true, k, |_| {}));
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

    // Actions: Set up / Retry, Update, Remove.
    let show_setup = matches!(state, "missing" | "failed") && !unavailable && !installing;
    let show_update = update_available && !working;
    let show_remove = (ready || update_available) && !working;
    let mut actions = row()
        .key("hush-actions")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap();
    let mut has_actions = false;

    if show_setup {
        has_actions = true;
        actions = actions.child(action_button(
            "hush-setup",
            if failed { "Retry" } else { "Set up" },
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
        actions = actions.child(action_button(
            "hush-remove",
            "Remove",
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
                .padding(12.0)
                .gap(8.0)
                .radius(10.0)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .child(
                    text("Remove Hush's model?")
                        .font(k.ty.small_medium)
                        .color(t.warn),
                )
                .child(text(text_body).font(k.ty.small).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(action_button(
                            "hush-remove-cancel",
                            "Cancel",
                            ButtonTone::Secondary,
                            false,
                            k,
                            t,
                            |st| {
                                st.hush_ui.confirm_remove = false;
                            },
                        ))
                        .child(action_button(
                            "hush-remove-confirm-yes",
                            "Remove",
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
        out.push(
            text(credit)
                .key(key)
                .font(k.ty.small)
                .color(t.faint)
                .flow(),
        );
    }

    out
}

/// Renders the Hush setup modal card (`ActiveModal::Hush`).
pub fn render_hush_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let status = s.hush_ui.status.as_ref();
    let subtitle = match status {
        Some(status) => format!("{} · {}", HUSH_SUBTITLE, state_chip(status, &t).0),
        None => HUSH_SUBTITLE.to_string(),
    };
    let refresh = can_view_status(s).then(|| {
        action_button(
            "hush-refresh",
            "Refresh",
            ButtonTone::Secondary,
            false,
            k,
            &t,
            |st: &mut DesktopState| {
                st.hush_ui.loading = true;
                st.hush_ui.error = None;
                st.send_command(BackendCommand::LoadHushStatus);
            },
        )
    });
    let header = modal_header("hush", &HUSH_ICON, "Hush", Some(&subtitle), refresh, k, &t);

    let mut body = col()
        .key("hush-body")
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(12.0);

    match status {
        None => {
            if let Some(err) = s.hush_ui.error.as_deref() {
                body = body.child(error_box("hush-load-error", err, k, &t));
            } else if s.hush_ui.loading && can_view_status(s) {
                body = body.child(
                    text("Checking Hush…")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            } else if !is_owner(s) {
                body = body.child(
                    text(if can_view_status(s) {
                        ASK_OWNER
                    } else {
                        VIEW_ONLY
                    })
                    .key("hush-read-only")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
                );
            } else {
                body = body.child(
                    text("Hush status is not loaded yet.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            }
        }
        Some(status) => {
            for child in render_status_body(s, status, k, &t) {
                body = body.child(child);
            }
        }
    }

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
                .h(440.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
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
                tier("multilingual", "Multilingual", "Parakeet v3", 671, 1900, false),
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

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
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
        assert!(has_text(&rt, "Parakeet v3 · 671 MB · about 1900 MB of memory"));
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
        for key in ["hush-tier-lite", "hush-tier-accurate", "hush-tier-multilingual"] {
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
        let mut s = status("missing", "Set up downloads the Moonshine Base model (about 74 MB).");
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
        assert!(has_text(&rt, "CC-BY-4.0 (huggingface.co/nvidia/parakeet-tdt-0.6b-v3)"));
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
        s.tiers.push(tier(
            "future",
            "Future",
            "FutureEngine",
            999,
            4000,
            true,
        ));
        let (st, mut rx) = hush_state("owner", Some(s));
        let mut rt = run(st);
        let mut clock = 1.0;

        assert!(has_text(&rt, "FutureEngine · 999 MB · about 4000 MB of memory"));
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
    }
}
