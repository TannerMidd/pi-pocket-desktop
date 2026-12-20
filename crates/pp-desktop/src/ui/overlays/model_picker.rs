use std::collections::HashSet;

use pp_protocol::types::{ModelRef, ModelSummary, UsageSnapshot};
use pp_state::AppAction;
use rune::{Color, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::apply_default_model;
use crate::ui::sheets_settings::widgets::{
    badge_pill, progress_bar, segmented_container, sheet_button, sheet_toggle, sheet_toggle_tx,
};

use super::THINKING_LEVELS;
use super::widgets::{format_context_window, push_modal};

// ---------------------------------------------------------------------------
// Model Picker Modal (P-154..P-160, X-06, SE-03)
// ---------------------------------------------------------------------------

const SCOPE_MODEL_PICKER: &str = "__overlay__:model_picker";
const KEY_SELECTED: &str = "selected";
const KEY_SHOW_ALL: &str = "show_all";
const KEY_FAVORITES_ONLY: &str = "favorites_only";

fn picker_selected(s: &DesktopState) -> usize {
    s.surface_pending
        .get(SCOPE_MODEL_PICKER)
        .and_then(|m| m.get(KEY_SELECTED))
        .and_then(serde_json::Value::as_u64)
        .map_or(0, |n| n as usize)
}

fn set_picker_selected(st: &mut DesktopState, idx: usize) {
    st.surface_pending
        .entry(SCOPE_MODEL_PICKER.to_string())
        .or_default()
        .insert(KEY_SELECTED.to_string(), serde_json::Value::from(idx as u64));
}

fn picker_show_all_override(s: &DesktopState) -> Option<bool> {
    s.surface_pending
        .get(SCOPE_MODEL_PICKER)
        .and_then(|m| m.get(KEY_SHOW_ALL))
        .and_then(serde_json::Value::as_bool)
}

fn set_picker_show_all(st: &mut DesktopState, show_all: bool) {
    st.surface_pending
        .entry(SCOPE_MODEL_PICKER.to_string())
        .or_default()
        .insert(KEY_SHOW_ALL.to_string(), serde_json::Value::from(show_all));
}

fn picker_favorites_only(s: &DesktopState) -> bool {
    s.surface_pending
        .get(SCOPE_MODEL_PICKER)
        .and_then(|m| m.get(KEY_FAVORITES_ONLY))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn set_picker_favorites_only(st: &mut DesktopState, favorites_only: bool) {
    st.surface_pending
        .entry(SCOPE_MODEL_PICKER.to_string())
        .or_default()
        .insert(
            KEY_FAVORITES_ONLY.to_string(),
            serde_json::Value::from(favorites_only),
        );
}

fn close_model_picker(st: &mut DesktopState) {
    st.surface_pending.remove(SCOPE_MODEL_PICKER);
    st.app.active_modal = None;
    st.overlay = None;
}

fn matches_model_query(m: &ModelSummary, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let haystack = format!("{}/{} {}", m.provider, m.id, m.name).to_ascii_lowercase();
    trimmed
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_ascii_lowercase()))
}

struct PickerEntry {
    provider: String,
    model_id: String,
    row_key: String,
}

struct PickerList {
    has_scoped: bool,
    show_all: bool,
    favorites_only: bool,
    providers: Vec<String>,
    favorite_matches: Vec<ModelSummary>,
    filtered_models: Vec<ModelSummary>,
    all_has_matches: bool,
    entries: Vec<PickerEntry>,
}

fn build_picker_list(s: &DesktopState) -> PickerList {
    let mut seen: HashSet<(&str, &str)> = HashSet::with_capacity(s.app.models.len());
    let mut unique_models: Vec<&ModelSummary> = Vec::with_capacity(s.app.models.len());
    for m in &s.app.models {
        if seen.insert((m.provider.as_str(), m.id.as_str())) {
            unique_models.push(m);
        }
    }

    let has_scoped = unique_models.iter().any(|m| m.scoped == Some(true));
    let query = s.model_filter_edit.text.trim();
    let favorites_only = picker_favorites_only(s);

    let show_all = if !has_scoped {
        true
    } else if let Some(explicit) = picker_show_all_override(s) {
        explicit
    } else {
        !query.is_empty()
            && !unique_models
                .iter()
                .any(|m| m.scoped == Some(true) && matches_model_query(m, query))
    };

    let is_fav = |m: &ModelSummary| {
        s.app
            .favorite_models
            .contains(&format!("{}/{}", m.provider, m.id))
    };

    let mut providers: Vec<String> = Vec::new();
    let mut favorite_matches: Vec<ModelSummary> = Vec::new();
    let mut filtered_models: Vec<ModelSummary> = Vec::new();

    for m in &unique_models {
        if !show_all && has_scoped && m.scoped != Some(true) {
            continue;
        }
        let fav = is_fav(m);
        if favorites_only && !fav {
            continue;
        }
        if !matches_model_query(m, query) {
            continue;
        }
        if fav {
            favorite_matches.push((*m).clone());
        }
        if !providers.iter().any(|p| p == &m.provider) {
            providers.push(m.provider.clone());
        }
        filtered_models.push((*m).clone());
    }

    let all_has_matches = !show_all
        && has_scoped
        && filtered_models.is_empty()
        && unique_models
            .iter()
            .any(|m| (!favorites_only || is_fav(m)) && matches_model_query(m, query));

    let mut entries: Vec<PickerEntry> = Vec::new();
    if favorites_only {
        for m in &favorite_matches {
            entries.push(PickerEntry {
                provider: m.provider.clone(),
                model_id: m.id.clone(),
                row_key: format!("model-row-fav-{}-{}", m.provider, m.id),
            });
        }
    } else {
        for m in &favorite_matches {
            entries.push(PickerEntry {
                provider: m.provider.clone(),
                model_id: m.id.clone(),
                row_key: format!("model-row-fav-{}-{}", m.provider, m.id),
            });
        }
        for provider in &providers {
            for m in filtered_models.iter().filter(|m| &m.provider == provider) {
                entries.push(PickerEntry {
                    provider: m.provider.clone(),
                    model_id: m.id.clone(),
                    row_key: format!("model-row-all-{}-{}", m.provider, m.id),
                });
            }
        }
    }

    PickerList {
        has_scoped,
        show_all,
        favorites_only,
        providers,
        favorite_matches,
        filtered_models,
        all_has_matches,
        entries,
    }
}

fn select_model(st: &mut DesktopState, provider: String, model_id: String) {
    if let Some(id) = st.app.active_session {
        st.dispatch(AppAction::Configure {
            id,
            model: Some(ModelRef { provider, model_id }),
            thinking_level: None,
            cwd: None,
        });
    }
    close_model_picker(st);
}

fn pick_selected_model(st: &mut DesktopState) {
    let list = build_picker_list(st);
    if list.entries.is_empty() {
        return;
    }
    let idx = picker_selected(st).min(list.entries.len() - 1);
    let chosen = &list.entries[idx];
    select_model(st, chosen.provider.clone(), chosen.model_id.clone());
}

fn move_picker_selection(st: &mut DesktopState, delta: isize, tx: &mut Tx) {
    let list = build_picker_list(st);
    let len = list.entries.len();
    if len == 0 {
        return;
    }
    let cur = picker_selected(st).min(len - 1);
    let next = if delta > 0 {
        (cur + 1) % len
    } else if cur == 0 {
        len - 1
    } else {
        cur - 1
    };
    set_picker_selected(st, next);
    tx.scroll_center(list.entries[next].row_key.clone());
}

fn resolve_thinking_levels(
    s: &DesktopState,
    current_model: Option<&ModelRef>,
    room_reasoning: Option<bool>,
    room_levels: Option<&[String]>,
) -> Option<Vec<String>> {
    let current_summary = current_model.and_then(|cm| {
        s.app
            .models
            .iter()
            .find(|m| m.provider == cm.provider && m.id == cm.model_id)
    });

    if let Some(m) = current_summary {
        if !m.reasoning {
            return None;
        }
        if !m.levels.is_empty() {
            return Some(m.levels.clone());
        }
        if let Some(lvls) = room_levels
            && !lvls.is_empty()
        {
            return Some(lvls.to_vec());
        }
        return Some(THINKING_LEVELS.iter().map(|s| (*s).to_string()).collect());
    }

    if room_reasoning == Some(true) {
        if let Some(lvls) = room_levels
            && !lvls.is_empty()
        {
            return Some(lvls.to_vec());
        }
        return Some(THINKING_LEVELS.iter().map(|s| (*s).to_string()).collect());
    }

    None
}

