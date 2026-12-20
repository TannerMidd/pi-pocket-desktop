use std::cell::Cell;
use std::rc::Rc;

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
    badge_pill, choice_pill, compact_icon_btn, danger_icon_btn, format_tokens, primary_btn,
    secondary_icon_btn, section_card, sheet_button, sheet_toggle,
};

const DEFAULT_THINKING_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh"];

thread_local! {
    /// Whether the Server Settings "Default model" picker ("for default" mode) is open.
    static DEFAULT_MODEL_PICKER_OPEN: Cell<bool> = const { Cell::new(false) };
    static DEFAULT_MODEL_PICKER_GEN: Rc<Cell<u64>> = Rc::new(Cell::new(0));
}

pub(super) fn is_default_model_picker_open() -> bool {
    DEFAULT_MODEL_PICKER_GEN.with(rune::memo::track_generation);
    DEFAULT_MODEL_PICKER_OPEN.get()
}

pub(crate) fn set_default_model_picker_open(open: bool) {
    if DEFAULT_MODEL_PICKER_OPEN.replace(open) != open {
        DEFAULT_MODEL_PICKER_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    }
}

fn close_default_model_picker(st: &mut DesktopState) {
    set_default_model_picker_open(false);
    st.model_filter_edit.clear();
}

/// Formats `server.defaultModel` to match `web/sheets/model.js:33-49` and `web/sheets/menu.js:864-865`.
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

// --- Section 5: Default Model ---

pub(super) fn render_default_model(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let has_default_model = s.app.server_meta.default_model.is_some();
    let default_model_desc =
        default_model_label(s.app.server_meta.default_model.as_ref(), &s.app.models);

    let mut dm_actions = row().gap(8.0).items_center().child(secondary_icon_btn(
        "settings-default-model-picker",
        &icons::CPU,
        13.0,
        "Choose…",
        k,
        t,
        |st: &mut DesktopState| {
            st.model_filter_edit.clear();
            set_default_model_picker_open(true);
        },
    ));
    if has_default_model {
        dm_actions = dm_actions.child(danger_icon_btn(
            "settings-default-model-clear",
            &icons::TRASH,
            13.0,
            "Clear default",
            k,
            t,
            clear_default_model,
        ));
    }

    let dm_body = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(10.0)
        .flex_wrap()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Current Default").font(k.ty.small_medium).color(t.muted))
                .child(
                    text(default_model_desc)
                        .font(if has_default_model {
                            k.ty.ui_medium
                        } else {
                            k.ty.small
                        })
                        .color(if has_default_model { t.text } else { t.muted })
                        .truncate(),
                ),
        )
        .child(dm_actions);

    section_card(
        &icons::CPU,
        "Default Model",
        "Model assigned to newly created sessions.",
        dm_body,
        k,
        t,
    )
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

pub(super) fn render_default_model_picker(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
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

    let header = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().size(28.0, 28.0)
                .center()
                .radius(8.0)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.28))
                .child(icons::svg(&icons::CPU, 14.0, t.brand)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Default model")
                        .font(k.ty.body_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(
                    text("For new sessions")
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(compact_icon_btn(
            "settings-default-model-refresh",
            &icons::RELOAD,
            13.0,
            "Refresh models",
            k,
            t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::RefreshModels);
            },
        ))
        .child(sheet_button(
            row()
                .key("settings-default-model-close")
                .size(28.0, 28.0)
                .center()
                .radius(7.0)
                .hover_fill(k.c.hover)
                .help("Close")
                .child(icons::svg(&icons::CLOSE, 14.5, t.muted).a11y_hidden()),
            "Close",
            false,
            k,
            close_default_model_picker,
        ));

    let filter_input = TextInput::new(&s.model_filter_edit)
        .placeholder("Filter models or providers…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.model_filter_edit)
        .build(k);

    let mut controls = col()
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(10.0)
        .gap(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(filter_input);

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

        let mut thinking_row = row().w_full().gap(5.0).flex_wrap().items_center().child(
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

    let query = s.model_filter_edit.text.trim();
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

    let mut list_inner = col().w_full().min_w(0.0).padding(12.0).gap(12.0);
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
    } else {
        if !favorite_matches.is_empty() {
            let mut fav_group = col().w_full().min_w(0.0).gap(4.0).child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(5.0)
                    .px(6.0)
                    .child(icons::svg(&icons::STAR, 12.0, t.warn))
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
        }

        for provider in providers {
            let mut group = col().w_full().min_w(0.0).gap(4.0).child(
                text(provider.to_uppercase())
                    .font(k.ty.small_medium)
                    .color(t.faint)
                    .px(6.0)
                    .truncate(),
            );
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
            }
            list_inner = list_inner.child(group);
        }
    }

    let footer_note = if chosen.is_some() {
        "Overrides project defaults for new sessions. Existing sessions are unchanged."
    } else {
        "No default set: falls back to project default, last picked, then Pi's global default."
    };
    let mut footer_actions = row().gap(8.0).items_center();
    if chosen.is_some() {
        footer_actions = footer_actions.child(danger_icon_btn(
            "settings-default-model-modal-clear",
            &icons::TRASH,
            13.0,
            "Clear default",
            k,
            t,
            clear_default_model,
        ));
    }
    footer_actions = footer_actions.child(primary_btn(
        "settings-default-model-done",
        "Done",
        k,
        t,
        close_default_model_picker,
    ));

    let footer = row()
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(footer_note).font(k.ty.small).color(t.muted).flow()),
        )
        .child(footer_actions);

    let scroll_body = col()
        .key("settings-default-model-scroll")
        .w_full()
        .min_w(0.0)
        .h(360.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(controls)
        .child(scroll_body)
        .child(footer);

    let mut panel = card
        .key("settings-default-model-modal-panel")
        .role("dialog")
        .w_full()
        .max_h(620.0)
        .min_h(0.0)
        .shrink()
        .fill(t.card_raised)
        .radius(14.0)
        .border(1.0, t.hair_strong)
        .shadow(
            18.0,
            48.0,
            Color::BLACK.alpha(if t.is_light { 0.16 } else { 0.52 }),
        )
        .clip_rounded(14.0)
        .modal(true, close_default_model_picker);
    // X-202: when mounted inside Server Settings (`ActiveModal::Settings`), `settings-studio-stack`
    // already carries the T-74 composer fallback from `ui/mod.rs` — putting `COMPOSER_FOCUS` on
    // this inner modal would focus the workspace during `sync_requested_focus` while Settings stays
    // open, flipping `workspace_had_focus` to `true` and breaking Settings' own close fallback.
    // Attach the composer fallback here only when the picker is not nested inside Settings.
    if !s.workspace_had_focus
        && s.app.active_session.is_some()
        && s.app.active_modal != Some(pp_state::ActiveModal::Settings)
    {
        panel = panel.focus_return(crate::ui::COMPOSER_FOCUS);
    }

    let frame = col()
        .key("settings-default-model-modal-frame")
        .transition(rune::Transition::none())
        .w(600.0)
        .max_w_frac(0.92)
        .max_h_frac(0.90)
        .min_h(0.0)
        .shrink()
        .child(crate::ui::motion::panel(panel));

    let backdrop = col()
        .key("settings-default-model-modal-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(24.0)
        .center()
        .fill(t.desk.alpha(0.62))
        .child(frame);
    crate::ui::motion::backdrop(backdrop)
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
        .px(10.0)
        .py(7.0)
        .gap(10.0)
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
                        .color(t.faint)
                        .truncate()
                        .a11y_hidden(),
                ),
        )
        .child(badges.a11y_hidden());
    sheet_toggle(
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
