use pp_protocol::types::{ModelRef, ModelSummary};
use pp_state::AppAction;
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{push_modal, badge_pill, secondary_icon_button, format_context_window};
use super::THINKING_LEVELS;

// ---------------------------------------------------------------------------
// Model Picker Modal
// ---------------------------------------------------------------------------

pub(crate) fn push_model_picker(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let active_cid = s.app.active_session;
    let room = s.app.active_room();
    let current_model = room.and_then(|r| r.agent.model.as_ref());
    let current_thinking = room
        .map(|r| r.agent.thinking_level.as_str())
        .filter(|lvl| !lvl.is_empty())
        .unwrap_or("off");

    let header = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::CPU, 14.5, t.brand)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Model & Reasoning")
                        .font(k.ty.body_medium)
                        .color(t.text),
                )
                .child(
                    text(
                        room.and_then(|r| r.agent.model_name.as_deref())
                            .unwrap_or("Choose a model and thinking budget"),
                    )
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate(),
                ),
        )
        .child(secondary_icon_button(
            &icons::RELOAD,
            "Refresh models",
            k,
            t,
            |st| {
                st.dispatch(AppAction::RefreshModels);
            },
        ))
        .child(
            row()
                .key("model-picker-close")
                .size(26.0, 26.0)
                .center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.app.active_modal = None;
                    st.overlay = None;
                })
                .child(icons::svg(&icons::CLOSE, 14.0, t.muted)),
        );

    let filter_input = TextInput::new(&s.model_filter_edit)
        .placeholder("Filter models or providers…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.model_filter_edit)
        .build(k);

    let mut thinking_row = row().w_full().gap(5.0).flex_wrap().items_center().child(
        text("Thinking")
            .font(k.ty.small_medium)
            .color(t.muted)
            .pr(4.0),
    );
    for &lvl in THINKING_LEVELS {
        let active = current_thinking.eq_ignore_ascii_case(lvl);
        thinking_row = thinking_row.child(
            row()
                .key(format!("think-lvl-{lvl}"))
                .px(9.0)
                .py(4.0)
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
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    if let Some(id) = active_cid {
                        st.dispatch(AppAction::Configure {
                            id,
                            model: None,
                            thinking_level: Some(lvl.to_string()),
                            cwd: None,
                        });
                    }
                })
                .child(
                    text(lvl)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                ),
        );
    }

    let controls = col()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(filter_input)
        .child(thinking_row);

    let needle = s.model_filter_edit.text.trim().to_ascii_lowercase();
    let mut providers: Vec<String> = Vec::new();
    let mut favorite_matches: Vec<&ModelSummary> = Vec::new();
    let mut filtered_models: Vec<&ModelSummary> = Vec::new();
    for m in &s.app.models {
        let matches = needle.is_empty()
            || m.name.to_ascii_lowercase().contains(&needle)
            || m.id.to_ascii_lowercase().contains(&needle)
            || m.provider.to_ascii_lowercase().contains(&needle);
        if matches {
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

    const MAX_SHOWN_MODELS: usize = 60;
    let total_matched = filtered_models.len();
    let mut rendered_models = 0usize;
    let mut list_inner = col().w_full().padding(12.0).gap(12.0);
    if filtered_models.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(24.0).center().child(
                text(if s.app.models.is_empty() {
                    "No models reported by server"
                } else {
                    "No matching models"
                })
                .font(k.ty.small)
                .color(t.muted),
            ),
        );
    } else {
        // Pinned FAVORITES group at the very top
        if !favorite_matches.is_empty() {
            let mut fav_group = col().w_full().gap(4.0).child(
                row()
                    .items_center()
                    .gap(5.0)
                    .px(6.0)
                    .child(icons::svg(&icons::STAR, 12.0, t.warn))
                    .child(
                        text(format!("FAVORITES ({})", favorite_matches.len()))
                            .font(k.ty.small_medium)
                            .color(t.warn),
                    ),
            );
            for m in &favorite_matches {
                let is_active = current_model
                    .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id);
                fav_group = fav_group.child(render_model_row(
                    "fav",
                    m,
                    is_active,
                    true,
                    active_cid,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(fav_group);
        }

        for provider in providers {
            if rendered_models >= MAX_SHOWN_MODELS {
                break;
            }
            let mut group = col().w_full().gap(4.0).child(
                text(provider.to_uppercase())
                    .font(k.ty.small_medium)
                    .color(t.faint)
                    .px(6.0),
            );

            for m in filtered_models.iter().filter(|m| m.provider == provider) {
                if rendered_models >= MAX_SHOWN_MODELS {
                    break;
                }
                rendered_models += 1;
                let is_active = current_model
                    .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id);
                let is_fav = s
                    .app
                    .favorite_models
                    .contains(&format!("{}/{}", m.provider, m.id));
                group = group.child(render_model_row(
                    "all",
                    m,
                    is_active,
                    is_fav,
                    active_cid,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(group);
        }
        if total_matched > rendered_models {
            list_inner = list_inner.child(
                el().w_full().py(8.0).center().child(
                    text(format!(
                        "Showing {rendered_models} of {total_matched} models — type above to filter"
                    ))
                    .font(k.ty.small)
                    .color(t.faint),
                ),
            );
        }
    }

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(controls)
        .child(
            col()
                .key("model-picker-scroll")
                .w_full()
                .h(380.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .scroll_bar(k),
        );

    push_modal(
        overlays,
        "model-picker",
        600.0,
        620.0,
        false,
        t,
        card,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );
}

fn render_model_row(
    group_prefix: &str,
    m: &ModelSummary,
    is_active: bool,
    is_fav: bool,
    active_cid: Option<pp_protocol::types::ConversationId>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let prov_cl = m.provider.clone();
    let id_cl = m.id.clone();
    let fav_key = format!("{}/{}", m.provider, m.id);

    let mut badges = row().gap(5.0).items_center();
    if m.context_window > 0 {
        badges = badges.child(badge_pill(
            &format_context_window(m.context_window),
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
    if is_active {
        badges = badges.child(icons::svg(&icons::CHECK, 14.0, t.brand));
    }

    let star_btn = row()
        .key(format!("model-star-{group_prefix}-{}-{}", m.provider, m.id))
        .size(26.0, 26.0)
        .center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            if !st.app.favorite_models.remove(&fav_key) {
                st.app.favorite_models.insert(fav_key.clone());
            }
            st.save_prefs();
        })
        .child(icons::svg(
            &icons::STAR,
            13.5,
            if is_fav { t.warn } else { t.faint },
        ));

    let select_area = row()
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
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            if let Some(id) = active_cid {
                st.dispatch(AppAction::Configure {
                    id,
                    model: Some(ModelRef {
                        provider: prov_cl.clone(),
                        model_id: id_cl.clone(),
                    }),
                    thinking_level: None,
                    cwd: None,
                });
            }
            st.app.active_modal = None;
            st.overlay = None;
        })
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
                .child(
                    text(&m.id)
                        .font(k.ty.mono)
                        .color(t.faint)
                        .truncate(),
                ),
        )
        .child(badges);

    row()
        .key(format!("model-row-{group_prefix}-{}-{}", m.provider, m.id))
        .w_full()
        .px(4.0)
        .py(1.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_row)
        .fill(if is_active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if is_active {
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .child(star_btn)
        .child(select_area)
}

