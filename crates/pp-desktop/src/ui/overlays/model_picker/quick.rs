use super::*;
use crate::app_state::Overlay;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use pp_design::{Button, ControlSize, Ds, ListRow, Toggle};
use pp_protocol::types::ConversationId;
use rune::{Align, GrowthSpec, HasPopup, Side};
use std::rc::Rc;

const OPTION_HEIGHT: f32 = 44.0;
const EAGER_LIMIT: usize = 32;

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
    let design = k.ext::<pp_design::DesignTokens>();
    let ds = pp_design::Ds::new(k, &design);
    let shortcut = icons::mod_chord("M");
    let compare = Button::new("quick-model-compare", "Compare")
        .ghost()
        .size(ControlSize::Sm)
        .aria_label(format!("Compare {shortcut} — compare models"))
        .shortcut(shortcut)
        .build(ds, |st: &mut DesktopState| {
            st.open_overlay(Overlay::ModelPicker)
        })
        .h(28.0);
    let header = row()
        .w_full()
        .items_center()
        .justify_between()
        .pl(4.0)
        .child(
            text(title)
                .font(ds.ty.section)
                .color(design.ink.text)
                .fluid()
                .truncate(),
        )
        .child(compare);
    let search = row()
        .w_full()
        .items_center()
        .gap(6.0)
        .child(catalog_filter_input(s, view, &catalog, k))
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
        .radius(design.radius.float)
        .fill(design.surface.panel)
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
    list = options(list, s, catalog.entries, view.candidate.as_ref(), ds);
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
        .h((count as f32 * OPTION_HEIGHT).clamp(52.0, 242.0))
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
            .child(thinking(view, model, &levels, ds, t));
    }
    design.elevation.pop.apply(panel)
}

fn options(
    mut list: El,
    s: &DesktopState,
    entries: Vec<ModelKey>,
    candidate: Option<&ModelKey>,
    ds: Ds<'_>,
) -> El {
    let count = entries.len();
    if count <= EAGER_LIMIT {
        for key in &entries {
            list = list.child(option(s, key, Some(key) == candidate, ds));
        }
        return list;
    }

    // The input names a live option even when the user wheels it out of view.
    // Keep that single Tab stop in flow, windowing the two sides in the same scroll.
    let selected = candidate.and_then(|key| entries.iter().position(|k| k == key));
    let entries = Rc::new(entries);
    let window = |id: &'static str, start: usize, end: usize| {
        let keys = entries.clone();
        let rows = entries.clone();
        let k = ds.kit.clone();
        let tokens = *ds.tokens;
        col()
            .key(id)
            .w_full()
            .min_w(0.0)
            .growth(GrowthSpec::default())
            .virtual_rows(
                end - start,
                OPTION_HEIGHT,
                move |_: &DesktopState, i| row_key(&keys[start + i]).into(),
                move |s: &DesktopState, i| {
                    option(s, &rows[start + i], false, Ds::new(&k, &tokens))
                        .position_in_set(start + i + 1, count)
                },
            )
    };
    let Some(index) = selected else {
        return list.child(window("quick-model-before", 0, count));
    };
    if index > 0 {
        list = list.child(window("quick-model-before", 0, index));
    }
    list = list.child(option(s, &entries[index], true, ds).position_in_set(index + 1, count));
    if index + 1 < count {
        list = list.child(window("quick-model-after", index + 1, count));
    }
    list
}

fn model_name(model: &ModelSummary) -> &str {
    if model.name.trim().is_empty() {
        &model.id
    } else {
        &model.name
    }
}

fn option(s: &DesktopState, key: &ModelKey, selected: bool, ds: Ds<'_>) -> El {
    let Some(model) = find_model(s, key) else {
        return el().h(OPTION_HEIGHT);
    };
    let current = current_model_key(s).as_ref() == Some(key);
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
    let mut item = ListRow::new(row_key(key), name).subtitle(&detail);
    let favorite = is_favorite(s, model);
    if favorite || current {
        let mut marks = row().grow(1.0).justify_end().items_center().gap(8.0);
        if favorite {
            marks =
                marks.child(icons::svg(&icons::STAR, 13.0, ds.tokens.status.warn).a11y_hidden());
        }
        if current {
            marks =
                marks.child(icons::svg(&icons::CHECK, 15.0, ds.tokens.accent.brand).a11y_hidden());
        }
        item = item.trailing(marks);
    }
    let key = key.clone();
    let help = format!("{}/{}", key.provider, key.id);
    // ListRow::selected adds aria-checked; listbox options use aria-selected instead.
    item.build(ds, move |st: &mut DesktopState| {
        inspect_candidate(st, key.clone());
        use_candidate(st);
    })
    .h(OPTION_HEIGHT)
    .py(3.0)
    .fill(if selected {
        ds.tokens.surface.row_on
    } else {
        Color::TRANSPARENT
    })
    .help(help)
    .label(format!(
        "{name} {detail}{}",
        if current { ", current model" } else { "" }
    ))
    .role("option")
    .a11y_selected(selected)
    .tab_index(if selected { 0 } else { -1 })
}

fn thinking(
    view: &PickerView,
    model: &ModelSummary,
    levels: &[String],
    ds: Ds<'_>,
    t: &PocketTokens,
) -> El {
    let mut pills = row().w_full().flex_wrap().gap(4.0);
    for level in levels {
        let active = view.level.as_ref() == Some(level);
        let choice = level.clone();
        pills = pills.child(
            Toggle::new(format!("think-lvl-{level}"), level, active)
                .size(ControlSize::Sm)
                .build(ds, move |st: &mut DesktopState| {
                    stage_level(st, &choice);
                    use_candidate(st);
                })
                .min_h(28.0)
                .min_w(28.0)
                .px(7.0)
                .py(3.0)
                .grow(1.0),
        );
    }
    col()
        .w_full()
        .gap(5.0)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(section_label("Thinking", ds.kit, t))
                .child(rune::spacer())
                .child(
                    text(model_name(model))
                        .font(ds.ty.small)
                        .color(t.muted)
                        .fluid()
                        .truncate(),
                ),
        )
        .child(pills)
}