// ---------------------------------------------------------------------------
// Provider usage summary for the active session (P-159, mirrors web/usage.js)
// ---------------------------------------------------------------------------

use crate::ui::usage_view::{
    ProviderUsageState as UsageRowState, model_row_words, provider_display_name, provider_view,
    usage_server_now_ms, window_used_share,
};

struct UsageRowView {
    provider_name: String,
    state: UsageRowState,
    words: String,
    used_frac: Option<f32>,
}

fn resolve_provider_usage_at(
    snap: &UsageSnapshot,
    provider_id: &str,
    model_id: Option<&str>,
    now_ms: u64,
) -> Option<UsageRowView> {
    let prov = snap.providers.iter().find(|p| p.id == provider_id)?;
    let effective_now = if now_ms > 0 {
        now_ms
    } else {
        prov.as_of.unwrap_or(0)
    };
    let view = provider_view(prov, effective_now, model_id);
    let words = model_row_words(&view, effective_now);
    let used_frac = if matches!(view.state, UsageRowState::Ok | UsageRowState::Low) {
        view.window.and_then(window_used_share)
    } else {
        None
    };
    Some(UsageRowView {
        provider_name: provider_display_name(prov).to_string(),
        state: view.state,
        words,
        used_frac,
    })
}

#[cfg(test)]
fn resolve_provider_usage(
    snap: &UsageSnapshot,
    provider_id: &str,
    model_id: Option<&str>,
) -> Option<UsageRowView> {
    resolve_provider_usage_at(snap, provider_id, model_id, snap.at)
}

