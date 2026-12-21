use pp_protocol::types::{ExtensionModuleRow, ExtensionsResponse};
use rune::{Color, El, Icon, TextStyle, col, el, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::controls::Action;
use crate::ui::icons;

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

pub(super) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, _t: &PocketTokens) -> El {
    crate::ui::controls::badge(label, None, fg, bg, k)
}

pub(super) fn badge_pill_icon(
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    _t: &PocketTokens,
) -> El {
    crate::ui::controls::badge(label, Some((icon, icon_size)), fg, bg, k)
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
    Action::primary(label)
        .key(key)
        .disabled(disabled)
        .build(k, t, on_press)
        .min_w(38.0)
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
    Action::primary(label)
        .key(key)
        .icon(icon, icon_size)
        .build(k, t, on_press)
        .min_w(38.0)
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
    Action::secondary(label)
        .key(key)
        .disabled(disabled)
        .build(k, t, on_press)
        .min_w(38.0)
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
    Action::secondary(label)
        .key(key)
        .icon(icon, icon_size)
        .disabled(disabled)
        .build(k, t, on_press)
        .min_w(38.0)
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
    Action::danger(label)
        .key(key)
        .icon(icon, icon_size)
        .build(k, t, on_press)
        .min_w(38.0)
}
