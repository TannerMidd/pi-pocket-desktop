use pp_protocol::types::{DefaultModelSpec, ModelSummary};
use pp_state::AppAction;
use rune::{Color, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::super::widgets::{
    badge_pill, choice_pill, compact_icon_btn, danger_icon_btn, format_tokens, sheet_toggle_inset,
};

const DEFAULT_THINKING_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh"];

pub(crate) fn apply_default_model(
    st: &mut DesktopState,
    provider: String,
    model_id: String,
    thinking_level: String,
) {
    st.app.server_meta.default_model = Some(DefaultModelSpec {
        provider: provider.clone(),
        model_id: model_id.clone(),
        thinking_level: Some(thinking_level.clone()),
    });
    st.dispatch(AppAction::UpdateServerSetting {
        key: "defaultModel".to_string(),
        value: json!({
            "provider": provider,
            "modelId": model_id,
            "thinkingLevel": thinking_level,
        }),
    });
}

fn clear_default_model(st: &mut DesktopState) {
    st.app.server_meta.default_model = None;
    st.dispatch(AppAction::UpdateServerSetting {
        key: "defaultModel".to_string(),
        value: Value::Null,
    });
}

fn default_model_label(chosen: Option<&DefaultModelSpec>, models: &[ModelSummary]) -> String {
    let Some(spec) = chosen else {
        return "project, last picked, then Pi global".to_string();
    };
    if let Some(model) = models
        .iter()
        .find(|each| each.provider == spec.provider && each.id == spec.model_id)
    {
        let mut label = if model.name.trim().is_empty() {
            model.id.clone()
        } else {
            model.name.clone()
        };
        if model.reasoning {
            let tl = spec
                .thinking_level
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("off");
            label.push_str(&format!(" · {tl}"));
        }
        if model.sign_in == Some(true) {
            label.push_str(" (needs sign-in)");
        }
        label
    } else {
        format!("{} (not signed in)", spec.model_id)
    }
}

fn pick_thinking_level_for_model(model: &ModelSummary, preferred: Option<&str>) -> String {
    if !model.reasoning {
        return "off".to_string();
    }
    let wanted = preferred.filter(|v| !v.is_empty()).unwrap_or("off");
    if model.levels.is_empty() {
        return wanted.to_string();
    }
    if let Some(exact) = model
        .levels
        .iter()
        .find(|lvl| lvl.eq_ignore_ascii_case(wanted))
    {
        return exact.clone();
    }
    if let Some(off) = model
        .levels
        .iter()
        .find(|lvl| lvl.eq_ignore_ascii_case("off"))
    {
        return off.clone();
    }
    model
        .levels
        .first()
        .cloned()
        .unwrap_or_else(|| "off".to_string())
}

fn matches_model_query(model: &ModelSummary, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let haystack = format!("{}/{} {}", model.provider, model.id, model.name).to_ascii_lowercase();
    trimmed
        .to_ascii_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

// --- Section 5: Default Model (inline disclosure inside the Settings workspace) ---

fn close_default_model_picker(st: &mut DesktopState, tx: &mut rune::Tx) {
    st.settings_ws.default_model_open = false;
    st.settings_ws.default_model_filter.clear();
    tx.focus("settings-default-model-picker", true);
    tx.scroll_into_view_in("settings-workspace-scroll", "settings-default-model-picker");
}

fn toggle_default_model_picker(st: &mut DesktopState, tx: &mut rune::Tx) {
    if st.settings_ws.default_model_open {
        close_default_model_picker(st, tx);
    } else {
        st.settings_ws.default_model_open = true;
        st.settings_ws.default_model_filter.clear();
        tx.focus("settings-default-model-filter", true);
        tx.instant();
        tx.scroll_center_unless_visible_in(
            "settings-workspace-scroll",
            "settings-default-model-controls",
        );
    }
}

pub(super) fn render_default_model(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let has_default_model = s.app.server_meta.default_model.is_some();
    let default_model_desc =
        default_model_label(s.app.server_meta.default_model.as_ref(), &s.app.models);
    let open = s.settings_ws.default_model_open;
    let choose_body = row()
        .key("settings-default-model-picker")
        .min_h(38.0)
        .px(12.0)
        .py(6.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card_raised)
        .border(1.0, t.hair_strong)
        .motion(crate::ui::motion::control())
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .help("Choose the default model for new sessions")
        .child(icons::svg(&icons::CPU, 13.0, t.brand).a11y_hidden())
        .child(text("Choose…").font(k.ty.ui_medium).color(t.brand));
    let choose_btn = crate::ui::sheets_settings::widgets::kit_focus_ring(
        choose_body.cursor(rune::Cursor::Pointer).hit(),
        k,
    );
    let choose_btn = rune_kit::headless::Button::new(choose_btn)
        .label("Choose…")
        .press_on_return(true)
        .expanded(open)
        .controls("settings-default-model-drawer")
        .on_press(toggle_default_model_picker)
        .build();

    let mut actions = row().gap(8.0).items_center().child(choose_btn);
    if has_default_model {
        actions = actions.child(danger_icon_btn(
            "settings-default-model-clear",
            &icons::TRASH,
            13.0,
            "Clear default",
            k,
            t,
            clear_default_model,
        ));
    }

    let current_row = row()
        .key("settings-default-model-current")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .items_center()
        .justify_between()
        .gap(12.0)
        .flex_wrap()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text("Current Default").font(k.ty.small_medium).color(t.muted))
                .child(
                    text(default_model_desc)
                        .font(if has_default_model {
                            k.ty.ui_medium
                        } else {
                            k.ty.caption()
                        })
                        .color(if has_default_model { t.text } else { t.muted })
                        .flow(),
                ),
        )
        .child(actions);

    let mut card = col()
        .key("settings-default-model-card")
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .clip_rounded(t.r_card)
        .child(current_row);

    if open {
        card = card.child(render_default_model_drawer(s, k, t));
    }

    col()
        .key("settings-default-model-section")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(
            row()
                .key("settings-default-model-heading")
                .w_full()
                .min_w(0.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    text("DEFAULT MODEL")
                        .font(k.ty.ui_medium)
                        .color(t.muted),
                )
                .child(
                    text("For newly created sessions")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        )
        .child(card)
}

fn render_default_model_drawer(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let chosen = s.app.server_meta.default_model.as_ref();
    let chosen_model = chosen.and_then(|spec| {
        s.app
            .models
            .iter()
            .find(|m| m.provider == spec.provider && m.id == spec.model_id)
    });
    let fallback_thinking = chosen
        .and_then(|spec| spec.thinking_level.as_deref())
        .or_else(|| {
            s.app
                .active_room()
                .map(|r| r.agent.thinking_level.as_str())
                .filter(|v| !v.is_empty())
        })
        .unwrap_or("off")
        .to_string();

    let refresh = compact_icon_btn(
        "settings-default-model-refresh",
        &icons::RELOAD,
        13.0,
        "Refresh models",
        k,
        t,
        |st: &mut DesktopState| {
            st.dispatch(AppAction::RefreshModels);
        },
    );
    let close_body = row()
        .key("settings-default-model-close")
        .size(36.0, 36.0)
        .center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .motion(crate::ui::motion::control())
        .help("Close picker")
        .child(icons::svg(&icons::CLOSE, 16.0, t.muted).a11y_hidden());
    let close = crate::ui::sheets_settings::widgets::sheet_button_tx(
        close_body,
        "Close picker",
        false,
        k,
        close_default_model_picker,
    );
    let header = row()
        .key("settings-default-model-header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(
            text("Choose default model for new sessions")
                .font(k.ty.ui_medium)
                .color(t.text)
                .flow()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(refresh)
        .child(close);

    let filter_input = TextInput::new(&s.settings_ws.default_model_filter)
        .placeholder("Filter models or providers…")
        .label("Filter models or providers")
        .leading_icon(k.glyph.search)
        .width(None)
        .height(38.0)
        .text_style(rune::TextStyle::new(13.5, 480.0).lh(24.0))
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.settings_ws.default_model_filter)
        .on_change(|_: &mut DesktopState, tx: &mut rune::Tx| {
            tx.scroll_to_instant("settings-default-model-scroll", 0.0, 0.0);
        })
        .build(k);
    let filter_wrap = el()
        .key("settings-default-model-filter")
        .w_full()
        .min_w(0.0)
        .child(filter_input);

    let mut controls = col()
        .key("settings-default-model-controls")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(header)
        .child(filter_wrap);

    if let (Some(spec), Some(model)) = (chosen, chosen_model)
        && model.reasoning
    {
        let current_level = spec
            .thinking_level
            .as_deref()
            .filter(|v| !v.is_empty())
            .unwrap_or("off");
        let levels: Vec<String> = if model.levels.is_empty() {
            DEFAULT_THINKING_LEVELS
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        } else {
            model.levels.clone()
        };

        let mut thinking_row = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .child(
                text("Thinking")
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .pr(4.0),
            );
        for lvl in levels {
            let active = current_level.eq_ignore_ascii_case(&lvl);
            let prov_cl = spec.provider.clone();
            let id_cl = spec.model_id.clone();
            let lvl_cl = lvl.clone();
            thinking_row = thinking_row.child(choice_pill(
                format!("settings-dm-think-{lvl}"),
                &lvl,
                active,
                k,
                t,
                move |st: &mut DesktopState| {
                    apply_default_model(st, prov_cl.clone(), id_cl.clone(), lvl_cl.clone());
                },
            ));
        }
        controls = controls.child(thinking_row);
    }

    let query = s.settings_ws.default_model_filter.text.trim();
    let mut providers: Vec<String> = Vec::new();
    let mut favorite_matches: Vec<&ModelSummary> = Vec::new();
    let mut filtered_models: Vec<&ModelSummary> = Vec::new();
    for m in &s.app.models {
        if matches_model_query(m, query) {
            let fav_key = format!("{}/{}", m.provider, m.id);
            if s.app.favorite_models.contains(&fav_key) {
                favorite_matches.push(m);
            }
            if !providers.iter().any(|p| p == &m.provider) {
                providers.push(m.provider.clone());
            }
            filtered_models.push(m);
        }
    }

    let mut list_inner = col().w_full().min_w(0.0).px(2.0).py(4.0).gap(12.0);
    let mut estimated_h = 24.0_f32;
    if filtered_models.is_empty() {
        let empty_msg = if s.app.models.is_empty() {
            "No models are available. Add a provider first.".to_string()
        } else {
            format!("No model matches “{query}”.")
        };
        list_inner = list_inner.child(
            col().w_full().min_w(0.0).py(24.0).center().child(
                text(empty_msg)
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        );
        estimated_h = 96.0;
    } else {
        if !favorite_matches.is_empty() {
            let mut fav_group = col().w_full().min_w(0.0).gap(6.0).child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(5.0)
                    .px(6.0)
                    .child(icons::svg(&icons::STAR, 12.0, t.warn).a11y_hidden())
                    .child(
                        text(format!("FAVORITES ({})", favorite_matches.len()))
                            .font(k.ty.small_medium)
                            .color(t.warn)
                            .truncate(),
                    ),
            );
            for m in &favorite_matches {
                let is_current =
                    chosen.is_some_and(|c| c.provider == m.provider && c.model_id == m.id);
                fav_group = fav_group.child(render_default_model_row(
                    "fav",
                    m,
                    is_current,
                    &fallback_thinking,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(fav_group);
            estimated_h += 24.0 + favorite_matches.len() as f32 * 62.0;
        }

        for provider in providers {
            let mut group = col().w_full().min_w(0.0).gap(6.0).child(
                text(provider.to_uppercase())
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .px(6.0)
                    .truncate(),
            );
            let mut rows_here = 0usize;
            for m in filtered_models.iter().filter(|m| m.provider == provider) {
                let is_current =
                    chosen.is_some_and(|c| c.provider == m.provider && c.model_id == m.id);
                group = group.child(render_default_model_row(
                    "all",
                    m,
                    is_current,
                    &fallback_thinking,
                    k,
                    t,
                ));
                rows_here += 1;
            }
            estimated_h += 28.0 + rows_here as f32 * 62.0;
            list_inner = list_inner.child(group);
        }
    }
    let list_height = estimated_h.clamp(112.0, 300.0);

    let footer_note = if chosen.is_some() {
        "Overrides project defaults for new sessions. Existing sessions are unchanged."
    } else {
        "No default set: falls back to project default, last picked, then Pi's global default."
    };
    let done_body = row()
        .key("settings-default-model-close-picker")
        .min_h(36.0)
        .px(13.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .motion(crate::ui::motion::control())
        .hover_fill(t.brand_fill_hover)
        .press_fill(t.brand_fill_pressed)
        .child(text("Close picker").font(k.ty.ui_medium).color(t.brand_fill_ink));
    let done = crate::ui::sheets_settings::widgets::sheet_button_tx(
        done_body,
        "Close picker",
        false,
        k,
        close_default_model_picker,
    );
    let drawer_footer = row()
        .key("settings-default-model-footer")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .pt(8.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .sticky_bottom(0.0)
        .child(
            text(footer_note)
                .font(k.ty.caption())
                .color(t.muted)
                .flow()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(done);

    col()
        .key("settings-default-model-drawer")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .px(16.0)
        .py(14.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(controls)
        .child(
            col()
                .key("settings-default-model-scroll")
                .w_full()
                .min_w(0.0)
                .h(list_height)
                .shrink()
                .min_h(0.0)
                .radius(t.r_card)
                .fill(t.card_raised)
                .border(1.0, t.hair)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .pocket_scroll_bar(k),
        )
        .child(drawer_footer)
}

fn render_default_model_row(
    group_prefix: &str,
    m: &ModelSummary,
    is_current: bool,
    preferred_thinking: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let prov_cl = m.provider.clone();
    let id_cl = m.id.clone();
    let thinking_cl = pick_thinking_level_for_model(m, Some(preferred_thinking));

    let mut badges = row().gap(5.0).items_center();
    if m.context_window > 0 {
        badges = badges.child(badge_pill(
            &format_tokens(m.context_window),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    if m.reasoning {
        badges = badges.child(badge_pill("Reasoning", t.spark, t.card, k, t));
    }
    if m.images {
        badges = badges.child(badge_pill("Images", t.link, t.card, k, t));
    }
    if is_current {
        badges = badges.child(icons::svg(&icons::CHECK, 14.0, t.brand).a11y_hidden());
    }

    let display_name = if m.name.trim().is_empty() {
        m.id.as_str()
    } else {
        m.name.as_str()
    };

    let body = row()
        .key(format!(
            "settings-dm-row-{group_prefix}-{}-{}",
            m.provider, m.id
        ))
        .w_full()
        .min_w(0.0)
        .min_h(56.0)
        .px(12.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_row)
        .fill(if is_current {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if is_current {
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if is_current { t.brand_soft } else { k.c.hover })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(display_name)
                        .font(k.ty.ui_medium)
                        .color(if is_current { t.brand } else { t.text })
                        .truncate(),
                )
                .child(
                    text(&m.id)
                        .font(k.ty.mono)
                        .color(t.muted)
                        .truncate()
                        .a11y_hidden(),
                ),
        )
        .child(badges.a11y_hidden());
    sheet_toggle_inset(
        body,
        format!("{display_name} ({}/{})", m.provider, m.id),
        None,
        is_current,
        k,
        move |st: &mut DesktopState| {
            apply_default_model(st, prov_cl.clone(), id_cl.clone(), thinking_cl.clone());
        },
    )
}
