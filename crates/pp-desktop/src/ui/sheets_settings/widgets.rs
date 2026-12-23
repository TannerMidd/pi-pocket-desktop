use rune::{Color, Cursor, El, Icon, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::{icons, modal, motion};

pub(crate) fn kit_focus_ring(el: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, fr.offset)
}

/// Kit focus ring drawn flush inside the control edge, for rows that fill a clipped card.
pub(crate) fn kit_focus_ring_inset(el: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, -fr.width)
}

/// Wraps a sheet button visual `El` with button semantics (`role="button"`, accessible name,
/// keyboard focus with the kit focus ring, Return and Space activation, and disabled handling)
/// without changing its rest-state appearance.
pub(crate) fn sheet_button(
    content: El,
    label: impl Into<String>,
    disabled: bool,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    if disabled {
        headless::Button::new(k.disabled_dim(content, true))
            .label(label)
            .disabled(true)
            .build()
    } else {
        let content = kit_focus_ring(content.cursor(Cursor::Pointer).hit(), k);
        headless::Button::new(content)
            .label(label)
            .press_on_return(true)
            .on_press(on_press)
            .build()
    }
}

/// Like [`sheet_button`], with a `Tx` so the action can move focus or scroll.
pub(crate) fn sheet_button_tx(
    content: El,
    label: impl Into<String>,
    disabled: bool,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState, &mut rune::Tx) + 'static,
) -> El {
    if disabled {
        headless::Button::new(k.disabled_dim(content, true))
            .label(label)
            .disabled(true)
            .build()
    } else {
        let content = kit_focus_ring(content.cursor(Cursor::Pointer).hit(), k);
        headless::Button::new(content)
            .label(label)
            .press_on_return(true)
            .on_press(on_press)
            .build()
    }
}

/// Wraps a toggleable sheet control (`segment_item`, `choice_pill`, `toggle_row`) with
/// `role="button"`, `aria-pressed` state, keyboard focus with the kit focus ring, and Return/Space
/// activation without changing its rest-state appearance.
pub(crate) fn sheet_toggle(
    content: El,
    label: impl Into<String>,
    description: Option<&str>,
    active: bool,
    k: &Kit,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    sheet_toggle_tx(content, label, description, active, k, move |s, _| on_toggle(s))
}

pub(crate) fn sheet_toggle_tx(
    content: El,
    label: impl Into<String>,
    description: Option<&str>,
    active: bool,
    k: &Kit,
    on_toggle: impl Fn(&mut DesktopState, &mut rune::Tx) + 'static,
) -> El {
    let content = kit_focus_ring(content.motion(motion::control()).cursor(Cursor::Pointer).hit(), k);
    let mut toggle = headless::Toggle::new(active, content)
        .label(label)
        .press_on_return(true)
        .on_toggle_tx(on_toggle);
    if let Some(desc) = description {
        toggle = toggle.description(desc);
    }
    toggle.build()
}

/// Toggle with an inset focus ring, for flush rows inside a clipped settings card.
pub(crate) fn sheet_toggle_inset(
    content: El,
    label: impl Into<String>,
    description: Option<&str>,
    active: bool,
    k: &Kit,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content =
        kit_focus_ring_inset(content.motion(motion::control()).cursor(Cursor::Pointer).hit(), k);
    let mut toggle = headless::Toggle::new(active, content)
        .label(label)
        .press_on_return(true)
        .on_toggle(on_toggle);
    if let Some(desc) = description {
        toggle = toggle.description(desc);
    }
    toggle.build()
}


// ---------------------------------------------------------------------------
// Shared Modal Shell & UI Primitives
// ---------------------------------------------------------------------------

pub(crate) fn close_modal(st: &mut DesktopState) {
    st.reset_settings_workspace_if_open();
    st.app.active_modal = None;
    st.app.preview_palette_id = None;
}

