use pp_protocol::types::DesignResolvedToken;
use rune::{Color, El, Icon, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button_tx, sheet_toggle};

pub(super) fn token_color_hex<'a>(token: &'a DesignResolvedToken, mode: Option<&str>) -> Option<&'a str> {
    let mv = mode
        .and_then(|m| token.modes.get(m))
        .or_else(|| token.modes.values().next())?;
    mv.hex
        .as_deref()
        .filter(|s| s.trim().starts_with('#'))
        .or_else(|| {
            let css = mv.css.trim();
            css.starts_with('#').then_some(css)
        })
        .or_else(|| {
            mv.literal
                .as_deref()
                .map(str::trim)
                .filter(|s| s.starts_with('#'))
        })
        .or_else(|| {
            mv.value
                .as_str()
                .map(str::trim)
                .filter(|s| s.starts_with('#'))
        })
}

pub(super) fn token_display_value(token: &DesignResolvedToken, mode: Option<&str>) -> String {
    let Some(mv) = mode
        .and_then(|m| token.modes.get(m))
        .or_else(|| token.modes.values().next())
    else {
        return String::new();
    };
    if !mv.css.trim().is_empty() {
        mv.css.trim().to_string()
    } else if let Some(lit) = mv.literal.as_deref().filter(|s| !s.trim().is_empty()) {
        lit.trim().to_string()
    } else if let Some(hex) = mv.hex.as_deref().filter(|s| !s.trim().is_empty()) {
        hex.trim().to_string()
    } else if let Some(s) = mv.value.as_str() {
        s.to_string()
    } else if !mv.value.is_null() {
        mv.value.to_string()
    } else {
        String::new()
    }
}

pub(super) fn format_timestamp_short(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let secs = ms / 1000;
    let mins = (secs / 60) % 60;
    let hours = (secs / 3600) % 24;
    format!("{hours:02}:{mins:02} UTC")
}

pub(super) fn pill_badge(
    label: impl Into<String>,
    fg: Color,
    bg: Color,
    border: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    el().px(6.0)
        .py(1.5)
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, border)
        .fluid()
        .child(
            text(label.into())
                .font(k.text(crate::theme_kit::BADGE))
                .color(fg)
                .truncate()
                .fluid(),
        )
}

pub(super) fn small_action_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    label: &str,
    primary: bool,
    k: &Kit,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    small_action_btn_tx(key, icon, label, primary, k, t, move |st, _| on_click(st))
}

pub(super) fn small_action_btn_tx(
    key: impl Into<String>,
    icon: &'static Icon,
    label: &str,
    primary: bool,
    k: &Kit,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState, &mut rune::Tx) + 'static,
) -> El {
    let (fill, border, hover, fg, icon_fg) = if primary {
        (t.brand_fill, t.brand_fill, t.brand_fill_hover, t.brand_fill_ink, t.brand_fill_ink)
    } else {
        (t.card, t.hair_strong, t.card_raised, t.text, t.muted)
    };
    let body = row()
        .key(key.into())
        .min_w(24.0)
        .min_h(26.0)
        .py(2.0)
        .px(8.5)
        .gap(5.0)
        .items_center()
        .fluid()
        .radius(t.r_control)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .press_fill(if primary { t.brand_fill_pressed } else { k.c.pressed })
        .motion(crate::ui::motion::control())
        .child(icons::svg(icon, 12.5, icon_fg).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(fg).truncate().fluid());
    sheet_button_tx(body, label, false, k, on_click)
}

pub(super) fn seg_btn(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = el()
        .key(key.into())
        .min_w(24.0)
        .min_h(24.0)
        .py(2.0)
        .px(8.0)
        .center()
        .radius(t.r_control)
        .fill(if active { t.brand_soft } else { Color::TRANSPARENT })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.45)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { t.brand_soft } else { t.card_raised })
        .child(
            text(label)
                .font(if active { k.ty.small_medium } else { k.ty.small })
                .color(if active { t.brand } else { t.muted }),
        );
    sheet_toggle(body, label, None, active, k, on_click)
}
