use pp_protocol::types::GuardDisplayState;
use pp_state::AppAction;
use rune::{El, col, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{badge_pill_icon, section_card, segment_item, segmented_container};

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

    let guard_body = col()
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(
            row()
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
                        .child(text("Approval Rule").font(k.ty.ui_medium).color(t.text))
                        .child(
                            text("Who may approve gated tool requests.")
                                .font(k.ty.caption())
                                .color(t.muted),
                        ),
                )
                .child(approval_seg),
        )
        .child(row().w_full().items_center().gap(8.0).child(guard_badge));

    section_card(
        &icons::SHIELD,
        "Lancet Guard & Approvals",
        "Control approval sign-off rules for protected actions.",
        guard_body,
        k,
        t,
    )
}