pub(crate) fn modal_shell(key: &str, width: f32, max_h: f32, t: &PocketTokens, card: El) -> El {
    modal::shell(key, width, max_h, false, t, card, close_modal)
}

pub(crate) fn modal_header(
    key_prefix: &str,
    icon: &'static Icon,
    title: &str,
    subtitle: Option<&str>,
    extra: Option<El>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let close = modal::close_button(format!("{key_prefix}-close"), "Close", k, close_modal);
    modal::header(icon, t.brand, title, subtitle, extra, close, k)
}

pub(crate) fn section_card(
    icon: &'static Icon,
    title: &str,
    subtitle: &str,
    body: El,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .px(13.0)
        .py(18.0)
        .gap(16.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(28.0, 28.0)
                                .center()
                                .radius(t.r_control)
                                .fill(t.brand_soft)
                                .child(icons::svg(icon, 13.5, t.brand)),
                        )
                        .child(
                            text(title)
                                .font(k.ty.body_medium)
                                .color(t.text)
                                .min_w(0.0)
                                .shrink()
                                .wrap(),
                        ),
                )
                .child(text(subtitle).font(k.ty.ui).color(t.muted).wrap()),
        )
        .child(body)
}

pub(crate) fn metric_tile(
    label: &str,
    value: &str,
    value_color: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .padding(16.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
        .child(
            text(value)
                .font(k.ty.body_medium)
                .color(value_color)
                .truncate(),
        )
}

pub(crate) fn progress_bar(frac: f32, height: f32, color: Color, t: &PocketTokens) -> El {
    el().w_full()
        .h(height)
        .radius(t.r_pill)
        .fill(t.well)
        .clip_rounded(t.r_pill)
        .child(
            el().w_frac(frac.clamp(0.0, 1.0))
                .h_full()
                .frame_motion(motion::meter())
                .fill(color),
        )
}

pub(crate) fn segmented_container(t: &PocketTokens) -> El {
    row()
        .padding(2.0)
        .gap(2.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
}

pub(crate) fn segment_item(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .items_center()
        .press_fill(k.c.pressed)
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
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.muted }),
        );
    sheet_toggle(body, label, None, active, k, on_press)
}

pub(crate) fn choice_pill(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .items_center()
        .press_fill(k.c.pressed)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(1.0, if active { t.brand.alpha(0.45) } else { t.hair })
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.body }),
        );
    sheet_toggle(body, label, None, active, k, on_press)
}

pub(crate) fn toggle_row(
    key: impl Into<String>,
    title: &str,
    desc: &str,
    on: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(38.0)
        .h(22.0)
        .px(3.0)
        .items_center()
        .justify_start()
        .radius(t.r_round)
        .fill(if on { t.brand_fill } else { t.card })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(
            motion::switch_thumb(el(), on)
                .radius(t.r_round)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );

    let body = row()
        .key(key.into())
        .w_full()
        .px(14.0)
        .py(12.0)
        .press_fill(k.c.pressed)
        .gap(12.0)
        .items_center()
        .radius(t.r_row)
        .fill(if on { t.brand_soft } else { t.well })
        .border(1.0, if on { t.brand.alpha(0.35) } else { t.hair })
        .hover_fill(k.c.hover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text).wrap())
                .child(
                    text(desc)
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .a11y_hidden(),
                ),
        )
        .child(track);
    sheet_toggle(body, title, Some(desc), on, k, on_toggle)
}

/// Group heading used by Settings workspace panes: small uppercase label, optional note, and
/// optional trailing status element.
pub(crate) fn settings_group_heading(
    key: impl Into<String>,
    title: &str,
    note: Option<&str>,
    trailing: Option<El>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut row_el = row()
        .key(key.into())
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(t.muted)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if let Some(note) = note {
        row_el = row_el.child(
            text(note)
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
                .min_w(0.0)
                .shrink(),
        );
    }
    if let Some(trailing) = trailing {
        row_el = row_el.child(trailing);
    }
    row_el
}

