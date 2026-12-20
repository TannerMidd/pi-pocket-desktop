use pp_state::AppAction;
use rune::{El, col, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::motion;

use super::super::widgets::{
    choice_pill, settings_group_heading, settings_hairline_card, sheet_button,
};

// --- Section 6: Classifier Model ---

pub(super) fn render_classifier(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let cur_classifier = s.app.server_meta.classifier_model.as_deref();
    let none_active = cur_classifier.is_none_or(|v| v.trim().is_empty());

    let mut clf_pills = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(choice_pill(
            "settings-clf-none",
            "Default / None",
            none_active,
            k,
            t,
            |st: &mut DesktopState| {
                st.app.server_meta.classifier_model = None;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "classifierModel".to_string(),
                    value: Value::Null,
                });
            },
        ));

    for (idx, opt) in s.app.classifier_models.iter().take(12).enumerate() {
        let spec = opt.spec.clone();
        let active = cur_classifier == Some(opt.spec.as_str());
        let label = if opt.name.trim().is_empty() {
            opt.spec.as_str()
        } else {
            opt.name.as_str()
        };
        clf_pills = clf_pills.child(choice_pill(
            format!("settings-clf-{idx}-{}", opt.spec),
            label,
            active,
            k,
            t,
            move |st: &mut DesktopState| {
                st.app.server_meta.classifier_model = Some(spec.clone());
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "classifierModel".to_string(),
                    value: Value::String(spec.clone()),
                });
            },
        ));
    }

    let local_state = s
        .hush_ui
        .pulse_status
        .as_ref()
        .or(s.app.server_meta.local_classifier.as_ref())
        .map(|l| l.state.as_str());
    let local_hint = match local_state {
        Some("ready") => "Pulse Nano (local CPU) is ready on this server.",
        Some("downloading") => "Setting up local Pulse Nano in Pocket Models…",
        _ => "Set up local Pulse Nano (English text only for now) in Pocket Models.",
    };

    let pocket_models_btn = sheet_button(
        row()
            .key("settings-clf-pocket-models")
            .min_h(36.0)
            .px(14.0)
            .py(7.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card_raised)
            .border(1.0, t.hair_strong)
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .child(text("Pocket Models").font(k.ty.ui_medium).color(t.brand)),
        "Pocket Models",
        false,
        k,
        |st: &mut DesktopState| {
            st.reset_settings_workspace_if_open();
            crate::ui::sheets_extensions::open_pocket_models_sheet(st);
        },
    );

    let local_row = row()
        .key("settings-clf-local-row")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .items_center()
        .flex_wrap()
        .child(
            text(local_hint)
                .font(k.ty.caption())
                .color(t.muted)
                .grow(1.0)
                .flow(),
        )
        .child(pocket_models_btn);

    let body = col()
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(clf_pills)
        .child(local_row);

    col()
        .key("settings-clf-section")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(settings_group_heading(
            "settings-clf-heading",
            "CLASSIFIER MODEL",
            Some("Titles, summaries & lightweight classification"),
            None,
            k,
            t,
        ))
        .child(settings_hairline_card(
            "settings-clf-card",
            vec![body.padding(16.0)],
            t,
        ))
}
