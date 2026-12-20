use pp_protocol::types::GuardDisplayState;
use pp_state::AppAction;
use rune::{El, col};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{
    badge_pill_icon, segment_item, segmented_container, settings_group_heading,
    settings_hairline_card, settings_segment_row,
};

// --- Section 2: Lancet Guard & Approvals ---

pub(super) fn render_guard(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let cur_rule = s
        .app
        .server_meta
        .approval_rule
        .as_deref()
        .unwrap_or("anyone");
    let mut approval_seg = segmented_container(t);
    for &(label, val) in &[("Anyone", "anyone"), ("Requires someone else", "others")] {
        let active = cur_rule.eq_ignore_ascii_case(val);
        approval_seg = approval_seg.child(segment_item(
            format!("settings-approval-rule-{val}"),
            label,
            active,
            k,
            t,
            move |st: &mut DesktopState| {
                st.app.server_meta.approval_rule = Some(val.to_string());
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "approvalRule".to_string(),
                    value: Value::String(val.to_string()),
                });
            },
        ));
    }

    let guard_badge = match s.app.guard.display_state() {
        GuardDisplayState::Active => badge_pill_icon(
            &icons::SHIELD,
            12.5,
            "Lancet Guard on",
            t.ok,
            t.ok_soft,
            k,
            t,
        ),
        GuardDisplayState::Failed => badge_pill_icon(
            &icons::SHIELD,
            12.5,
            "Lancet Guard failed to load",
            t.err,
            t.err_soft,
            k,
            t,
        ),
        GuardDisplayState::Off => badge_pill_icon(
            &icons::SHIELD,
            12.5,
            "Lancet Guard off",
            t.muted,
            t.well,
            k,
            t,
        ),
    };

    let approval_row = settings_segment_row(
        "settings-approval-rule-row",
        "Approval Rule",
        Some("Who may approve gated tool requests."),
        true,
        approval_seg,
        k,
        t,
    );

    col()
        .key("settings-guard-section")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(settings_group_heading(
            "settings-guard-heading",
            "LANCET GUARD & APPROVALS",
            None,
            Some(guard_badge),
            k,
            t,
        ))
        .child(settings_hairline_card(
            "settings-guard-card",
            vec![approval_row],
            t,
        ))
}