fn render_usage_row(view: &UsageRowView, k: &Kit, t: &PocketTokens) -> El {
    let (accent, words_color) = match view.state {
        UsageRowState::Limited => (t.err, t.err),
        UsageRowState::Low => (t.warn, t.warn),
        UsageRowState::Ok => (t.brand, t.text),
        UsageRowState::Reset | UsageRowState::NoData | UsageRowState::NotReported => {
            (t.muted, t.muted)
        }
    };

    let mut what = row().gap(6.0).items_center().fluid();
    if view.state == UsageRowState::Limited {
        what = what.child(icons::svg(&icons::CLOCK, 12.0, t.err).a11y_hidden());
    } else if view.state == UsageRowState::Low {
        what = what.child(icons::svg(&icons::ALERT, 12.0, t.warn).a11y_hidden());
    }
    if let Some(frac) = view.used_frac {
        what = what.child(
            el().key("model-picker-usage-meter")
                .w(44.0)
                .child(progress_bar(frac, 5.0, accent, t)),
        );
    }
    what = what.child(
        text(&view.words)
            .font(k.ty.small.mono())
            .color(words_color)
            .truncate(),
    );

    let body = row()
        .key("model-picker-usage-row")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .hover_fill(k.c.hover)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .help("Inspect all provider rate-limit windows and spend")
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(
                    text(&view.provider_name)
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .fluid()
                        .truncate(),
                )
                .child(what),
        )
        .child(
            row()
                .gap(3.0)
                .items_center()
                .child(text("All providers").font(k.ty.small).color(t.muted))
                .child(icons::svg(&icons::CHEVRON_RIGHT, 12.0, t.muted).a11y_hidden()),
        );

    sheet_button(
        body,
        format!("{} {} All providers", view.provider_name, view.words),
        false,
        k,
        |st: &mut DesktopState| {
            st.surface_pending.remove(SCOPE_MODEL_PICKER);
            st.overlay = None;
            st.run_named_action("usage-spend");
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn picker_segment_toggle(
    key: &str,
    label: &str,
    icon: Option<(&'static rune::Icon, Color)>,
    help: Option<&str>,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .min_h(24.0)
        .min_w(28.0)
        .px(9.0)
        .py(4.0)
        .gap(4.0)
        .center()
        .radius(t.r_row)
        .fill(if active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.5)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover });
    if let Some(tip) = help {
        body = body.help(tip);
    }
    if let Some((glyph, color)) = icon {
        body = body.child(icons::svg(glyph, 12.0, color).a11y_hidden());
    }
    body = body.child(
        text(label)
            .font(k.ty.small_medium)
            .color(if active { t.brand } else { t.muted }),
    );
    sheet_toggle_tx(body, label, None, active, k, move |st, tx| {
        on_toggle(st);
        tx.scroll_to_instant("model-picker-scroll", 0.0, 0.0);
    })
}

pub(crate) fn push_model_picker(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let active_cid = s.app.active_session;
    let room = s.app.active_room();
    let current_model = room.and_then(|r| r.agent.model.as_ref());
    let current_summary = current_model.and_then(|cm| {
        s.app
            .models
            .iter()
            .find(|m| m.provider == cm.provider && m.id == cm.model_id)
    });
    let current_thinking = room
        .map(|r| r.agent.thinking_level.as_str())
        .filter(|lvl| !lvl.is_empty())
        .unwrap_or("off");
    let default_model = s.app.server_meta.default_model.as_ref();
    let is_default_model = |provider: &str, model_id: &str| {
        default_model.is_some_and(|dm| dm.provider == provider && dm.model_id == model_id)
    };
    let default_thinking = default_model
        .and_then(|dm| dm.thinking_level.as_deref())
        .filter(|lvl| !lvl.is_empty())
        .unwrap_or("off");

    let header_subtitle = match room.and_then(|r| r.agent.model_name.as_deref()) {
        Some(name) if current_summary.is_some_and(|m| m.sign_in == Some(true)) => {
            format!("{name} (needs sign-in)")
        }
        Some(name) => name.to_string(),
        None => "Choose a model and thinking budget".to_string(),
    };

    let providers_btn = sheet_button(
        row()
            .key("model-picker-providers")
            .min_h(28.0)
            .px(9.0)
            .py(5.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .help("Manage API keys, OAuth sign-in, and custom providers")
            .child(icons::svg(&icons::KEY, 13.0, t.muted).a11y_hidden())
            .child(text("Providers…").font(k.ty.small_medium).color(t.brand)),
        "Providers…",
        false,
        k,
        |st: &mut DesktopState| {
            st.surface_pending.remove(SCOPE_MODEL_PICKER);
            st.overlay = None;
            st.run_named_action("providers");
        },
    );

    let refresh_btn = sheet_button(
        row()
            .key("model-picker-refresh")
            .size(28.0, 28.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .help("Refresh models")
            .child(icons::svg(&icons::RELOAD, 13.5, t.muted).a11y_hidden()),
        "Refresh models",
        false,
        k,
        |st: &mut DesktopState| {
            st.dispatch(AppAction::RefreshModels);
        },
    );

    let close_btn = sheet_button(
        row()
            .key("model-picker-close")
            .size(28.0, 28.0)
            .center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 14.0, t.muted).a11y_hidden()),
        "Close",
        false,
        k,
        close_model_picker,
    );

    let header = row()
        .key("model-picker-header")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::CPU, 14.5, t.brand).a11y_hidden()),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Model & Reasoning")
                        .font(k.ty.body_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(
                    text(header_subtitle)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(providers_btn)
        .child(refresh_btn)
        .child(close_btn);

    let list = build_picker_list(s);
    let active_idx = if list.entries.is_empty() {
        0
    } else {
        picker_selected(s).min(list.entries.len() - 1)
    };
    let highlighted_key = list.entries.get(active_idx).map(|e| e.row_key.as_str());

    let filter_input = TextInput::new(&s.model_filter_edit)
        .placeholder("Filter models or providers…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.model_filter_edit)
        .on_change(|st: &mut DesktopState, tx: &mut Tx| {
            set_picker_selected(st, 0);
            tx.scroll_to_instant("model-picker-scroll", 0.0, 0.0);
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            pick_selected_model(st);
        })
        .on_key_preview(|st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Tab if !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd => {
                let current = build_picker_list(st);
                if current.has_scoped {
                    set_picker_show_all(st, !current.show_all);
                    set_picker_selected(st, 0);
                    tx.scroll_to_instant("model-picker-scroll", 0.0, 0.0);
                    true
                } else {
                    false
                }
            }
            Key::Down if !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd => {
                move_picker_selection(st, 1, tx);
                true
            }
            Key::Up if !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd => {
                move_picker_selection(st, -1, tx);
                true
            }
            Key::Escape => {
                close_model_picker(st);
                true
            }
            _ => false,
        })
        .build(k);

    let mut controls = col()
        .key("model-picker-controls")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(el().key("model-picker-filter-wrap").w_full().min_w(0.0).child(filter_input));

    if list.has_scoped || !s.app.models.is_empty() {
        let mut filter_bar = row()
            .key("model-picker-filter-bar")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .justify_between();

        if list.has_scoped {
            let scoped_btn = picker_segment_toggle(
                "model-picker-scope-scoped",
                "Scoped",
                None,
                Some("Models from Pi's enabledModels setting (Tab to switch)"),
                !list.show_all,
                k,
                t,
                |st: &mut DesktopState| {
                    set_picker_show_all(st, false);
                    set_picker_selected(st, 0);
                },
            );
            let all_btn = picker_segment_toggle(
                "model-picker-scope-all",
                "All",
                None,
                Some("All models with a configured sign-in (Tab to switch)"),
                list.show_all,
                k,
                t,
                |st: &mut DesktopState| {
                    set_picker_show_all(st, true);
                    set_picker_selected(st, 0);
                },
            );
            filter_bar = filter_bar.child(
                row()
                    .key("model-picker-scope-wrap")
                    .gap(6.0)
                    .items_center()
                    .child(
                        segmented_container(t)
                            .key("model-picker-scope-group")
                            .child(scoped_btn)
                            .child(all_btn),
                    )
                    .child(text("Tab").font(k.ty.small.mono()).color(t.muted)),
            );
        }

        if !s.app.models.is_empty() {
            let all_models_btn = picker_segment_toggle(
                "model-picker-filter-all",
                "All models",
                None,
                None,
                !list.favorites_only,
                k,
                t,
                |st: &mut DesktopState| {
                    set_picker_favorites_only(st, false);
                    set_picker_selected(st, 0);
                },
            );
            let fav_btn = picker_segment_toggle(
                "model-picker-filter-favorites",
                "Favorites",
                Some((
                    &icons::STAR,
                    if list.favorites_only { t.brand } else { t.warn },
                )),
                None,
                list.favorites_only,
                k,
                t,
                |st: &mut DesktopState| {
                    set_picker_favorites_only(st, true);
                    set_picker_selected(st, 0);
                },
            );
            filter_bar = filter_bar.child(
                segmented_container(t)
                    .key("model-picker-favorites-filter")
                    .child(all_models_btn)
                    .child(fav_btn),
            );
        }

        controls = controls.child(filter_bar);
    }

    let supported_levels = resolve_thinking_levels(
        s,
        current_model,
        room.and_then(|r| r.agent.reasoning),
        room.and_then(|r| r.agent.levels.as_deref()),
    );
    if let Some(levels) = supported_levels {
        let mut thinking_row = row()
            .key("model-picker-thinking-row")
            .w_full()
            .gap(5.0)
            .flex_wrap()
            .items_center()
            .child(
                text("Thinking")
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .pr(4.0),
            );
        for lvl in levels {
            let active = current_thinking.eq_ignore_ascii_case(&lvl);
            let lvl_cl = lvl.clone();
            let pill_body = row()
                .key(format!("think-lvl-{lvl}"))
                .min_h(24.0)
                .min_w(28.0)
                .px(9.0)
                .py(4.0)
                .center()
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if active {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(
                    text(&lvl)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                );
            thinking_row = thinking_row.child(sheet_toggle(
                pill_body,
                lvl,
                None,
                active,
                k,
                move |st: &mut DesktopState| {
                    if let Some(id) = active_cid {
                        st.dispatch(AppAction::Configure {
                            id,
                            model: None,
                            thinking_level: Some(lvl_cl.clone()),
                            cwd: None,
                        });
                    }
                },
            ));
        }
        controls = controls.child(thinking_row);
    }

    let query_trimmed = s.model_filter_edit.text.trim();
    let mut list_inner = col()
        .key("model-picker-list")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(12.0);
    if list.entries.is_empty() {
        let empty_msg = if s.app.models.is_empty() {
            "No models are available. Add a provider first.".to_string()
        } else if list.favorites_only && query_trimmed.is_empty() {
            if s.app.favorite_models.is_empty() {
                "No favorite models yet. Click a star to add one.".to_string()
            } else {
                "No favorites in this model scope.".to_string()
            }
        } else if query_trimmed.is_empty() {
            "No models in this scope.".to_string()
        } else {
            format!("No model matches “{query_trimmed}”.")
        };

        let mut empty_col = col()
            .key("model-picker-empty")
            .w_full()
            .min_w(0.0)
            .py(24.0)
            .gap(10.0)
            .center()
            .child(text(empty_msg).font(k.ty.small).color(t.muted).flow());

        if list.all_has_matches {
            let show_all_btn = sheet_button(
                row()
                    .key("model-picker-show-all-empty")
                    .min_h(28.0)
                    .px(11.0)
                    .py(5.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .hover_fill(k.c.hover)
                    .child(text("Show all models").font(k.ty.small_medium).color(t.text)),
                "Show all models",
                false,
                k,
                |st: &mut DesktopState| {
                    set_picker_show_all(st, true);
                    set_picker_selected(st, 0);
                },
            );
            empty_col = empty_col.child(show_all_btn);
        }
        list_inner = list_inner.child(empty_col);
    } else if list.favorites_only {
        let mut fav_group = col()
            .key("model-group-favorites")
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(
                row()
                    .key("model-group-favorites-head")
                    .items_center()
                    .gap(5.0)
                    .px(6.0)
                    .child(icons::svg(&icons::STAR, 12.0, t.warn).a11y_hidden())
                    .child(
                        text(format!("FAVORITES ({})", list.favorite_matches.len()))
                            .font(k.ty.small_medium)
                            .color(t.warn),
                    ),
            );
        for m in &list.favorite_matches {
            let row_key = format!("model-row-fav-{}-{}", m.provider, m.id);
            let flags = ModelRowFlags {
                active: current_model
                    .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id),
                highlighted: highlighted_key == Some(row_key.as_str()),
                default: is_default_model(&m.provider, &m.id),
                favorite: true,
                needs_sign_in: m.sign_in == Some(true),
            };
            fav_group = fav_group.child(render_model_row("fav", m, flags, k, t));
        }
        list_inner = list_inner.child(fav_group);
    } else {
        if !list.favorite_matches.is_empty() {
            let mut fav_group = col()
                .key("model-group-favorites")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    row()
                        .key("model-group-favorites-head")
                        .items_center()
                        .gap(5.0)
                        .px(6.0)
                        .child(icons::svg(&icons::STAR, 12.0, t.warn).a11y_hidden())
                        .child(
                            text(format!("FAVORITES ({})", list.favorite_matches.len()))
                                .font(k.ty.small_medium)
                                .color(t.warn),
                        ),
                );
            for m in &list.favorite_matches {
                let row_key = format!("model-row-fav-{}-{}", m.provider, m.id);
                let flags = ModelRowFlags {
                    active: current_model
                        .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id),
                    highlighted: highlighted_key == Some(row_key.as_str()),
                    default: is_default_model(&m.provider, &m.id),
                    favorite: true,
                    needs_sign_in: m.sign_in == Some(true),
                };
                fav_group = fav_group.child(render_model_row("fav", m, flags, k, t));
            }
            list_inner = list_inner.child(fav_group);
        }

        for provider in &list.providers {
            let mut group = col()
                .key(format!("model-group-{provider}"))
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(provider.to_uppercase())
                        .font(k.ty.small_medium)
                        .color(t.muted)
                        .px(6.0)
                        .truncate(),
                );

            for m in list
                .filtered_models
                .iter()
                .filter(|m| &m.provider == provider)
            {
                let row_key = format!("model-row-all-{}-{}", m.provider, m.id);
                let flags = ModelRowFlags {
                    active: current_model
                        .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id),
                    highlighted: highlighted_key == Some(row_key.as_str()),
                    default: is_default_model(&m.provider, &m.id),
                    favorite: s
                        .app
                        .favorite_models
                        .contains(&format!("{}/{}", m.provider, m.id)),
                    needs_sign_in: m.sign_in == Some(true),
                };
                group = group.child(render_model_row("all", m, flags, k, t));
            }
            list_inner = list_inner.child(group);
        }
    }

    let mut card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header);
    if let Some(cm) = current_model
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::Usage,
        )
    {
        // Reserve one scaled line and the row padding before the provider snapshot arrives.
        let line = k.ty.small.line_px().max(k.ty.small_medium.line_px()).max(12.0).ceil();
        let view = s.app.usage_snapshot.as_ref().and_then(|snap| {
            let now_ms = usage_server_now_ms(s, snap);
            resolve_provider_usage_at(snap, &cm.provider, Some(&cm.model_id), now_ms)
        });
        let slot = match view {
            Some(view) => render_usage_row(&view, k, t),
            None => el().w_full().a11y_hidden(),
        };
        card = card.child(slot.min_h(line + 16.0));
    }
    card = card.child(controls).child(
        col()
            .key("model-picker-scroll")
            .instant_changes()
            .w_full()
            .h(380.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list_inner)
            .pocket_scroll_bar(k),
    );

    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
    if is_owner
        && let Some(cm) = current_model
        && s.app
            .models
            .iter()
            .any(|m| m.provider == cm.provider && m.id == cm.model_id)
    {
        let session_is_default = is_default_model(&cm.provider, &cm.model_id)
            && default_thinking.eq_ignore_ascii_case(current_thinking);

        let footer_content = if session_is_default {
            row()
                .key("model-picker-default-mark")
                .min_h(32.0)
                .items_center()
                .gap(5.0)
                .child(icons::svg(&icons::CHECK, 13.0, t.ok).a11y_hidden())
                .child(text("Default").font(k.ty.small_medium).color(t.ok))
        } else {
            let prov = cm.provider.clone();
            let model_id = cm.model_id.clone();
            let thinking = current_thinking.to_string();
            let body = row()
                .key("model-picker-make-default")
                .help("New sessions start with this model and thinking level")
                .min_h(32.0)
                .px(10.0)
                .py(6.0)
                .items_center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .child(text("Make default").font(k.ty.small_medium).color(t.brand));
            sheet_button(body, "Make default", false, k, move |st: &mut DesktopState| {
                apply_default_model(st, prov.clone(), model_id.clone(), thinking.clone());
            })
        };

        card = card.child(
            row()
                .key("model-picker-default-footer")
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(6.0)
                .items_center()
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(footer_content),
        );
    }

    push_modal(
        overlays,
        "model-picker",
        600.0,
        620.0,
        false,
        t,
        card,
        close_model_picker,
    );
}

