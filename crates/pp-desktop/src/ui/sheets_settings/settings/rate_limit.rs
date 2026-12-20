use pp_state::AppAction;
use rune::{El, col, row, text};
use rune_kit::Kit;
use serde_json::json;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{section_card, segment_item, segmented_container};

// --- Section 3: Rate-Limit Wait ---

pub(super) fn render_rate_limit(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let cur_limit_wait = s.app.server_meta.limit_wait_hours;
    let mut limit_seg = segmented_container(t);
    for &(label, hours) in &[
        ("Off", 0_u32),
        ("1h", 1),
        ("6h", 6),
        ("12h", 12),
        ("24h", 24),
    ] {
        let active = cur_limit_wait == hours;
        limit_seg = limit_seg.child(segment_item(
            format!("settings-limit-wait-{hours}"),
            label,
            active,
            k,
            t,
            move |st: &mut DesktopState| {
                st.app.server_meta.limit_wait_hours = hours;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "limitWaitHours".to_string(),
                    value: json!(hours),
                });
            },
        ));
    }

    let limit_body = row()
        .w_full()
        .min_h(42.0)
        .items_center()
        .justify_between()
        .gap(12.0)
        .flex_wrap()
        .child(
            col()
                .min_w(0.0)
                .gap(3.0)
                .child(text("Max Wait Window").font(k.ty.ui_medium).color(t.text))
                .child(
                    text("Wait automatically when a provider hits rate limits.")
                        .font(k.ty.caption())
                        .color(t.muted),
                ),
        )
        .child(limit_seg);

    section_card(
        &icons::CLOCK,
        "Rate-Limit Wait",
        "Pause and retry runs automatically instead of failing immediately on quota windows.",
        limit_body,
        k,
        t,
    )
}
