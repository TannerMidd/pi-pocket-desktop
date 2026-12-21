use pp_protocol::types::{CodexLimit, CodexUsage};
use pp_state::ActiveModal;
use rune::{El, col, row, text};
use rune_kit::Kit;
use uuid::Uuid;

use super::{inline_secondary_btn, progress_bar, section_card};
use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;
use crate::worker::cmd_schedules::{
    TzData, format_date_ymd, format_time_hm, local_datetime, parse_date_ymd, parse_time_hm,
};

const MODULE: &str = "subscription-usage";

#[derive(Debug, Default)]
pub(super) enum ReportState {
    #[default]
    Idle,
    Loading(Uuid),
    Ready(CodexUsage),
    Failed(&'static str),
}

fn advertised_to_owner(s: &DesktopState) -> bool {
    s.app.user.role == "owner" && s.app.server_meta.ui.iter().any(|m| m.module == MODULE)
}

fn available(s: &DesktopState) -> bool {
    advertised_to_owner(s)
        && s.app.extensions.as_ref().is_none_or(|ext| {
            ext.modules
                .iter()
                .any(|m| m.slug() == MODULE && m.enabled && m.error.is_none())
        })
}

fn online(s: &DesktopState) -> bool {
    !s.app.demo_mode
        && s.app.connection.is_connected()
        && s.app.connection_id.is_some()
        && s.cmd_tx.as_ref().is_some_and(|tx| !tx.is_closed())
}

impl DesktopState {
    pub(crate) fn recheck_codex_usage(&mut self, connection_changed: bool) {
        let enabled = available(self);
        if connection_changed && !enabled && advertised_to_owner(self) && online(self) {
            // A new Hello conflicts with the cached list. Refresh metadata, not usage.
            self.dispatch(pp_state::AppAction::LoadExtensions);
        }
        if connection_changed || !enabled || !online(self) {
            self.usage_spend_ui.codex = ReportState::Idle;
        }
    }

    fn request_codex_usage(&mut self) {
        if self.app.active_modal != Some(ActiveModal::UsageSpend)
            || !available(self)
            || !online(self)
        {
            return;
        }
        let fresh = match self.usage_spend_ui.codex {
            ReportState::Loading(_) => return,
            ReportState::Idle => false,
            ReportState::Ready(_) | ReportState::Failed(_) => true,
        };
        let Some(connection) = self.app.connection_id.clone() else {
            return;
        };
        let request_id = Uuid::new_v4();
        self.usage_spend_ui.codex = ReportState::Loading(request_id);
        self.send_command(BackendCommand::LoadCodexUsage {
            connection,
            request_id,
            fresh,
        });
    }

    pub(crate) fn on_codex_usage(
        &mut self,
        request_id: Uuid,
        result: Result<CodexUsage, &'static str>,
    ) {
        if !matches!(self.usage_spend_ui.codex, ReportState::Loading(id) if id == request_id) {
            return;
        }
        self.usage_spend_ui.codex = if available(self) && online(self) {
            match result {
                Ok(usage) => ReportState::Ready(usage),
                Err(message) => ReportState::Failed(message),
            }
        } else {
            ReportState::Idle
        };
    }
}

// The extension normalizes reset times with Date.toISOString(). Keep the zone explicit.
fn reset_label(iso: &str) -> Option<String> {
    let (date, time) = iso.strip_suffix('Z')?.split_once('T')?;
    parse_date_ymd(date)?;
    let (hm, seconds) = time.rsplit_once(':')?;
    parse_time_hm(hm)?;
    let seconds = seconds.parse::<f64>().ok()?;
    (0.0..60.0)
        .contains(&seconds)
        .then(|| format!("Resets {date} {hm} UTC"))
}

fn limit_row(limit: &CodexLimit, index: usize, k: &Kit, t: &PocketTokens) -> El {
    let tone = match limit.level.as_str() {
        "critical" => pp_design::ProgressTone::Err,
        "warning" => pp_design::ProgressTone::Warn,
        _ => pp_design::ProgressTone::Accent,
    };
    let mut item = col()
        .key(format!("usage-codex-limit-{index}"))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .child(
                    text(&limit.label)
                        .font(k.ty.ui_medium)
                        .color(t.body)
                        .grow(1.0)
                        .flow(),
                )
                .child(
                    text(format!("{}% used", limit.percent.round()))
                        .font(k.ty.mono)
                        .color(t.text),
                ),
        )
        .child(
            progress_bar(&limit.label, (limit.percent / 100.0) as f32, 10.0, tone, k)
                .key(format!("usage-codex-bar-{index}")),
        );
    if let Some(reset) = limit.resets_at.as_deref().and_then(reset_label) {
        item = item.child(text(reset).font(k.ty.small).color(t.muted).wrap());
    }
    item
}

pub(super) fn section(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    if !available(s) {
        return None;
    }
    let mut body = col().w_full().min_w(0.0).gap(12.0);
    let (label, note, disabled) = if !online(s) {
        (
            "Check limits",
            "Reconnect to check limits.".to_string(),
            true,
        )
    } else {
        match &s.usage_spend_ui.codex {
            ReportState::Idle => (
                "Check limits",
                "The extension checks all configured services.".into(),
                false,
            ),
            ReportState::Loading(_) => ("Checking…", "Checking subscription usage…".into(), true),
            ReportState::Failed(message) => ("Try again", message.to_string(), false),
            ReportState::Ready(report) => {
                let stamp = local_datetime(report.at, &TzData::from_fixed_offset(0));
                let mut note = format!(
                    "Checked {} {} UTC",
                    format_date_ymd(stamp),
                    format_time_hm(stamp)
                );
                if report.limits.is_empty() {
                    note.push_str(" · No limits reported.");
                }
                for (index, limit) in report.limits.iter().enumerate() {
                    body = body.child(limit_row(limit, index, k, t));
                }
                ("Refresh limits", note, false)
            }
        }
    };
    body = body.child(
        row()
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .items_center()
            .gap(10.0)
            .child(inline_secondary_btn(
                "usage-codex-check".into(),
                label,
                disabled,
                k,
                t,
                DesktopState::request_codex_usage,
            ))
            .child(text(note).font(k.ty.small).color(t.muted).flow()),
    );
    Some(
        section_card(
            &icons::GAUGE,
            "ChatGPT (Codex CLI)",
            "Source: Subscription usage extension. The server’s Codex CLI sign-in may differ from your Pi provider sign-in.",
            body,
            k,
            t,
        )
        .key("usage-codex-section"),
    )
}
