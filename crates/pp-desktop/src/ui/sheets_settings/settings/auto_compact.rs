use pp_state::{AppAction, format_token_count};
use rune::{El, col, row, text};
use rune_kit::Kit;
use serde_json::json;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::server_compat::{ServerFeature, server_feature_available};

use super::super::auto_compact::render_active_model_auto_compact_box;
use super::super::widgets::{
    badge_pill, compact_btn, segment_item, segmented_container, settings_group_heading,
    settings_hairline_card, settings_segment_row,
};

// --- Section 1: Auto-Compact ---

pub(super) fn render_auto_compact(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let show_model_ac = server_feature_available(s, ServerFeature::ModelAutoCompact);
    let show_pip_ac = server_feature_available(s, ServerFeature::AssistantMode);
    if !show_model_ac && !show_pip_ac {
        return None;
    }

    let active_model_key = s
        .app
        .active_room()
        .and_then(|r| r.agent.model.as_ref())
        .map(|m| format!("{}/{}", m.provider, m.model_id));

    let mut children: Vec<El> = Vec::new();

    if show_model_ac {
        children.push(render_active_model_auto_compact_box(
            "settings-ac",
            active_model_key.as_deref(),
            s,
            k,
            t,
        ));

        // All configured model_auto_compact_at overrides
        let mut overrides: Vec<(&String, &u64)> = s
            .app
            .server_meta
            .model_auto_compact_at
            .iter()
            .collect();
        overrides.sort_by_key(|(a, _)| *a);

        let mut overrides_col = col()
            .key("settings-ac-overrides")
            .w_full()
            .min_w(0.0)
            .px(16.0)
            .py(12.0)
            .gap(8.0)
            .border_sides(
                [1.0, 0.0, if show_pip_ac { 1.0 } else { 0.0 }, 0.0],
                t.hair,
            )
            .child(
                text("Configured Model Overrides")
                    .font(k.ty.ui_medium)
                    .color(t.text),
            );
        if overrides.is_empty() {
            overrides_col = overrides_col.child(
                col().w_full().min_w(0.0).child(
                    text("No custom per-model auto-compact overrides configured.")
                        .font(k.ty.caption())
                        .color(t.faint)
                        .wrap(),
                ),
            );
        } else {
            for (model_id, &tokens) in overrides {
                let model_cl = model_id.clone();
                overrides_col = overrides_col.child(
                    row()
                        .key(format!("settings-ac-ov-{model_id}"))
                        .w_full()
                        .min_h(44.0)
                        .px(12.0)
                        .py(8.0)
                        .gap(10.0)
                        .items_center()
                        .radius(t.r_control)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            text(model_id)
                                .font(k.ty.mono)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(badge_pill(
                            &format_token_count(tokens),
                            t.brand,
                            t.brand_soft,
                            k,
                            t,
                        ))
                        .child(compact_btn(
                            format!("settings-ac-ov-reset-{model_id}"),
                            "Reset",
                            k,
                            t,
                            move |st: &mut DesktopState| {
                                st.app.server_meta.model_auto_compact_at.remove(&model_cl);
                                st.dispatch(AppAction::SetModelAutoCompact {
                                    model: model_cl.clone(),
                                    tokens: None,
                                });
                            },
                        )),
                );
            }
        }
        children.push(overrides_col);
    }

    // PiP Auto-Compact segmented control
    if show_pip_ac {
        let pip_at = s.app.server_meta.pip_compact_at;
        let pip_opts: &[(&str, u64)] = &[
            ("As sessions do", 0),
            ("40k", 40_000),
            ("60k", 60_000),
            ("100k", 100_000),
        ];
        let mut pip_seg = segmented_container(t);
        for &(label, val) in pip_opts {
            let active = pip_at == val;
            pip_seg = pip_seg.child(segment_item(
                format!("settings-pip-ac-{val}"),
                label,
                active,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.app.server_meta.pip_compact_at = val;
                    st.dispatch(AppAction::UpdateServerSetting {
                        key: "pipCompactAt".to_string(),
                        value: json!(val),
                    });
                },
            ));
        }
        children.push(settings_segment_row(
            "settings-pip-ac-row",
            "PiP Auto-Compact",
            Some("Context threshold for the PiP assistant."),
            true,
            pip_seg,
            k,
            t,
        ));
    }

    Some(
        col()
            .key("settings-ac-section")
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(settings_group_heading(
                "settings-ac-heading",
                "AUTO-COMPACT",
                Some("Compacts before the full context window"),
                None,
                k,
                t,
            ))
            .child(settings_hairline_card(
                "settings-ac-card",
                children,
                t,
            )),
    )
}