#[derive(Clone, Copy)]
struct ModelRowFlags {
    active: bool,
    highlighted: bool,
    default: bool,
    favorite: bool,
    needs_sign_in: bool,
}

fn render_model_row(
    group_prefix: &str,
    m: &ModelSummary,
    flags: ModelRowFlags,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_active = flags.active;
    let is_highlighted = flags.highlighted;
    let is_default = flags.default;
    let is_fav = flags.favorite;
    let needs_sign_in = flags.needs_sign_in;
    let prov_cl = m.provider.clone();
    let id_cl = m.id.clone();
    let fav_key = format!("{}/{}", m.provider, m.id);
    let sub_label = if is_default {
        format!("{} · default", m.id)
    } else {
        m.id.clone()
    };

    let mut description = format!("Model ID: {}", m.id);
    if is_default {
        description.push_str(", default");
    }
    if is_active {
        description.push_str(", active");
    }
    let mut badges = row().gap(5.0).items_center();
    if m.context_window > 0 {
        let context = format_context_window(m.context_window);
        description.push_str(&format!(", {context} context window"));
        badges = badges.child(badge_pill(&context, t.muted, t.card, k, t));
    }
    if m.reasoning {
        description.push_str(", Reasoning");
        badges = badges.child(badge_pill("Reasoning", t.spark, t.card, k, t));
    }
    if m.images {
        description.push_str(", Images");
        badges = badges.child(badge_pill("Images", t.link, t.card, k, t));
    }
    if is_active {
        badges = badges.child(icons::svg(&icons::CHECK, 14.0, t.brand).a11y_hidden());
    }

    let star_label = if is_fav {
        format!("Unstar {}", m.name)
    } else {
        format!("Star {}", m.name)
    };
    let star_btn = sheet_toggle(
        row()
            .key(format!("model-star-{group_prefix}-{}-{}", m.provider, m.id))
            .size(26.0, 26.0)
            .center()
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .help(if is_fav {
                "Remove from favorites"
            } else {
                "Add to favorites"
            })
            .child(
                icons::svg(
                    &icons::STAR,
                    13.5,
                    if is_fav { t.warn } else { t.faint },
                )
                .a11y_hidden(),
            ),
        star_label,
        None,
        is_fav,
        k,
        move |st: &mut DesktopState| {
            if !st.app.favorite_models.remove(&fav_key) {
                st.app.favorite_models.insert(fav_key.clone());
            } else if picker_favorites_only(st) && st.app.favorite_models.is_empty() {
                set_picker_favorites_only(st, false);
                set_picker_selected(st, 0);
            }
            st.save_prefs();
        },
    );

    let mut sub_row = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .a11y_hidden()
        .child(
            text(sub_label)
                .font(k.ty.mono)
                .color(t.muted)
                .fluid()
                .truncate(),
        );
    if needs_sign_in {
        sub_row = sub_row.child(
            text("(needs sign-in)")
                .font(k.ty.small_medium)
                .color(t.warn),
        );
    }

    let select_label = if needs_sign_in {
        format!("{}, {} (needs sign-in)", m.name, m.provider)
    } else {
        format!("{}, {}", m.name, m.provider)
    };
    let select_area = sheet_button(
        row()
            .key(format!(
                "model-select-{group_prefix}-{}-{}",
                m.provider, m.id
            ))
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .py(7.0)
            .gap(10.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(if is_active { t.brand_soft } else { k.c.hover })
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        text(&m.name)
                            .font(k.ty.ui_medium)
                            .color(if is_active { t.brand } else { t.text })
                            .truncate(),
                    )
                    .child(sub_row),
            )
            .child(badges.a11y_hidden()),
        select_label,
        false,
        k,
        move |st: &mut DesktopState| {
            select_model(st, prov_cl.clone(), id_cl.clone());
        },
    )
    .description(description);

    let (row_fill, row_border) = if is_active {
        (t.brand_soft, t.brand.alpha(0.42))
    } else if is_highlighted {
        (k.c.hover, t.hair_strong)
    } else {
        (Color::TRANSPARENT, Color::TRANSPARENT)
    };

    row()
        .key(format!("model-row-{group_prefix}-{}-{}", m.provider, m.id))
        .w_full()
        .min_w(0.0)
        .px(4.0)
        .py(1.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_row)
        .fill(row_fill)
        .border(1.0, row_border)
        .child(star_btn)
        .child(select_area)
}

