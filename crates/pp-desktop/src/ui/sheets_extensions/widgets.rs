use pp_protocol::types::{ExtensionModuleRow, ExtensionsResponse};
use rune::{Color, El, Icon, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::ui::{icons, motion};

// ---------------------------------------------------------------------------
// Helpers & Shared Primitives
// ---------------------------------------------------------------------------

pub(super) fn is_drop_in(m: &ExtensionModuleRow) -> bool {
    let src = m.source.trim();
    src.eq_ignore_ascii_case("drop-in")
        || src.eq_ignore_ascii_case("dropin")
        || src.eq_ignore_ascii_case("gallery")
}

pub(super) fn resolve_selected_file<'a>(
    s: &'a DesktopState,
    ext: &'a ExtensionsResponse,
) -> Option<&'a str> {
    if let Some(sel) = s.app.selected_extension_file.as_deref()
        && ext.modules.iter().any(|m| m.file == sel)
    {
        return Some(sel);
    }
    ext.modules.first().map(|m| m.file.as_str())
}

pub(super) fn wrapped_text(content: impl Into<String>, font: TextStyle, color: Color) -> El {
    let s: String = content.into();
    col()
        .w_full()
        .min_w(0.0)
        .child(text(s).font(font).color(color).wrap())
}

pub(super) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(super) fn badge_pill_icon(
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

pub(super) fn icon_badge_pill(
    icon: &'static Icon,
    icon_size: f32,
    fg: Color,
    bg: Color,
    t: &PocketTokens,
) -> El {
    el().px(6.0)
        .py(3.0)
        .center()
        .radius(t.r_pill)
        .fill(bg)
        .child(icons::svg(icon, icon_size, fg))
}

pub(super) fn primary_button(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    primary_button_disabled(key, label, false, k, t, on_press)
}

pub(super) fn primary_button_disabled(
    key: impl Into<String>,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_w(38.0)
        .min_h(38.0)
        .px(16.0)
        .py(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(text(label).font(k.ty.ui_medium).color(t.brand_fill_ink));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(t.brand_fill_hover)
            .press_fill(t.brand_fill_pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

pub(super) fn primary_icon_button(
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
        .min_w(38.0)
        .min_h(38.0)
        .px(16.0)
        .py(8.0)
        .gap(7.0)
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

pub(super) fn secondary_button(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    secondary_button_disabled(key, label, false, k, t, on_press)
}

pub(super) fn secondary_button_disabled(
    key: impl Into<String>,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_w(38.0)
        .min_h(38.0)
        .px(15.0)
        .py(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(text(label).font(k.ty.ui_medium).color(t.text));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

pub(super) fn secondary_icon_button(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    secondary_icon_button_disabled(key, icon, icon_size, label, false, k, t, on_press)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn secondary_icon_button_disabled(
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
        .min_w(38.0)
        .min_h(38.0)
        .px(15.0)
        .py(8.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(icons::svg(icon, icon_size, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.text));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

pub(super) fn danger_icon_button(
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
        .min_w(38.0)
        .min_h(38.0)
        .px(15.0)
        .py(8.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .motion(motion::control())
        .hover_fill(t.err.alpha(0.22))
        .press_fill(t.err.alpha(0.32))
        .child(icons::svg(icon, icon_size, t.err).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.err));
    sheet_button(body, label, false, k, on_press)
}
