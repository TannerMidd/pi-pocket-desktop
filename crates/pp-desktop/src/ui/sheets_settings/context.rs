use pp_state::AppAction;
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::{icons, motion};

use super::auto_compact::render_active_model_auto_compact_box;
use super::widgets::{
    badge_pill, close_modal, format_tokens, modal_header, modal_shell, primary_icon_btn,
    progress_bar, secondary_btn, secondary_icon_btn, sheet_button,
};

// ---------------------------------------------------------------------------
// 1. Enhanced Context & Auto-Compact Modal
// ---------------------------------------------------------------------------

pub fn render_context_info_enhanced(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let room = s.app.active_room();
    let subtitle = room
        .and_then(|r| r.agent.model_name.as_deref())
        .or_else(|| {
            room.and_then(|r| r.agent.model.as_ref())
                .map(|m| m.model_id.as_str())
        })
        .unwrap_or("No active session");

    let header = modal_header(
        "ctx-enhanced",
        &icons::COMPACT,
        "Context & Auto-Compact",
        Some(subtitle),
        None,
        k,
        &t,
    );

    let body = if let Some(room) = room {
        let cid = room.header.id;
        let used = room.stats.context_tokens.unwrap_or(0);
        let window = room.agent.context_window.unwrap_or(0);
        let pct = room.context_percent().unwrap_or(0.0);
        let frac = (pct / 100.0).clamp(0.0, 1.0);
        let design = k.ext::<pp_design::DesignTokens>();
        let ds = pp_design::Ds::new(k, &design);
        let tone = if pct >= 85.0 {
            pp_design::ProgressTone::Err
        } else if pct >= 65.0 {
            pp_design::ProgressTone::Warn
        } else {
            pp_design::ProgressTone::Ok
        };

        let token_summary = if window > 0 {
            format!(
                "{} / {} ({:.0}%)",
                format_tokens(used),
                format_tokens(window),
                pct
            )
        } else {
            format!("{} tokens", format_tokens(used))
        };

        let mut summary_right = row().gap(6.0).items_center();
        if room.stats.context_estimated == Some(true) {
            summary_right = summary_right.child(badge_pill("est.", t.muted, t.well, k, &t));
        }
        summary_right = summary_right.child(text(token_summary).font(k.ty.mono).color(t.text));

        let bar = progress_bar("Context window used", frac, 10.0, tone, k);
        let usage_box = col()
            .w_full()
            .min_w(0.0)
            .padding(18.0)
            .gap(12.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .child(text("Context Window").font(k.ty.ui_medium).color(t.text))
                    .child(summary_right),
            )
            .child(if room.context_percent().is_some() {
                bar
            } else {
                bar.a11y_hidden()
            });

        let cache_str = room
            .stats
            .cache_rate
            .map(|r| {
                let p = if r <= 1.0 { r * 100.0 } else { r };
                format!("{:.0}%", p.clamp(0.0, 100.0))
            })
            .unwrap_or_else(|| "—".to_string());

        let spent = room.stats.cost.max(room.header.spend.spent);
        let spend_str = match room.header.spend.budget {
            Some(b) if b > 0.0 => format!("${spent:.2} / ${b:.2}"),
            _ => format!("${spent:.2}"),
        };

        let speed_str = match (room.stats.tokens_per_sec, room.stats.ttft_ms) {
            (Some(tps), Some(ttft)) => format!("{tps:.0} tok/s · {ttft}ms"),
            (Some(tps), None) => format!("{tps:.0} tok/s"),
            (None, Some(ttft)) => format!("{ttft}ms TTFT"),
            (None, None) => "—".to_string(),
        };

        let metrics = row()
            .w_full()
            .gap(design.space.sx(12.0))
            .child(
                pp_design::MetricTile::new("Cache Hit Rate", cache_str)
                    .tone(pp_design::MetricTone::Ok)
                    .build(ds)
                    .grow(1.0),
            )
            .child(
                pp_design::MetricTile::new("Spend", spend_str)
                    .build(ds)
                    .grow(1.0),
            )
            .child(
                pp_design::MetricTile::new("Throughput", speed_str)
                    .tone(pp_design::MetricTone::Accent)
                    .build(ds)
                    .grow(1.0),
            );

        let active_model_key = room
            .agent
            .model
            .as_ref()
            .map(|m| format!("{}/{}", m.provider, m.model_id));

        let auto_compact_card = crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::ModelAutoCompact,
        )
        .then(|| {
            render_active_model_auto_compact_box(
                "ctx-ac",
                active_model_key.as_deref(),
                s,
                k,
                &t,
            )
        });

        let primary_actions = row()
            .w_full()
            .gap(10.0)
            .flex_wrap()
            .items_center()
            .child(primary_icon_btn(
                "ctx-btn-compact-now",
                &icons::COMPACT,
                13.5,
                "Compact now",
                k,
                &t,
                move |st: &mut DesktopState| {
                    st.dispatch(AppAction::Compact(cid));
                    st.app.active_modal = None;
                },
            ))
            .child(secondary_btn(
                "ctx-btn-compact-custom",
                "Compact with instructions…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("compact-custom");
                },
            ))
            .child(secondary_btn(
                "ctx-btn-reset-handoff",
                "New context…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("reset-handoff");
                },
            ));

        let secondary_actions = row()
            .w_full()
            .gap(10.0)
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(secondary_icon_btn(
                "ctx-btn-session-instructions",
                &icons::EDIT,
                13.0,
                "Session instructions…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("session-instructions");
                },
            ))
            .child(secondary_icon_btn(
                "ctx-btn-all-settings",
                &icons::SLIDERS,
                13.5,
                "All Server Settings…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("settings");
                },
            ));

        col()
            .w_full()
            .min_w(0.0)
            .px(28.0)
            .py(24.0)
            .gap(18.0)
            .child(usage_box)
            .child(metrics)
            .children(auto_compact_card)
            .child(primary_actions)
            .child(secondary_actions)
    } else {
        col()
            .w_full()
            .min_w(0.0)
            .px(28.0)
            .py(32.0)
            .gap(16.0)
            .items_center()
            .child(
                col().w_full().min_w(0.0).items_center().child(
                    text("Open a session to inspect context window usage, spend, and per-model auto-compact thresholds.")
                        .font(k.ty.ui)
                        .color(t.muted)
                        .wrap(),
                ),
            )
            .child(secondary_icon_btn(
                "ctx-empty-all-settings",
                &icons::SLIDERS,
                13.5,
                "All Server Settings…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("settings");
                },
            ))
    };

    let scroll_body = col()
        .key("ctx-enhanced-scroll")
        .w_full()
        .min_w(0.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body)
        .pocket_scroll_bar(k);

    let done_btn = sheet_button(
        row()
            .key("ctx-enhanced-done")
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
        .key("ctx-enhanced-footer")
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
    modal_shell("ctx-enhanced", 680.0, 760.0, &t, card)
}