#[cfg(test)]
mod t55_tests {
    use pp_protocol::types::{DefaultModelSpec, ModelRef, ModelSummary};
    use pp_state::{ActiveModal, AppAction};
    use rune::{ElementInfo, Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn model_picker_state(
        role: &str,
        session_model: (&str, &str),
        session_thinking: &str,
        default_model: Option<(&str, &str, Option<&str>)>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = role.to_string();
        st.app.active_modal = Some(ActiveModal::ModelPicker);
        st.app.favorite_models.clear();
        st.app.models = vec![
            ModelSummary {
                provider: "faux".into(),
                id: "faux-1".into(),
                name: "faux-1".into(),
                context_window: 128_000,
                reasoning: true,
                images: true,
                levels: vec![
                    "off".into(),
                    "minimal".into(),
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                ],
                scoped: Some(true),
                sign_in: None,
            },
            ModelSummary {
                provider: "faux".into(),
                id: "faux-2".into(),
                name: "faux-2".into(),
                context_window: 128_000,
                reasoning: true,
                images: false,
                levels: vec!["off".into(), "medium".into(), "high".into()],
                scoped: Some(true),
                sign_in: None,
            },
        ];
        st.app.server_meta.default_model = default_model.map(|(p, id, tl)| DefaultModelSpec {
            provider: p.to_string(),
            model_id: id.to_string(),
            thinking_level: tl.map(str::to_string),
        });
        let cid = st.app.active_session.expect("chat scene active session");
        let room = st.app.rooms.get_mut(&cid).expect("active room");
        room.agent.model = Some(ModelRef {
            provider: session_model.0.to_string(),
            model_id: session_model.1.to_string(),
        });
        room.agent.model_name = Some(session_model.1.to_string());
        room.agent.thinking_level = session_thinking.to_string();
        (st, rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn find_by_key(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn texts_under_key(rt: &Runtime<DesktopState>, key: &str) -> Vec<String> {
        let Some(root) = find_by_key(rt, key) else {
            return Vec::new();
        };
        let prefix = format!("{}/", root.path);
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && (e.path == root.path || e.path.starts_with(&prefix)))
            .filter_map(|e| e.text)
            .collect()
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn model_buttons_describe_ids_status_and_visible_capabilities() {
        let (mut st, _rx) = model_picker_state(
            "owner",
            ("faux", "faux-1"),
            "medium",
            Some(("faux", "faux-2", Some("medium"))),
        );
        st.app.models[0].name = "First".into();
        let rt = run(st, VIEW);
        let tree = rt.accessibility_tree();
        for (label, description) in [
            (
                "First, faux",
                "Model ID: faux-1, active, 128k context window, Reasoning, Images",
            ),
            (
                "faux-2, faux",
                "Model ID: faux-2, default, 128k context window, Reasoning",
            ),
        ] {
            assert!(
                tree.nodes.iter().any(|(_, node)| {
                    node.label() == Some(label) && node.description() == Some(description)
                }),
                "missing description for {label}"
            );
        }
    }

    #[test]
    fn t55_default_model_row_ends_with_default_badge() {
        let (mut st, _rx) = model_picker_state(
            "owner",
            ("faux", "faux-1"),
            "medium",
            Some(("faux", "faux-2", Some("medium"))),
        );
        st.app.favorite_models.insert("faux/faux-2".into());
        let rt = run(st, VIEW);

        let all_default_texts = texts_under_key(&rt, "model-row-all-faux-faux-2");
        assert!(
            all_default_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: default model row must have text ending with '· default', got {all_default_texts:?}"
        );

        let fav_default_texts = texts_under_key(&rt, "model-row-fav-faux-faux-2");
        assert!(
            fav_default_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: starred default model row must also end with '· default', got {fav_default_texts:?}"
        );

        let other_texts = texts_under_key(&rt, "model-row-all-faux-faux-1");
        assert!(
            !other_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: non-default model row must not show '· default', got {other_texts:?}"
        );

        assert_no_horizontal_overflow(&rt, "model-picker-panel", "SE-03 default badge layout");
    }

    #[test]
    fn t55_owner_make_default_dispatches_and_switches_to_default_mark() {
        let (st, mut rx) = model_picker_state(
            "owner",
            ("faux", "faux-1"),
            "medium",
            Some(("faux", "faux-2", Some("medium"))),
        );
        let mut rt = run(st, VIEW);

        assert!(
            find_by_key(&rt, "model-picker-default-footer").is_some(),
            "SE-03: owner must see default footer row"
        );
        let btn = find_by_key(&rt, "model-picker-make-default")
            .expect("SE-03: owner whose current model is not default must see Make default button");
        assert_eq!(
            btn.role, "button",
            "SE-03: Make default control must have button role"
        );
        assert!(
            btn.focusable,
            "SE-03: Make default button must be focusable"
        );
        assert_eq!(
            btn.help.as_deref(),
            Some("New sessions start with this model and thinking level"),
            "SE-03: Make default button must have expected tooltip"
        );
        let btn_texts = texts_under_key(&rt, "model-picker-make-default");
        assert!(
            btn_texts.iter().any(|t| t == "Make default"),
            "SE-03: Make default button text missing, got {btn_texts:?}"
        );
        for issue in rt.a11y_audit() {
            assert!(
                issue.key.as_deref() != Some("model-picker-make-default")
                    && !issue.detail.contains("\"Make default\""),
                "SE-03: Make default button must have no a11y issue, got {:?} {}",
                issue.rule,
                issue.detail
            );
        }
        assert!(
            find_by_key(&rt, "model-picker-default-mark").is_none(),
            "SE-03: Default mark must not show while session differs from default"
        );

        // Press Make default -> dispatches UpdateServerSetting defaultModel for current model+level
        rt.click("model-picker-make-default");
        settle(&mut rt, 4.0);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel"
                        && value == &json!({
                            "provider": "faux",
                            "modelId": "faux-1",
                            "thinkingLevel": "medium"
                        })
            )),
            "SE-03: pressing Make default must dispatch UpdateServerSetting defaultModel, got {cmds:?}"
        );

        assert_eq!(
            rt.state.app.server_meta.default_model.as_ref().map(|d| (
                d.provider.as_str(),
                d.model_id.as_str(),
                d.thinking_level.as_deref()
            )),
            Some(("faux", "faux-1", Some("medium"))),
            "SE-03: local server_meta.default_model must update immediately"
        );
        assert!(
            find_by_key(&rt, "model-picker-make-default").is_none(),
            "SE-03: Make default button must turn into Default mark after setting default"
        );
        let mark_texts = texts_under_key(&rt, "model-picker-default-mark");
        assert!(
            mark_texts.iter().any(|t| t == "Default"),
            "SE-03: footer must show Default mark once current model and level match default, got {mark_texts:?}"
        );
        let new_default_texts = texts_under_key(&rt, "model-row-all-faux-faux-1");
        assert!(
            new_default_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: newly defaulted model row must end with '· default', got {new_default_texts:?}"
        );

        assert_no_horizontal_overflow(&rt, "model-picker-panel", "SE-03 after Make default");
    }

    #[test]
    fn t55_owner_same_model_different_thinking_shows_make_default() {
        let (st, mut rx) = model_picker_state(
            "owner",
            ("faux", "faux-1"),
            "high",
            Some(("faux", "faux-1", Some("medium"))),
        );
        let mut rt = run(st, VIEW);

        let row_texts = texts_under_key(&rt, "model-row-all-faux-faux-1");
        assert!(
            row_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: default model row still shows '· default' even when session thinking level differs"
        );
        assert!(
            find_by_key(&rt, "model-picker-make-default").is_some(),
            "SE-03: Make default must show when thinking level differs from default"
        );

        rt.click("model-picker-make-default");
        settle(&mut rt, 4.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel"
                        && value == &json!({
                            "provider": "faux",
                            "modelId": "faux-1",
                            "thinkingLevel": "high"
                        })
            )),
            "SE-03: Make default must send the session's current thinking level, got {cmds:?}"
        );
        assert!(find_by_key(&rt, "model-picker-default-mark").is_some());
    }

    #[test]
    fn t55_non_owner_has_no_default_footer() {
        for role in ["member", "viewer", ""] {
            let (st, _rx) = model_picker_state(
                role,
                ("faux", "faux-1"),
                "medium",
                Some(("faux", "faux-2", Some("medium"))),
            );
            let rt = run(st, VIEW);

            let default_texts = texts_under_key(&rt, "model-row-all-faux-faux-2");
            assert!(
                default_texts.iter().any(|t| t.ends_with("· default")),
                "SE-03 ({role:?}): non-owner still sees '· default' badge on default model row"
            );
            assert!(
                find_by_key(&rt, "model-picker-default-footer").is_none(),
                "SE-03 ({role:?}): non-owner must not see default footer"
            );
            assert!(
                find_by_key(&rt, "model-picker-make-default").is_none(),
                "SE-03 ({role:?}): non-owner must not see Make default button"
            );
            assert!(
                find_by_key(&rt, "model-picker-default-mark").is_none(),
                "SE-03 ({role:?}): non-owner must not see Default mark"
            );
            assert!(
                !rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.text.as_deref() == Some("Make default")),
                "SE-03 ({role:?}): Make default text must not appear for non-owner"
            );
        }
    }

    #[test]
    fn t55_long_default_model_id_does_not_overflow() {
        let long_id = "extremely-long-enterprise-model-identifier-without-any-spaces-v99-preview";
        for viewport in [(1280.0, 800.0), (800.0, 600.0)] {
            let (mut st, _rx) = model_picker_state(
                "owner",
                ("enterprise-provider", long_id),
                "medium",
                Some(("enterprise-provider", long_id, Some("low"))),
            );
            st.app.models.push(ModelSummary {
                provider: "enterprise-provider".into(),
                id: long_id.into(),
                name: "Extremely Long Enterprise Model Name That Must Truncate Cleanly".into(),
                context_window: 1_000_000,
                reasoning: true,
                images: true,
                levels: vec!["off".into(), "low".into(), "medium".into()],
                scoped: Some(true),
                sign_in: None,
            });
            let rt = run(st, viewport);
            assert_no_horizontal_overflow(
                &rt,
                "model-picker-panel",
                &format!("SE-03 long default model at {viewport:?}"),
            );
        }
    }
}