/// Flush hairline card that holds settings rows separated by hairlines.
pub(crate) fn settings_hairline_card(
    key: impl Into<String>,
    children: Vec<El>,
    t: &PocketTokens,
) -> El {
    col()
        .key(key.into())
        .w_full()
        .min_w(0.0)
        .gap(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .clip_rounded(t.r_card)
        .children(children)
}

pub(crate) fn switch_track(on: bool, t: &PocketTokens) -> El {
    row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_round)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(
            motion::switch_thumb(el(), on)
                .radius(t.r_round)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        )
}

/// Flush toggle row for Settings workspace panes (same toggle semantics as [`toggle_row`],
/// without the padded accent card). The returned element accepts `.autofocus()` for deep links.
#[allow(clippy::too_many_arguments)]
pub(crate) fn settings_toggle_row(
    key: impl Into<String>,
    title: &str,
    desc: &str,
    on: bool,
    last: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let state_label = text(if on { "On" } else { "Off" })
        .font(k.ty.small_medium)
        .color(t.muted);
    let mut body = row()
        .key(key.into())
        .w_full()
        .min_w(0.0)
        .min_h(56.0)
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text).flow())
                .child(
                    text(desc)
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow()
                        .a11y_hidden(),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .items_center()
                .a11y_hidden()
                .child(state_label)
                .child(switch_track(on, t)),
        );
    if !last {
        body = body.border_sides([0.0, 0.0, 1.0, 0.0], t.hair);
    }
    sheet_toggle_inset(body, title, Some(desc), on, k, on_toggle)
}

