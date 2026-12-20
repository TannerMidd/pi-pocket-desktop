use pp_state::AppAction;
use rune::{El, col};
use rune_kit::Kit;
use serde_json::json;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::super::widgets::{
    segment_item, segmented_container, settings_group_heading, settings_hairline_card,
    settings_segment_row,
};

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

    let limit_row = settings_segment_row(
        "settings-limit-wait-row",
        "Max Wait Window",
        Some("Wait automatically when a provider hits rate limits."),
        true,
        limit_seg,
        k,
        t,
    );

    col()
        .key("settings-ratelimit-section")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(settings_group_heading(
            "settings-ratelimit-heading",
            "RATE-LIMIT WAIT",
            Some("Pause and retry on quota windows"),
            None,
            k,
            t,
        ))
        .child(settings_hairline_card(
            "settings-ratelimit-card",
            vec![limit_row],
            t,
        ))
}