#[cfg(test)]
mod b225a_tests {
    use pp_protocol::types::{
        DefaultModelSpec, ModelRef, ModelSummary, UsageProvider, UsageSnapshot, UsageWindow,
    };
    use pp_state::{ActiveModal, AppAction};
    use rune::{Color, ElementInfo, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn model(
        provider: &str,
        id: &str,
        name: &str,
        reasoning: bool,
        levels: &[&str],
        scoped: Option<bool>,
        sign_in: Option<bool>,
    ) -> ModelSummary {
        ModelSummary {
            provider: provider.into(),
            id: id.into(),
            name: name.into(),
            context_window: 128_000,
            reasoning,
            images: true,
            levels: levels.iter().map(|s| (*s).to_string()).collect(),
            scoped,
            sign_in,
        }
    }

    fn base_picker_state(
        models: Vec<ModelSummary>,
        current: (&str, &str),
        thinking: &str,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".to_string();
        st.app.active_modal = Some(ActiveModal::ModelPicker);
        st.app.favorite_models.clear();
        st.app.usage_snapshot = None;
        st.app.models = models;
        let cid = st.app.active_session.expect("chat scene active session");
        let room = st.app.rooms.get_mut(&cid).expect("active room");
        room.agent.model = Some(ModelRef {
            provider: current.0.to_string(),
            model_id: current.1.to_string(),
        });
        room.agent.model_name = Some(current.1.to_string());
        room.agent.thinking_level = thinking.to_string();
        (st, rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        rt.key(KeyEvent { key, mods });
        *clock += 0.1;
        rt.frame(*clock);
        *clock += 0.1;
        rt.frame(*clock);
    }

    fn find_by_key(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn texts_under_key(rt: &Runtime<DesktopState>, key: &str) -> Vec<String> {
        let Some(root) = find_by_key(rt, key) else {
            return Vec::new();
        };
        let prefix = format!("{}/", root.path);
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && (e.path == root.path || e.path.starts_with(&prefix)))
            .filter_map(|e| e.text)
            .collect()
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    #[test]
    fn b225a_p154_non_reasoning_hides_levels_and_reasoning_shows_only_supported() {
        // Non-reasoning model: must show NO level row even if room.agent.reasoning was stale Some(true).
        let (mut st, _rx) = base_picker_state(
            vec![
                model("faux", "plain-1", "Plain 1", false, &[], Some(true), None),
                model(
                    "faux",
                    "think-1",
                    "Think 1",
                    true,
                    &["off", "low", "high"],
                    Some(true),
                    None,
                ),
            ],
            ("faux", "plain-1"),
            "off",
        );
        let cid = st.app.active_session.unwrap();
        st.app.rooms.get_mut(&cid).unwrap().agent.reasoning = Some(true);
        let rt = run(st, VIEW);

        let think_keys: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .filter(|k| k.starts_with("think-lvl-"))
            .collect();
        assert!(
            think_keys.is_empty(),
            "P-154: model with reasoning: false must show no level choice, got {think_keys:?}"
        );
        assert!(
            !texts_under_key(&rt, "model-picker-panel")
                .iter()
                .any(|t| t == "Thinking"),
            "P-154: model with reasoning: false must hide Thinking row"
        );

        // Reasoning model with subset of levels: only supported levels show.
        let (st2, mut rx2) = base_picker_state(
            vec![model(
                "faux",
                "think-1",
                "Think 1",
                true,
                &["off", "low", "high"],
                Some(true),
                None,
            )],
            ("faux", "think-1"),
            "low",
        );
        let mut rt2 = run(st2, VIEW);
        for allowed in ["off", "low", "high"] {
            let key = format!("think-lvl-{allowed}");
            let el = find_by_key(&rt2, &key)
                .unwrap_or_else(|| panic!("P-154: expected supported level `{key}`"));
            assert_eq!(el.role, "button", "P-154: `{key}` must have button role");
            assert!(el.focusable, "P-154: `{key}` must be focusable");
        }
        for unsupported in ["minimal", "medium", "xhigh"] {
            let key = format!("think-lvl-{unsupported}");
            assert!(
                find_by_key(&rt2, &key).is_none(),
                "P-154: unsupported level `{key}` must not render"
            );
        }

        rt2.click("think-lvl-high");
        rt2.frame(3.0);
        let cmds = drain_cmds(&mut rx2);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::Configure {
                    thinking_level: Some(lvl),
                    ..
                }) if lvl == "high"
            )),
            "P-154: clicking supported level must dispatch Configure, got {cmds:?}"
        );
    }

    #[test]
    fn b225a_p155_p156_tab_switches_scoped_and_all_and_down_enter_picks_second_row() {
        let (st, mut rx) = base_picker_state(
            vec![
                model(
                    "faux",
                    "m1",
                    "Model One",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Model Two",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
                model(
                    "extra",
                    "m3",
                    "Model Three",
                    false,
                    &[],
                    Some(false),
                    None,
                ),
            ],
            ("faux", "m1"),
            "off",
        );
        let cid = st.app.active_session.unwrap();
        let mut rt = run(st, VIEW);
        let mut clock = 3.0;

        // Default is scoped: m1 and m2 shown, m3 hidden.
        let scope_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("model-") || k.starts_with("think-lvl-"))
            })
            .collect();
        assert!(
            scope_issues.is_empty(),
            "P-155: scoped model picker controls must pass a11y_audit, got {scope_issues:?}"
        );
        assert!(
            find_by_key(&rt, "model-row-all-faux-m1").is_some(),
            "P-155: scoped model m1 must show"
        );
        assert!(
            find_by_key(&rt, "model-row-all-faux-m2").is_some(),
            "P-155: scoped model m2 must show"
        );
        assert!(
            find_by_key(&rt, "model-row-all-extra-m3").is_none(),
            "P-155: unscoped model m3 must be hidden in scoped view"
        );

        let k = crate::theme_kit::build_kit_cached_for_state(&rt.state);
        let bg = k.ext::<crate::theme_kit::PocketTokens>().card_raised;
        for label in ["Tab", "FAUX"] {
            let fg = rt.elements().into_iter()
                .find(|e| e.text.as_deref() == Some(label))
                .unwrap().text_color.unwrap();
            assert!(crate::theme_kit::contrast_ratio(fg, bg) >= 4.5, "{label}");
        }

        // Tab switches from scoped -> all.
        press_key(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert!(
            find_by_key(&rt, "model-row-all-extra-m3").is_some(),
            "P-155: Tab must switch to all models and reveal m3"
        );

        // Tab switches back all -> scoped.
        press_key(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert!(
            find_by_key(&rt, "model-row-all-extra-m3").is_none(),
            "P-155: second Tab must switch back to scoped models"
        );

        // Down + Enter picks the second row (faux/m2) and closes the modal.
        press_key(&mut rt, Key::Down, Mods::NONE, &mut clock);
        press_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::Configure {
                    id,
                    model: Some(m),
                    thinking_level: None,
                    cwd: None,
                }) if *id == cid && m.provider == "faux" && m.model_id == "m2"
            )),
            "P-156: Down + Enter must pick second row faux/m2, got {cmds:?}"
        );
        assert_eq!(
            rt.state.app.active_modal, None,
            "P-156: Enter must close model picker"
        );

        // Re-open, press Escape -> closes without dispatching Configure.
        rt.update(|s, _| s.app.active_modal = Some(ActiveModal::ModelPicker));
        clock += 0.2;
        rt.frame(clock);
        press_key(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "P-156: Escape must close model picker"
        );
        assert!(
            drain_cmds(&mut rx).is_empty(),
            "P-156: Escape must not dispatch Configure"
        );
    }

    #[test]
    fn b225a_p157_hundred_models_all_reachable_by_scroll_no_duplicate_keys() {
        let mut models = Vec::with_capacity(100);
        for i in 0..100usize {
            let prov = format!("prov-{}", i / 25);
            let id = format!("model-{i:03}");
            let name = format!("Model {i:03}");
            models.push(model(&prov, &id, &name, i % 2 == 0, &["off", "high"], Some(false), None));
        }
        let (st, _rx) = base_picker_state(models, ("prov-0", "model-000"), "off");
        let mut rt = run(st, VIEW);

        let dupes = rt.duplicate_keys();
        assert!(
            dupes.is_empty(),
            "P-157: 100 models must have no repeating row keys, got {dupes:?}"
        );

        // Every single one of the 100 models must exist (no 60 cap).
        for i in 0..100usize {
            let prov = format!("prov-{}", i / 25);
            let key = format!("model-row-all-{prov}-model-{i:03}");
            assert!(
                find_by_key(&rt, &key).is_some(),
                "P-157: missing model row `{key}` (must not cap at 60)"
            );
        }

        let (_, max_y) = rt
            .scroll_max_f64("model-picker-scroll")
            .expect("P-157: model-picker-scroll must be a live scroll viewport");
        assert!(
            max_y > 100.0,
            "P-157: 100 models must overflow scroll viewport (max_y={max_y:.1})"
        );

        // Scroll to the bottom and verify the 100th row is inside the scroll viewport.
        rt.update(move |_, tx| tx.scroll_to_instant("model-picker-scroll", 0.0, max_y as f32));
        rt.frame(3.0);
        rt.frame(3.2);

        let scroll_rect = rect_of(&rt, "model-picker-scroll");
        let last_rect = rect_of(&rt, "model-row-all-prov-3-model-099");
        assert!(
            last_rect[1] >= scroll_rect[1] - 2.0
                && last_rect[1] + last_rect[3] <= scroll_rect[1] + scroll_rect[3] + 2.0,
            "P-157: 100th model row ({last_rect:?}) must be reachable inside scroll rect ({scroll_rect:?})"
        );

        assert_no_horizontal_overflow(&rt, "model-picker-panel", "P-157 100 models");

        // Favorites can still fill several screens. Reset the viewport with the selection.
        rt.update(|st, _| {
            for m in st.app.models.iter().take(40) {
                st.app.favorite_models.insert(format!("{}/{}", m.provider, m.id));
            }
        });
        rt.frame(3.5);
        rt.click("model-picker-filter-favorites");
        rt.frame(3.6);
        assert!(rt.scroll_max_f64("model-picker-scroll").unwrap().1 > 100.0);
        assert_eq!(rt.scroll_offset_f64("model-picker-scroll").unwrap().1, 0.0);
        assert!(!rt.elements().iter().any(|e| e.exiting
            && e.key.as_deref().is_some_and(|key| key.starts_with("model-group-"))));
    }

    #[test]
    fn b225a_p158_needs_sign_in_label_preserves_default_badge_and_fits() {
        let (mut st, _rx) = base_picker_state(
            vec![
                model(
                    "anthropic",
                    "claude-needs-auth",
                    "Claude Needs Auth",
                    true,
                    &["off", "high"],
                    Some(true),
                    Some(true),
                ),
                model(
                    "anthropic",
                    "claude-default-auth",
                    "Claude Default Auth",
                    true,
                    &["off", "high"],
                    Some(true),
                    Some(true),
                ),
                model(
                    "anthropic",
                    "claude-ready",
                    "Claude Ready",
                    true,
                    &["off", "high"],
                    Some(true),
                    Some(false),
                ),
            ],
            ("anthropic", "claude-needs-auth"),
            "high",
        );
        st.app.server_meta.default_model = Some(DefaultModelSpec {
            provider: "anthropic".into(),
            model_id: "claude-default-auth".into(),
            thinking_level: Some("high".into()),
        });
        let rt = run(st, VIEW);

        let needs_texts = texts_under_key(&rt, "model-row-all-anthropic-claude-needs-auth");
        assert!(
            needs_texts.iter().any(|t| t.contains("needs sign-in")),
            "P-158: sign_in model must show needs sign-in label, got {needs_texts:?}"
        );

        let both_texts = texts_under_key(&rt, "model-row-all-anthropic-claude-default-auth");
        assert!(
            both_texts.iter().any(|t| t.ends_with("· default")),
            "P-158/T-55: default model must keep '· default', got {both_texts:?}"
        );
        assert!(
            both_texts.iter().any(|t| t.contains("needs sign-in")),
            "P-158: default model needing sign-in must also show needs sign-in, got {both_texts:?}"
        );

        let ready_texts = texts_under_key(&rt, "model-row-all-anthropic-claude-ready");
        assert!(
            !ready_texts.iter().any(|t| t.contains("needs sign-in")),
            "P-158: signed-in model must not show needs sign-in, got {ready_texts:?}"
        );

        assert_no_horizontal_overflow(&rt, "model-picker-panel", "P-158 needs sign-in labels");
    }

    #[test]
    fn b225a_p159_usage_row_shows_provider_window_and_opens_usage_modal() {
        let (st, mut rx) = base_picker_state(
            vec![model(
                "faux",
                "m1",
                "Model One",
                true,
                &["off", "high"],
                Some(false),
                None,
            )],
            ("faux", "m1"),
            "off",
        );
        let snapshot = UsageSnapshot {
            at: 1_797_500_000_000,
            providers: vec![UsageProvider {
                id: "faux".into(),
                name: "Faux Cloud".into(),
                kind: "subscription".into(),
                status: "reported".into(),
                as_of: Some(1_797_500_000_000),
                refreshable: Some(true),
                windows: vec![
                    UsageWindow {
                        id: "5h".into(),
                        tag: "5h".into(),
                        label: "5-hour window".into(),
                        left: Some(41),
                        tiny: None,
                        detail: None,
                        reset_at: Some(1_797_510_000_000),
                        model: None,
                        state: "ok".into(),
                    },
                    UsageWindow {
                        id: "7d".into(),
                        tag: "7d".into(),
                        label: "7-day window".into(),
                        left: Some(80),
                        tiny: None,
                        detail: None,
                        reset_at: Some(1_797_900_000_000),
                        model: None,
                        state: "ok".into(),
                    },
                ],
                ..Default::default()
            }],
        };

        let mut rt = run(st, VIEW);
        assert!(find_by_key(&rt, "model-picker-usage-row").is_none());
        let controls = find_by_key(&rt, "model-picker-controls").unwrap().rect;
        rt.update(|s, _| s.app.usage_snapshot = Some(snapshot));
        rt.frame(0.0);
        rt.frame(0.6);
        assert_eq!(controls, find_by_key(&rt, "model-picker-controls").unwrap().rect);
        let row_btn = find_by_key(&rt, "model-picker-usage-row")
            .expect("P-159: usage row must render for session provider");
        assert_eq!(row_btn.role, "button", "P-159: usage row must have button role");
        assert!(row_btn.focusable, "P-159: usage row must be focusable");

        let usage_texts = texts_under_key(&rt, "model-picker-usage-row");
        assert!(
            usage_texts.iter().any(|t| t == "Faux Cloud"),
            "P-159: usage row must show provider name, got {usage_texts:?}"
        );
        assert!(
            usage_texts.iter().any(|t| t.contains("5h 59% used")),
            "P-159: usage row must show tightest window percent used, got {usage_texts:?}"
        );
        assert!(
            usage_texts.iter().any(|t| t == "All providers"),
            "P-159: usage row must show 'All providers', got {usage_texts:?}"
        );
        assert_no_horizontal_overflow(&rt, "model-picker-panel", "P-159 usage row");
        let usage_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("model-picker-usage-row"))
            .collect();
        assert!(
            usage_issues.is_empty(),
            "P-159: usage row must pass a11y_audit, got {usage_issues:?}"
        );

        // Verify limited, no-data, not-reported, and absent provider wording.
        let limited_snap = UsageSnapshot {
            at: 1_797_500_000_000,
            providers: vec![UsageProvider {
                id: "faux".into(),
                name: "Faux Cloud".into(),
                kind: "subscription".into(),
                status: "reported".into(),
                as_of: Some(1_797_500_000_000),
                refreshable: None,
                windows: vec![UsageWindow {
                    id: "5h".into(),
                    tag: "5h".into(),
                    label: "5-hour window".into(),
                    left: Some(0),
                    tiny: None,
                    detail: None,
                    reset_at: Some(1_797_500_000_000 + 72 * 60_000),
                    model: None,
                    state: "limited".into(),
                }],
                ..Default::default()
            }],
        };
        let limited_view = super::resolve_provider_usage(&limited_snap, "faux", Some("m1"))
            .expect("limited view");
        assert_eq!(limited_view.words, "Limited 1:12");

        let no_data_snap = UsageSnapshot {
            at: 1_797_500_000_000,
            providers: vec![UsageProvider {
                id: "faux".into(),
                name: "Faux Cloud".into(),
                status: "no-data".into(),
                ..Default::default()
            }],
        };
        assert_eq!(
            super::resolve_provider_usage(&no_data_snap, "faux", Some("m1"))
                .expect("no-data view")
                .words,
            "no usage yet"
        );

        let not_reported_snap = UsageSnapshot {
            at: 1_797_500_000_000,
            providers: vec![UsageProvider {
                id: "faux".into(),
                name: "Faux Cloud".into(),
                status: "not-reported".into(),
                ..Default::default()
            }],
        };
        assert_eq!(
            super::resolve_provider_usage(&not_reported_snap, "faux", Some("m1"))
                .expect("not-reported view")
                .words,
            "does not report usage"
        );
        assert!(
            super::resolve_provider_usage(&not_reported_snap, "other", Some("m1")).is_none(),
            "P-159: unlisted provider must produce no usage row"
        );

        // Active provider hold overrides no-data just like web/usage.js.
        let held_snap = UsageSnapshot {
            at: 1_797_500_000_000,
            providers: vec![UsageProvider {
                id: "faux".into(),
                name: "Faux Cloud".into(),
                kind: "subscription".into(),
                status: "no-data".into(),
                refreshable: Some(true),
                held: Some(pp_protocol::types::UsageHold {
                    until: 1_797_500_000_000 + 72 * 60_000,
                    reason: "Rate limit".into(),
                }),
                ..Default::default()
            }],
        };
        assert_eq!(
            super::resolve_provider_usage(&held_snap, "faux", Some("m1"))
                .expect("held view")
                .words,
            "Limited 1:12"
        );

        rt.click("model-picker-usage-row");
        rt.frame(3.0);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::UsageSpend),
            "P-159: clicking usage row must open Usage & Spend modal"
        );
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadUsage))),
            "P-159: opening Usage modal must dispatch LoadUsage, got {cmds:?}"
        );
    }

    #[test]
    fn detail_only_deepseek_ok_limited_and_percent_usage_row_in_picker() {
        let now = 1_797_500_000_000u64;
        let (mut st, _rx) = base_picker_state(
            vec![
                model(
                    "deepseek",
                    "deepseek-chat",
                    "DeepSeek Chat",
                    false,
                    &["off"],
                    Some(false),
                    None,
                ),
                model(
                    "xai",
                    "grok-4",
                    "Grok 4",
                    true,
                    &["off", "high"],
                    Some(false),
                    None,
                ),
            ],
            ("deepseek", "deepseek-chat"),
            "off",
        );

        // 1) DeepSeek ok (detail-only): shows "$9.25 left" without a progress meter.
        st.app.usage_snapshot = Some(UsageSnapshot {
            at: now,
            providers: vec![
                UsageProvider {
                    id: "deepseek".into(),
                    name: "DeepSeek".into(),
                    kind: "key".into(),
                    status: "reported".into(),
                    as_of: Some(now),
                    refreshable: Some(true),
                    windows: vec![UsageWindow {
                        id: "balance".into(),
                        tag: "".into(),
                        label: "Prepaid balance".into(),
                        left: None,
                        tiny: None,
                        detail: Some("$9.25 left · available".into()),
                        reset_at: None,
                        model: None,
                        state: "ok".into(),
                    }],
                    ..Default::default()
                },
                UsageProvider {
                    id: "xai".into(),
                    name: "xAI".into(),
                    kind: "subscription".into(),
                    status: "reported".into(),
                    as_of: Some(now),
                    refreshable: Some(true),
                    windows: vec![UsageWindow {
                        id: "7d".into(),
                        tag: "7d".into(),
                        label: "Weekly window".into(),
                        left: Some(82),
                        tiny: None,
                        detail: Some("SuperGrok".into()),
                        reset_at: Some(now + 5 * 86_400_000),
                        model: None,
                        state: "ok".into(),
                    }],
                    ..Default::default()
                },
            ],
        });

        let mut rt = run(st, VIEW);
        let ok_texts = texts_under_key(&rt, "model-picker-usage-row");
        assert!(
            ok_texts.iter().any(|t| t == "DeepSeek"),
            "picker usage row must show DeepSeek; got {ok_texts:?}"
        );
        assert!(
            ok_texts.iter().any(|t| t == "$9.25 left"),
            "picker usage row must show '$9.25 left'; got {ok_texts:?}"
        );
        assert!(
            find_by_key(&rt, "model-picker-usage-meter").is_none(),
            "detail-only usage row must not render a meter bar"
        );
        assert_no_horizontal_overflow(&rt, "model-picker-panel", "deepseek ok picker usage row");
        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("model-picker-usage-row"))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "DeepSeek ok picker usage row a11y: {a11y_issues:#?}"
        );

        // 2) DeepSeek limited (detail-only): shows "Limited" without a meter bar.
        rt.update(|s, _| {
            if let Some(snap) = s.app.usage_snapshot.as_mut()
                && let Some(ds) = snap.providers.iter_mut().find(|p| p.id == "deepseek")
            {
                ds.windows[0].detail = Some("$0.00 left · not enough for calls".into());
                ds.windows[0].state = "limited".into();
            }
        });
        rt.frame(2.0);
        let limited_texts = texts_under_key(&rt, "model-picker-usage-row");
        assert!(
            limited_texts.iter().any(|t| t == "Limited"),
            "limited DeepSeek picker row must show 'Limited'; got {limited_texts:?}"
        );
        assert!(
            find_by_key(&rt, "model-picker-usage-meter").is_none(),
            "limited DeepSeek picker row must not render a meter bar"
        );

        // 3) Switching active session model to xAI (normal percent window + plan detail) shows
        //    "7d 18% used" AND renders the meter bar.
        rt.update(|s, _| {
            if let Some(room) = s.app.active_room_mut() {
                room.agent.model = Some(ModelRef {
                    provider: "xai".into(),
                    model_id: "grok-4".into(),
                });
            }
        });
        rt.frame(3.0);
        let xai_texts = texts_under_key(&rt, "model-picker-usage-row");
        assert!(
            xai_texts.iter().any(|t| t == "7d 18% used"),
            "percent picker row must show '7d 18% used'; got {xai_texts:?}"
        );
        assert!(
            find_by_key(&rt, "model-picker-usage-meter").is_some(),
            "normal percent picker row must render a meter bar"
        );
    }

    #[test]
    fn b225a_p160_providers_link_and_x06_favorites_filter_and_keyboard_a11y() {
        let (st, mut rx) = base_picker_state(
            vec![
                model(
                    "faux",
                    "m1",
                    "Model One",
                    true,
                    &["off", "high"],
                    Some(false),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Model Two",
                    true,
                    &["off", "high"],
                    Some(false),
                    None,
                ),
            ],
            ("faux", "m1"),
            "off",
        );
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, VIEW);

        // X-06: Star m2, then filter to Favorites only -> only m2 shows.
        rt.click("model-star-all-faux-m2");
        rt.frame(2.5);
        assert!(
            rt.state.app.favorite_models.contains("faux/m2"),
            "X-06: clicking star must add faux/m2 to favorites"
        );

        let fav_btn = find_by_key(&rt, "model-picker-filter-favorites")
            .expect("X-06: Favorites filter button must exist");
        assert_eq!(fav_btn.role, "button");
        assert!(fav_btn.focusable);

        rt.click("model-picker-filter-favorites");
        rt.frame(3.0);
        assert!(
            find_by_key(&rt, "model-row-fav-faux-m2").is_some(),
            "X-06: starred model must show in Favorites-only view"
        );
        assert!(
            find_by_key(&rt, "model-row-all-faux-m1").is_none(),
            "X-06: unstarred model must be hidden in Favorites-only view"
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "X-06: Favorites-only view must have no duplicate keys"
        );

        // Unstarring the last favorite auto-exits Favorites-only mode.
        rt.click("model-star-fav-faux-m2");
        rt.frame(3.5);
        assert!(
            find_by_key(&rt, "model-row-all-faux-m1").is_some(),
            "X-06: unstarring the last favorite must return to All models"
        );

        // P-160: Providers link has button role, Tab focus ring, and Space/Return opens Providers.
        let prov_btn = find_by_key(&rt, "model-picker-providers")
            .expect("P-160: Providers link button must exist");
        assert_eq!(prov_btn.role, "button", "P-160: Providers link must have button role");
        assert!(prov_btn.focusable, "P-160: Providers link must be focusable");
        assert!(
            texts_under_key(&rt, "model-picker-providers")
                .iter()
                .any(|t| t.contains("Providers")),
            "P-160: Providers link must display Providers label"
        );

        // Verify zero a11y issues on all controls in the model picker.
        let panel_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("model-") || k.starts_with("think-lvl-"))
            })
            .collect();
        assert!(
            panel_issues.is_empty(),
            "B2-25a: model picker controls must pass a11y_audit, got {panel_issues:?}"
        );

        // Tab to Providers button, verify kit focus ring, then press Space to activate.
        let mut clock = 4.0;
        let mut reached = false;
        for _ in 0..20 {
            press_key(&mut rt, Key::Tab, Mods::NONE, &mut clock);
            if rt.presented_focus_key() == Some("model-picker-providers") {
                reached = true;
                break;
            }
        }
        assert!(reached, "P-160: Providers button must be reachable via Tab");
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "P-160: focused Providers button must render kit focus ring"
        );
        press_key(&mut rt, Key::Text(" ".into()), Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Providers),
            "P-160: Space on Providers link must open Providers sheet"
        );
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
            "P-160: opening Providers sheet must dispatch LoadProviders, got {cmds:?}"
        );
    }
}

