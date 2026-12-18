use pp_state::AppAction;
use rune::{El, row};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{choice_pill, section_card};

// --- Section 6: Classifier Model ---

pub(super) fn render_classifier(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let cur_classifier = s.app.server_meta.classifier_model.as_deref();
    let none_active = cur_classifier.is_none_or(|v| v.trim().is_empty());

    let mut clf_pills = row().w_full().gap(6.0).flex_wrap().items_center().child(
        choice_pill(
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
        ),
    );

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

    section_card(
        &icons::SPARKLE,
        "Classifier Model",
        "Fast model used for session titles, summaries, and lightweight classification.",
        clf_pills,
        k,
        t,
    )
}
