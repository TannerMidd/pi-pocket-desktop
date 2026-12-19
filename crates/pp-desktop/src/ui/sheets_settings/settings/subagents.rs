use pp_state::AppAction;
use rune::{El, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{section_card, sheet_button};

// --- Section 7: Subagent Allowed Models ---

pub(super) fn render_subagents(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let mut allowed_chips = row().w_full().gap(6.0).flex_wrap().items_center();
    if s.app.server_meta.subagent_models.is_empty() {
        allowed_chips = allowed_chips.child(
            text("No explicit allowlist — subagents may use any available model.")
                .font(k.ty.small)
                .color(t.faint),
        );
    } else {
        for (idx, model_spec) in s.app.server_meta.subagent_models.iter().enumerate() {
            let model_cl = model_spec.clone();
            let chip = row()
                .key(format!("settings-sub-allowed-{idx}-{model_spec}"))
                .px(9.0)
                .py(4.0)
                .gap(6.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.45))
                .hover_fill(t.err_soft)
                .fluid()
                .child(text(model_spec).font(k.ty.mono).color(t.brand).truncate())
                .child(icons::svg(&icons::CLOSE, 11.5, t.brand).a11y_hidden());
            allowed_chips = allowed_chips.child(
                sheet_button(
                    chip,
                    format!("{model_spec} (remove)"),
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        st.app
                            .server_meta
                            .subagent_models
                            .retain(|m| m != &model_cl);
                        st.dispatch(AppAction::SetSubagentModel {
                            model: model_cl.clone(),
                            allowed: false,
                        });
                    },
                )
                .description("Remove from allowed subagent models"),
            );
        }
    }

    let mut quick_add = row().w_full().gap(6.0).flex_wrap().items_center();
    let mut added_count = 0usize;
    for (idx, m) in s.app.models.iter().enumerate() {
        if added_count >= 12 {
            break;
        }
        let spec = format!("{}/{}", m.provider, m.id);
        if s.app.server_meta.subagent_models.iter().any(|x| x == &spec) {
            continue;
        }
        added_count += 1;
        let label = if m.name.trim().is_empty() {
            m.id.as_str()
        } else {
            m.name.as_str()
        };
        let spec_cl = spec.clone();
        let chip = row()
            .key(format!("settings-sub-add-{idx}-{spec}"))
            .px(9.0)
            .py(4.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.well)
            .border(1.0, t.hair)
            .hover_fill(k.c.hover)
            .child(icons::svg(&icons::PLUS, 11.5, t.muted).a11y_hidden())
            .child(text(label).font(k.ty.small_medium).color(t.body));
        quick_add = quick_add.child(
            sheet_button(
                chip,
                format!("{label} ({spec})"),
                false,
                k,
                move |st: &mut DesktopState| {
                    if !st
                        .app
                        .server_meta
                        .subagent_models
                        .iter()
                        .any(|x| x == &spec_cl)
                    {
                        st.app.server_meta.subagent_models.push(spec_cl.clone());
                    }
                    st.dispatch(AppAction::SetSubagentModel {
                        model: spec_cl.clone(),
                        allowed: true,
                    });
                },
            )
            .description("Add to allowed subagent models"),
        );
    }

    let mut subagent_body = col()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            text("Allowed Models (click chip to remove)")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(allowed_chips);
    if added_count > 0 {
        subagent_body = subagent_body
            .child(
                text("Quick Add")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            )
            .child(quick_add);
    }

    section_card(
        &icons::USERS,
        "Subagent Allowed Models",
        "Restrict which models spawned subagents are permitted to run.",
        subagent_body,
        k,
        t,
    )
}
