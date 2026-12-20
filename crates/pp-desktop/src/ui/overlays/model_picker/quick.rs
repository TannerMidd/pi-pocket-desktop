use super::*;
use crate::app_state::Overlay;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, kit_focus_ring_inset};
use pp_protocol::types::ConversationId;
use rune::{Align, HasPopup, Side};

#[derive(Clone, Copy)]
pub(crate) enum QuickAnchor {
    Composer,
    Subagent(ConversationId),
}

impl QuickAnchor {
    fn key(self) -> String {
        match self {
            Self::Composer => "composer-model-chip".into(),
            Self::Subagent(id) => format!("topbar-subagent-model-{id}"),
        }
    }

    pub(crate) fn trigger(self, body: El, label: String, k: &Kit) -> El {
        let body = body.key(self.key()).cursor(Cursor::Pointer).hit();
        headless::Button::new(kit_focus_ring(body, k))
            .label(label)
            .has_popup(HasPopup::Dialog)
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState| {
                st.model_filter_edit.clear();
                st.open_overlay(Overlay::ModelPicker);
                let current_outside_scope = current_model_key(st)
                    .and_then(|key| find_model(st, &key))
                    .is_some_and(|m| m.scoped != Some(true));
                if let Some(picker) = st.model_picker.as_mut() {
                    picker.quick = Some(self);
                    if current_outside_scope {
                        picker.scope = PickerScope::All;
                    }
                }
            })
            .build()
    }
}

pub(super) fn session(s: &DesktopState) -> Option<&ModelPickerState> {
    s.model_picker
        .as_deref()
        .filter(|p| p.quick.is_some() && !p.stale.get())
}