/// A segmented settings row inside a flush hairline list.
pub(crate) fn settings_segment_row(
    key: impl Into<String>,
    title: &str,
    desc: Option<&str>,
    last: bool,
    label: El,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut label_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .child(text(title).font(k.ty.ui_medium).color(t.text).flow());
    if let Some(detail) = desc {
        label_col = label_col.child(text(detail).font(k.ty.small).color(t.muted).flow());
    }
    let mut row_el = row()
        .key(key.into())
        .w_full()
        .min_w(0.0)
        .min_h(56.0)
        .px(16.0)
        .py(8.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(label_col)
        .child(label);
    if !last {
        row_el = row_el.border_sides([0.0, 0.0, 1.0, 0.0], t.hair);
    }
    row_el
}

pub(crate) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(crate) fn badge_pill_icon(
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(icons::svg(icon, icon_size, fg))
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(crate) fn primary_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(modal::ACTION_HEIGHT)
        .px(14.0)
        .py(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .motion(motion::control())
        .hover_fill(t.brand_fill_hover)
        .press_fill(t.brand_fill_pressed)
        .child(text(label).font(k.ty.ui_medium).color(t.brand_fill_ink));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn primary_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(modal::ACTION_HEIGHT)
        .px(14.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .motion(motion::control())
        .hover_fill(t.brand_fill_hover)
        .press_fill(t.brand_fill_pressed)
        .child(icons::svg(icon, icon_size, t.brand_fill_ink).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.brand_fill_ink));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn secondary_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(modal::ACTION_HEIGHT)
        .px(14.0)
        .py(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .motion(motion::control())
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(text(label).font(k.ty.ui_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn secondary_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(modal::ACTION_HEIGHT)
        .px(14.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .motion(motion::control())
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(icons::svg(icon, icon_size, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn danger_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(modal::ACTION_HEIGHT)
        .px(14.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .press_fill(t.err.alpha(0.32))
        .motion(motion::control())
        .child(icons::svg(icon, icon_size, t.err).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.err));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn compact_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .motion(motion::control())
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn compact_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    compact_icon_btn_disabled(key, icon, icon_size, label, false, k, t, on_press)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compact_icon_btn_disabled(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(icons::svg(icon, icon_size, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    if !disabled {
        body = body.motion(motion::control()).hover_fill(k.c.hover).press_fill(k.c.pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

pub(crate) fn danger_compact_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.42))
        .hover_fill(t.err.alpha(0.22))
        .press_fill(t.err.alpha(0.32))
        .motion(motion::control())
        .child(icons::svg(icon, icon_size, t.err).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.err));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

#[cfg(test)]
mod t46_tests {
    use std::cell::{Cell, RefCell};

    use pp_protocol::types::{
        AuthEventPayload, CustomProviderRow, ModelSummary, ProviderRow, ServerEvent,
    };
    use pp_state::{ActiveModal, AppAction, apply_server_event};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime, col};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use super::*;
    use crate::app_state::DesktopState;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);
    // Exact a11y_audit() counts recorded on unmodified widgets.rs (see evidence/T-46/01-before-fix.txt).
    const BASELINE_PROVIDERS_A11Y_ISSUES: usize = 14;
    const BASELINE_SETTINGS_A11Y_ISSUES: usize = 19;

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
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

    fn providers_state(
        with_auth_error: bool,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".to_string();
        st.app.providers = vec![
            serde_json::from_value::<ProviderRow>(json!({
                "id": "anthropic",
                "name": "Anthropic",
                "configured": true,
                "apiKey": true,
                "oauth": "Sign in",
                "models": 3
            }))
            .expect("anthropic provider"),
            serde_json::from_value::<ProviderRow>(json!({
                "id": "google",
                "name": "Google",
                "configured": false,
                "apiKey": true,
                "oauth": null,
                "models": 2
            }))
            .expect("google provider"),
        ];
        st.app.custom_providers = vec![CustomProviderRow {
            id: "ollama".into(),
            name: "Ollama".into(),
            base_url: "http://localhost:11434/v1".into(),
            key: String::new(),
            models: vec!["llama3".into()],
        }];
        st.app.models = vec![ModelSummary {
            provider: "anthropic".into(),
            id: "claude-sonnet-4-6".into(),
            name: "Claude Sonnet 4.6".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "high".into()],
            scoped: Some(false),
            sign_in: Some(false),
        }];
        st.app.auth_flow = None;
        if with_auth_error {
            let payload: AuthEventPayload = serde_json::from_value(json!({
                "flowId": "f-t46",
                "providerId": "anthropic",
                "providerName": "Anthropic",
                "step": "done",
                "ok": false,
                "error": "Sign-in failed",
                "details": "expired"
            }))
            .expect("auth error payload");
            apply_server_event(&mut st.app, ServerEvent::AuthEvent(payload));
        }
        st.app.active_modal = Some(ActiveModal::Providers);
        (st, rx)
    }

    fn settings_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.models = vec![ModelSummary {
            provider: "anthropic".into(),
            id: "claude-sonnet-4-6".into(),
            name: "Claude Sonnet 4.6".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "high".into()],
            scoped: Some(false),
            sign_in: Some(false),
        }];
        st.app.active_modal = Some(ActiveModal::Settings);
        st
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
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

    fn find_a11y_node<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
        if node.get("key").and_then(Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")
            .and_then(Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| find_a11y_node(c, key)))
    }

    #[test]
    fn t46_x79_providers_buttons_role_name_tab_focus_and_return_refresh() {
        let (st, mut rx) = providers_state(true);
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st);
        while rx.try_recv().is_ok() {}

        // Every primary_btn / primary_icon_btn / secondary_btn / compact_icon_btn /
        // danger_compact_icon_btn / segment_item / close button in the Providers sheet must
        // expose role "button", focusable = true, and an accessible name.
        let expected_buttons = [
            ("providers-close", "Close"),
            ("prov-refresh-models", "Refresh models"),
            ("prov-reload", "Reload"),
            ("prov-apikey-anthropic", "API Key"),
            ("prov-oauth-anthropic", "OAuth"),
            ("prov-logout-anthropic", "Sign out"),
            ("prov-auth-again", "Start again"),
            ("prov-auth-dismiss", "Dismiss"),
            ("prov-subagent-filter-all", "All models"),
            ("prov-subagent-filter-allowed", "Allowed"),
            ("providers-custom", "Custom providers"),
            ("custom-prov-del-ollama", "Delete"),
            ("custom-prov-add-btn", "Add Provider"),
        ];
        for (key, expected_name) in expected_buttons {
            if key == "custom-prov-del-ollama" {
                rt.click("providers-custom");
                settle(&mut rt, 1.0);
            }
            let el = find_el(&rt, key);
            assert_eq!(el.role, "button", "X-79: `{key}` must have role button");
            assert!(el.focusable, "X-79: `{key}` must be keyboard focusable");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(
                name, expected_name,
                "X-79: `{key}` accessible name must match its label/tooltip"
            );
        }

        // Tab through the modal until focus lands on Refresh models (`prov-refresh-models`).
        let mut clock = 2.0;
        let mut reached_refresh = false;
        for _ in 0..40 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("prov-refresh-models") {
                reached_refresh = true;
                break;
            }
        }
        assert!(
            reached_refresh,
            "X-79: Tab must reach `prov-refresh-models`; final focus = {:?}",
            rt.presented_focus_key()
        );
        let focused_refresh = find_el(&rt, "prov-refresh-models");
        assert!(focused_refresh.focused, "Refresh models must be focused");
        assert!(
            focused_refresh.focus_visible,
            "Tab-focused Refresh models must show its focus ring"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "X-79: Tab-focused Refresh models must paint the kit focus ring"
        );

        // Return on the focused Refresh models button dispatches AppAction::RefreshModels.
        key_press(&mut rt, Key::Enter, &mut clock);
        settle(&mut rt, clock);
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RefreshModels))),
            "X-79: pressing Return on focused Refresh models must dispatch RefreshModels, got {cmds:?}"
        );

        // Reset loading so Reload is next on Tab, then activate Reload with Space.
        rt.update(|st, _| st.provider_refresh_loading = false);
        settle(&mut rt, clock + 1.0);
        clock += 2.0;
        let mut reached_reload = false;
        for _ in 0..40 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("prov-reload") {
                reached_reload = true;
                break;
            }
        }
        assert!(reached_reload, "X-79: Tab must reach `prov-reload`");
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        settle(&mut rt, clock);
        cmds.clear();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
            "X-79: pressing Space on focused Reload must dispatch LoadProviders, got {cmds:?}"
        );
    }

    #[test]
    fn t46_x79_disabled_button_keeps_role_disabled_state_and_ignores_press() {
        let (mut st, mut rx) = providers_state(false);
        st.provider_refresh_loading = true;
        let mut rt = run(st);
        while rx.try_recv().is_ok() {}

        let btn = find_el(&rt, "prov-refresh-models");
        assert_eq!(btn.role, "button", "disabled button must keep role button");
        assert!(btn.disabled, "disabled button must expose disabled state");
        assert!(
            !btn.focusable,
            "disabled button must not take keyboard focus"
        );
        let name = btn
            .accessible_name
            .clone()
            .or(btn.label.clone())
            .unwrap_or_default();
        assert_eq!(name, "Refreshing…");

        let a11y_tree: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        let a11y_btn =
            find_a11y_node(&a11y_tree, "prov-refresh-models").expect("disabled button in a11y tree");
        assert_eq!(a11y_btn["role"], "button");
        let states = a11y_btn["states"]
            .as_array()
            .expect("disabled button must expose states array");
        assert!(
            states.iter().any(|s| s.as_str() == Some("disabled")),
            "disabled button states must include \"disabled\", got {states:?}"
        );

        // Clicking a disabled button must not dispatch RefreshModels.
        rt.click("prov-refresh-models");
        settle(&mut rt, 2.0);
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            cmds.is_empty(),
            "disabled button must ignore pointer press, got {cmds:?}"
        );

        // Tabbing through the modal must skip the disabled button.
        let mut clock = 4.0;
        for _ in 0..40 {
            key_press(&mut rt, Key::Tab, &mut clock);
            assert_ne!(
                rt.presented_focus_key(),
                Some("prov-refresh-models"),
                "Tab must skip disabled button"
            );
        }

        // Direct check on disabled sheet_button helper: Return, Space and click all do nothing.
        thread_local! {
            static DISABLED_HITS: Cell<usize> = const { Cell::new(0) };
        }
        DISABLED_HITS.with(|c| c.set(0));
        fn disabled_helper_view(s: &DesktopState, _cx: &mut rune::Cx<DesktopState>) -> El {
            let k = build_kit_cached_for_state(s);
            let t = k.ext::<PocketTokens>();
            col().w_full().h_full().padding(16.0).child(
                compact_icon_btn_disabled(
                    "disabled-helper-btn",
                    &icons::RELOAD,
                    13.0,
                    "Disabled Action",
                    true,
                    &k,
                    &t,
                    |_| {
                        DISABLED_HITS.with(|c| c.set(c.get() + 1));
                    },
                ),
            )
        }
        let mut helper_rt = Runtime::new(
            DesktopState::default(),
            disabled_helper_view,
            (400.0, 200.0),
            Env::new(true, 1.0),
        );
        for step in 0..3 {
            helper_rt.frame(step as f64 * 0.25);
        }
        let disabled_el = find_el(&helper_rt, "disabled-helper-btn");
        assert_eq!(disabled_el.role, "button");
        assert!(disabled_el.disabled);
        assert!(!disabled_el.focusable);
        helper_rt.click("disabled-helper-btn");
        let mut hc = 1.0;
        key_press(&mut helper_rt, Key::Tab, &mut hc);
        key_press(&mut helper_rt, Key::Enter, &mut hc);
        key_press(&mut helper_rt, Key::Text(" ".into()), &mut hc);
        assert_eq!(
            DISABLED_HITS.with(Cell::get),
            0,
            "disabled helper must never run on_press on click, Return, or Space"
        );
    }

    #[test]
    fn sheet_buttons_show_hover_and_press_fills_without_changing_geometry() {
        let st = DesktopState::default();
        let k = build_kit_cached_for_state(&st);
        let t = k.ext::<PocketTokens>();
        let mut rt = Runtime::new(st, |s, _| {
            let k = build_kit_cached_for_state(s);
            let t = k.ext::<PocketTokens>();
            col().padding(10.0)
                .child(primary_btn("primary", "Apply", &k, &t, |_| {}))
                .child(secondary_btn("secondary", "Cancel", &k, &t, |_| {}))
        }, (300.0, 120.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for (key, hover, press) in [
            ("primary", t.brand_fill_hover, t.brand_fill_pressed),
            ("secondary", k.c.hover, k.c.pressed),
        ] {
            let rect = find_el(&rt, key).rect;
            let (x, y) = (rect[0] + 4.0, rect[1] + 4.0);
            rt.pointer_move(x, y);
            rt.frame(0.5);
            assert!(color_close(find_el(&rt, key).effective_fill.unwrap(), hover), "{key} hover");
            rt.pointer_down(x, y);
            rt.frame(0.5);
            assert!(color_close(find_el(&rt, key).effective_fill.unwrap(), press), "{key} press");
            assert_eq!(find_el(&rt, key).rect, rect);
            rt.pointer_up(x, y);
            rt.frame(0.5);
        }
    }

    #[test]
    fn t46_x79_every_widget_helper_focus_ring_return_space_and_rest_look() {
        let keys_and_names: [(&str, &str); 12] = [
            ("hdr-close", "Close"),
            ("w-primary", "Primary"),
            ("w-primary-icon", "Primary Icon"),
            ("w-secondary", "Secondary"),
            ("w-secondary-icon", "Secondary Icon"),
            ("w-danger-icon", "Danger Icon"),
            ("w-compact", "Compact"),
            ("w-compact-icon", "Compact Icon"),
            ("w-danger-compact-icon", "Danger Compact"),
            ("w-segment", "Segment"),
            ("w-choice", "Choice"),
            ("w-toggle", "Toggle Title"),
        ];
        thread_local! {
            static HELPER_COUNTS: RefCell<[usize; 12]> = const { RefCell::new([0; 12]) };
        }
        HELPER_COUNTS.with(|c| *c.borrow_mut() = [0; 12]);

        fn helpers_view(s: &DesktopState, _cx: &mut rune::Cx<DesktopState>) -> El {
            let k = build_kit_cached_for_state(s);
            let t = k.ext::<PocketTokens>();
            let bump = |idx: usize| {
                move |_: &mut DesktopState| {
                    HELPER_COUNTS.with(|c| c.borrow_mut()[idx] += 1);
                }
            };
            col()
                .w_full()
                .h_full()
                .padding(16.0)
                .gap(8.0)
                .child(modal_header("hdr", &icons::KEY, "Sheet", None, None, &k, &t))
                .child(primary_btn("w-primary", "Primary", &k, &t, bump(1)))
                .child(primary_icon_btn(
                    "w-primary-icon",
                    &icons::PLUS,
                    13.5,
                    "Primary Icon",
                    &k,
                    &t,
                    bump(2),
                ))
                .child(secondary_btn("w-secondary", "Secondary", &k, &t, bump(3)))
                .child(secondary_icon_btn(
                    "w-secondary-icon",
                    &icons::CPU,
                    13.0,
                    "Secondary Icon",
                    &k,
                    &t,
                    bump(4),
                ))
                .child(danger_icon_btn(
                    "w-danger-icon",
                    &icons::TRASH,
                    13.0,
                    "Danger Icon",
                    &k,
                    &t,
                    bump(5),
                ))
                .child(compact_btn("w-compact", "Compact", &k, &t, bump(6)))
                .child(compact_icon_btn(
                    "w-compact-icon",
                    &icons::RELOAD,
                    13.0,
                    "Compact Icon",
                    &k,
                    &t,
                    bump(7),
                ))
                .child(danger_compact_icon_btn(
                    "w-danger-compact-icon",
                    &icons::TRASH,
                    13.0,
                    "Danger Compact",
                    &k,
                    &t,
                    bump(8),
                ))
                .child(segment_item("w-segment", "Segment", false, &k, &t, bump(9)))
                .child(choice_pill("w-choice", "Choice", false, &k, &t, bump(10)))
                .child(toggle_row(
                    "w-toggle",
                    "Toggle Title",
                    "Toggle description text",
                    false,
                    &k,
                    &t,
                    bump(11),
                ))
        }

        let st = DesktopState::default();
        let k_ref = build_kit_cached_for_state(&st);
        let t_ref = *k_ref.ext::<PocketTokens>();
        let focus_ring_color = k_ref.c.border_focus;

        let mut rt = Runtime::new(st, helpers_view, (640.0, 640.0), Env::new(true, 1.0));
        for step in 0..3 {
            rt.frame(step as f64 * 0.25);
        }

        // Rest state: no focus ring painted and rest visual tokens stay intact.
        assert_eq!(find_el(&rt, "w-primary").fill, t_ref.brand_fill);
        assert_eq!(find_el(&rt, "w-primary").radius, t_ref.r_control);
        assert_eq!(find_el(&rt, "w-secondary").fill, t_ref.card);
        assert_eq!(find_el(&rt, "w-danger-icon").fill, t_ref.err_soft);
        assert_eq!(find_el(&rt, "w-compact-icon").fill, t_ref.card);
        assert_eq!(find_el(&rt, "hdr-close").rect[2], 36.0);
        assert_eq!(find_el(&rt, "hdr-close").rect[3], 36.0);
        assert_eq!(find_el(&rt, "hdr-close").help.as_deref(), Some("Close"));
        assert!(
            !has_kit_focus_ring(&mut rt, 0.75, focus_ring_color),
            "rest-state sheet buttons must not paint a focus ring"
        );

        // Tab through every helper in order; verify role, name, kit focus ring, Return, and Space.
        let mut clock = 1.0;
        for (idx, (key, expected_name)) in keys_and_names.iter().enumerate() {
            key_press(&mut rt, Key::Tab, &mut clock);
            assert_eq!(
                rt.presented_focus_key(),
                Some(*key),
                "Tab step {idx} must focus `{key}`"
            );
            let el = find_el(&rt, key);
            assert_eq!(el.role, "button", "`{key}` must have role button");
            assert!(el.focusable, "`{key}` must be focusable");
            assert!(el.focus_visible, "`{key}` must show keyboard focus");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(name, *expected_name, "`{key}` accessible name");
            assert!(
                has_kit_focus_ring(&mut rt, clock, focus_ring_color),
                "`{key}` must paint the kit focus ring when Tab-focused"
            );

            if idx == 0 {
                // `hdr-close` runs `close_modal`, clearing active_modal.
                rt.update(|st, _| st.app.active_modal = Some(ActiveModal::Providers));
                key_press(&mut rt, Key::Enter, &mut clock);
                assert!(
                    rt.state.app.active_modal.is_none(),
                    "Return on modal close button must close modal"
                );
                rt.update(|st, _| st.app.active_modal = Some(ActiveModal::Providers));
                key_press(&mut rt, Key::Text(" ".into()), &mut clock);
                assert!(
                    rt.state.app.active_modal.is_none(),
                    "Space on modal close button must close modal"
                );
            } else {
                key_press(&mut rt, Key::Enter, &mut clock);
                assert_eq!(
                    HELPER_COUNTS.with(|c| c.borrow()[idx]),
                    1,
                    "Return must activate `{key}`"
                );
                key_press(&mut rt, Key::Text(" ".into()), &mut clock);
                assert_eq!(
                    HELPER_COUNTS.with(|c| c.borrow()[idx]),
                    2,
                    "Space must activate `{key}`"
                );
            }
        }
    }

    #[test]
    fn t46_x79_providers_and_settings_a11y_audit_does_not_grow() {
        let (prov_st, _rx) = providers_state(false);
        let prov_rt = run(prov_st);
        let prov_issues = prov_rt.a11y_audit();
        assert!(
            prov_issues.len() <= BASELINE_PROVIDERS_A11Y_ISSUES,
            "X-79: Providers a11y issue count grew ({} > baseline {BASELINE_PROVIDERS_A11Y_ISSUES}): {prov_issues:#?}",
            prov_issues.len()
        );
        let prov_bad: Vec<_> = prov_issues
            .iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                )
            })
            .collect();
        assert!(
            prov_bad.is_empty(),
            "X-79: Providers sheet must have zero UnnamedControl/FocusRoleMismatch/LabelInNameMismatch issues: {prov_bad:#?}"
        );

        let set_rt = run(settings_state());
        let set_issues = set_rt.a11y_audit();
        assert!(
            set_issues.len() <= BASELINE_SETTINGS_A11Y_ISSUES,
            "X-79: Server Settings a11y issue count grew ({} > baseline {BASELINE_SETTINGS_A11Y_ISSUES}): {set_issues:#?}",
            set_issues.len()
        );
        let set_bad: Vec<_> = set_issues
            .iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                )
            })
            .collect();
        assert!(
            set_bad.is_empty(),
            "X-79: Server Settings sheet must have zero UnnamedControl/FocusRoleMismatch/LabelInNameMismatch issues: {set_bad:#?}"
        );
    }
}
