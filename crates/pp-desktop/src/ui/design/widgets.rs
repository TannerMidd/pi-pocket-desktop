use pp_protocol::types::DesignResolvedToken;
use rune::{Color, El, Icon, el, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::controls::Action;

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
    let label = label.into();
    let d = k.ext::<pp_design::DesignTokens>();
    if let Some(tone) = crate::ui::controls::badge_tone(fg, &d) {
        return pp_design::Badge::new(label)
            .tone(tone)
            .truncate_label(true)
            .build(pp_design::Ds::new(k, &d))
            .px(6.0)
            .py(1.5)
            .fill(bg)
            .border(1.0, border);
    }
    el().px(6.0)
        .py(1.5)
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, border)
        .fluid()
        .max_w_full()
        .child(
            text(label.clone())
                .help_when_truncated(label)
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
    let action = if primary {
        Action::primary(label)
    } else {
        Action::secondary(label)
    };
    action
        .key(key)
        .icon(icon, 12.5)
        .truncate_label()
        .small()
        .build(k, t, on_click)
        .min_h(26.0)
        .fluid()
}

pub(super) fn seg_btn(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    crate::ui::controls::choice(key, label, active, k, on_click)
        .radius(t.r_control)
        .fill(if active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.45)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { t.brand_soft } else { t.card_raised })
}