pub(super) fn menu(
    s: &DesktopState,
    anchor: QuickAnchor,
    view: &PickerView,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (title, side) = match anchor {
        QuickAnchor::Composer => ("Model", Side::Top),
        QuickAnchor::Subagent(_) => ("Subagent model", Side::Bottom),
    };
    let catalog = build_catalog(s, view.scope, &view.filter_text);
    let compare = sheet_button(
        row()
            .key("quick-model-compare")
            .items_center()
            .gap(7.0)
            .h(28.0)
            .px(6.0)
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .child(text("Compare").font(k.ty.small_medium).color(t.text))
            .child(
                text(icons::mod_chord("M"))
                    .font(k.ty.small.mono())
                    .color(t.muted)
                    .a11y_hidden(),
            ),
        format!("Compare models ({})", icons::mod_chord("M")),
        false,
        k,
        |st| st.open_overlay(Overlay::ModelPicker),
    );
    let header = row()
        .w_full()
        .items_center()
        .justify_between()
        .pl(4.0)
        .child(
            text(title)
                .font(k.ty.body_medium)
                .color(t.text)
                .fluid()
                .truncate(),
        )
        .child(compare);
    let search = row()
        .w_full()
        .items_center()
        .gap(6.0)
        .child(catalog_filter_input(s, view, k))
        .child(refresh_button(k, t));
    let mut panel = col()
        .key("quick-model-picker")
        .anchored_fit(anchor.key(), side, Align::Start, 6.0)
        .role("dialog")
        .label(title)
        .modal(true, close_model_picker)
        .w(344.0)
        .min_h(0.0)
        .padding(10.0)
        .gap(7.0)
        .radius(t.r_card)
        .fill(t.panel)
        .border(1.0, t.hair_strong)
        .shadow(
            8.0,
            24.0,
            Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
        )
        .on_key(handle_picker_container_key)
        .child(header)
        .child(search);
    if catalog.has_scoped {
        let mut scopes = row().w_full().gap(4.0);
        for (scope, name, key) in [
            (PickerScope::Scoped, "Scoped", "quick-model-scoped"),
            (PickerScope::All, "All models", "quick-model-all"),
        ] {
            let selected = view.scope == scope;
            scopes = scopes.child(sheet_toggle_tx(
                row()
                    .key(key)
                    .fluid()
                    .h(26.0)
                    .center()
                    .radius(t.r_row)
                    .fill(if selected {
                        t.card_raised
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(k.c.hover)
                    .child(text(name).font(k.ty.small_medium).color(if selected {
                        t.text
                    } else {
                        t.muted
                    })),
                name,
                None,
                selected,
                k,
                move |st, tx| set_scope(st, scope, tx),
            ));
        }
        panel = panel.child(scopes);
    }
    let mut list = col()
        .key("model-picker-list")
        .role("listbox")
        .label("Models")
        .w_full()
        .min_w(0.0);
    if catalog.entries.is_empty() {
        let message = if catalog.all_count == 0 {
            "No models available. Open Compare to add a provider."
        } else if catalog.all_has_matches {
            "No scoped matches. Try All models."
        } else {
            "No matching models"
        };
        list = list.child(
            text(message)
                .role("status")
                .font(k.ty.ui)
                .color(t.muted)
                .flow()
                .padding(8.0),
        );
    }
    for key in &catalog.entries {
        if let Some(m) = find_model(s, key) {
            list = list.child(option(s, key, m, view, k, t));
        }
    }
    // Keep the search box in place while filtering a long list above the composer.
    let count = if view.scope == PickerScope::Scoped {
        catalog.scoped_count
    } else {
        catalog.all_count
    };
    let scroll = col()
        .key("model-picker-scroll")
        .instant_changes()
        .w_full()
        .h((count as f32 * 44.0).clamp(52.0, 242.0))
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list)
        .pocket_scroll_bar(k);
    panel = panel.child(scroll);
    if let Some(key) = &view.candidate
        && let Some(levels) = candidate_levels(s, key, current_model_key(s).as_ref())
        && let Some(model) = find_model(s, key)
    {
        panel = panel
            .child(el().w_full().h(1.0).fill(t.hair))
            .child(thinking(view, model, &levels, k, t));
    }
    panel
}

fn model_name(model: &ModelSummary) -> &str {
    if model.name.trim().is_empty() {
        &model.id
    } else {
        &model.name
    }
}

fn option(
    s: &DesktopState,
    key: &ModelKey,
    model: &ModelSummary,
    view: &PickerView,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let current = current_model_key(s).as_ref() == Some(key);
    let selected = view.candidate.as_ref() == Some(key);
    let name = model_name(model);
    let mut detail = model.provider.clone();
    if model.sign_in == Some(true) {
        detail.push_str(" · Needs sign-in");
    } else if model.context_window > 0 {
        detail.push_str(&format!(
            " · {} context",
            format_context_window(model.context_window)
        ));
    }
    let mut body = row()
        .key(row_key(key))
        .h(44.0)
        .w_full()
        .px(9.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected {
            t.card_raised
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(k.c.hover)
        .help(format!("{}/{}", key.provider, key.id))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(name)
                        .font(k.ty.ui_medium)
                        .color(if current { t.brand } else { t.text })
                        .w_full()
                        .truncate(),
                )
                .child(
                    text(&detail)
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .truncate(),
                ),
        );
    if is_favorite(s, model) {
        body = body.child(icons::svg(&icons::STAR, 13.0, t.warn).a11y_hidden());
    }
    if current {
        body = body.child(icons::svg(&icons::CHECK, 15.0, t.brand).a11y_hidden());
    }
    let key = key.clone();
    headless::Button::new(kit_focus_ring_inset(body.cursor(Cursor::Pointer).hit(), k))
        .label(format!(
            "{name} {detail}{}",
            if current { ", current model" } else { "" }
        ))
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState| {
            inspect_candidate(st, key.clone());
            use_candidate(st);
        })
        .build()
        .role("option")
        .a11y_selected(selected)
        .tab_index(if selected { 0 } else { -1 })
}

fn thinking(
    view: &PickerView,
    model: &ModelSummary,
    levels: &[String],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut pills = row().w_full().flex_wrap().gap(4.0);
    for level in levels {
        let active = view.level.as_ref() == Some(level);
        let choice = level.clone();
        pills = pills.child(sheet_toggle(
            row()
                .key(format!("think-lvl-{level}"))
                .min_h(28.0)
                .min_w(28.0)
                .px(7.0)
                .grow(1.0)
                .center()
                .radius(t.r_row)
                .fill(if active { t.brand_soft } else { t.well })
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(text(level).font(k.ty.small_medium).color(if active {
                    t.brand
                } else {
                    t.muted
                })),
            level,
            None,
            active,
            k,
            move |st| {
                stage_level(st, &choice);
                use_candidate(st);
            },
        ));
    }
    col()
        .w_full()
        .gap(5.0)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(section_label("Thinking", k, t))
                .child(rune::spacer())
                .child(
                    text(model_name(model))
                        .font(k.ty.small)
                        .color(t.muted)
                        .fluid()
                        .truncate(),
                ),
        )
        .child(pills)
}
