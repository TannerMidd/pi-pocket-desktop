//! Interactive action and choice primitives: [`Button`], [`IconButton`], [`Toggle`],
//! [`Switch`], [`Checkbox`], and [`SegmentedControl`].

use std::rc::Rc;

use rune::{Color, Cursor, El, Orientation, Shadow, Tx, el, row, text};
use rune_kit::headless;

use crate::a11y::{
    FocusGroupConfig, MIN_HIT_TARGET, apply_focus_group, ensure_hit_target_size, focus_ring,
    focus_ring_inset,
};
use crate::icons::IconId;
use crate::tokens::{
    DesignTokens, WCAG_AA_TEXT, composite_over, contrast_over, ensure_contrast,
    ensure_contrast_on_all, relative_luminance,
};

use super::{Availability, ControlSize, Ds};

/// Visual intent for [`Button`] and [`IconButton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Ghost,
    Danger,
    /// Low-emphasis destructive surface (`status.err_soft` fill, AA-calibrated danger ink,
    /// and `status.err_line` hairline).
    DangerSoft,
}

struct ButtonColors {
    fill: Color,
    hover: Color,
    press: Color,
    ink: Color,
    shortcut_ink: Color,
    border: Color,
    top_lip: Option<Color>,
}

/// Target secondary mix weight for optional button shortcut hints (matching `0.75` alpha
/// over the button's resting fill whenever that preserves WCAG 2.1 AA >= 4.5:1).
const BUTTON_SHORTCUT_MIX: f32 = 0.75;

/// Resolves an opaque secondary shortcut ink that softens `ink` toward `ref_surface`
/// (preserving visual hierarchy below the primary label) while guaranteeing WCAG 2.1 AA
/// (`>= 4.5:1`) against every effective state surface in `surfaces`.
fn resolve_shortcut_ink(
    ink: Color,
    ref_surface: Color,
    surfaces: &[Color],
    darken_fg: bool,
) -> Color {
    let min_cr = |c: Color| -> f32 {
        surfaces
            .iter()
            .map(|&s| contrast_over(c, s))
            .fold(f32::INFINITY, f32::min)
    };

    let soft = composite_over(ink.alpha(BUTTON_SHORTCUT_MIX), ref_surface);
    if min_cr(soft) >= WCAG_AA_TEXT {
        return soft;
    }

    let full = Color { a: 1.0, ..ink };
    if min_cr(full) >= WCAG_AA_TEXT {
        let mut lo = BUTTON_SHORTCUT_MIX;
        let mut hi = 1.0_f32;
        let mut best = full;
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            let cand = composite_over(ink.alpha(mid), ref_surface);
            if min_cr(cand) >= WCAG_AA_TEXT {
                best = cand;
                hi = mid;
            } else {
                lo = mid;
            }
        }
        return best;
    }

    ensure_contrast_on_all(soft, surfaces, WCAG_AA_TEXT, darken_fg)
}

fn button_colors(variant: ButtonVariant, ds: Ds<'_>) -> ButtonColors {
    let t = ds.tokens;
    let pane = t.surface.pane;
    match variant {
        ButtonVariant::Primary => {
            let fill = t.accent.fill;
            let hover = t.accent.fill_hover;
            let press = t.accent.fill_pressed;
            let ink = t.accent.ink;
            let darken_fg = relative_luminance(ink) < relative_luminance(fill);
            let shortcut_ink = resolve_shortcut_ink(ink, fill, &[fill, hover, press], darken_fg);
            ButtonColors {
                fill,
                hover,
                press,
                ink,
                shortcut_ink,
                border: Color::TRANSPARENT,
                top_lip: if t.surface.lip.a > 0.0 {
                    Some(t.surface.lip)
                } else {
                    None
                },
            }
        }
        ButtonVariant::Secondary => {
            let fill = t.surface.card_2;
            let raw_hover = composite_over(t.surface.hover, fill);
            let raw_press = composite_over(t.surface.pressed, fill);
            let ink = if contrast_over(t.ink.text, fill) >= WCAG_AA_TEXT {
                t.ink.text
            } else {
                ensure_contrast(t.ink.text, fill, WCAG_AA_TEXT, t.is_light)
            };
            let fill_is_darker = relative_luminance(fill) < relative_luminance(ink);
            let hover = if contrast_over(ink, raw_hover) >= WCAG_AA_TEXT {
                raw_hover
            } else {
                ensure_contrast(raw_hover, ink, WCAG_AA_TEXT, fill_is_darker)
            };
            let press = if contrast_over(ink, raw_press) >= WCAG_AA_TEXT {
                raw_press
            } else {
                ensure_contrast(raw_press, ink, WCAG_AA_TEXT, fill_is_darker)
            };
            let shortcut_ink =
                resolve_shortcut_ink(ink, fill, &[fill, hover, press], !fill_is_darker);
            ButtonColors {
                fill,
                hover,
                press,
                ink,
                shortcut_ink,
                border: composite_over(t.border.hair_2, pane),
                top_lip: None,
            }
        }
        ButtonVariant::Ghost => {
            let ink = t.ink.body;
            let content_surfaces = [pane, t.surface.card, t.surface.sheet];
            let mut hover = t.surface.hover;
            let mut press = t.surface.pressed;
            let fill_is_darker = relative_luminance(pane) < relative_luminance(ink);
            let passes_content = |state_fill: Color| {
                content_surfaces
                    .iter()
                    .all(|&s| contrast_over(ink, composite_over(state_fill, s)) >= WCAG_AA_TEXT)
            };
            if !passes_content(hover) {
                hover = ensure_contrast(
                    composite_over(hover, pane),
                    ink,
                    WCAG_AA_TEXT,
                    fill_is_darker,
                );
            }
            if !passes_content(press) {
                press = ensure_contrast(
                    composite_over(press, pane),
                    ink,
                    WCAG_AA_TEXT,
                    fill_is_darker,
                );
            }
            let ghost_surfaces = [
                pane,
                composite_over(hover, pane),
                composite_over(press, pane),
                t.surface.card,
                composite_over(hover, t.surface.card),
                composite_over(press, t.surface.card),
                t.surface.sheet,
                composite_over(hover, t.surface.sheet),
                composite_over(press, t.surface.sheet),
            ];
            let shortcut_ink = resolve_shortcut_ink(ink, pane, &ghost_surfaces, !fill_is_darker);
            ButtonColors {
                fill: Color::TRANSPARENT,
                hover,
                press,
                ink,
                shortcut_ink,
                border: Color::TRANSPARENT,
                top_lip: None,
            }
        }
        ButtonVariant::Danger => {
            let fill = t.status.err;
            let ink = t.status.err_ink;
            let fill_is_darker = relative_luminance(fill) < relative_luminance(ink);
            let raw_hover = composite_over(Color::WHITE.alpha(0.10), fill);
            let raw_press = composite_over(Color::BLACK.alpha(0.14), fill);
            let hover = if contrast_over(ink, raw_hover) >= WCAG_AA_TEXT {
                raw_hover
            } else {
                ensure_contrast(raw_hover, ink, WCAG_AA_TEXT, fill_is_darker)
            };
            let press = if contrast_over(ink, raw_press) >= WCAG_AA_TEXT {
                raw_press
            } else {
                ensure_contrast(raw_press, ink, WCAG_AA_TEXT, fill_is_darker)
            };
            let shortcut_ink =
                resolve_shortcut_ink(ink, fill, &[fill, hover, press], !fill_is_darker);
            ButtonColors {
                fill,
                hover,
                press,
                ink,
                shortcut_ink,
                border: Color::TRANSPARENT,
                top_lip: None,
            }
        }
        ButtonVariant::DangerSoft => {
            let fill = composite_over(t.status.err_soft, pane);
            let mut hover = composite_over(t.status.err.alpha(0.22), pane);
            let mut press = composite_over(t.status.err.alpha(0.32), pane);
            let mut ink = ensure_contrast_on_all(
                t.status.err,
                &[fill, hover, press],
                WCAG_AA_TEXT,
                t.is_light,
            );
            let passes_all = |fg: Color, f: Color, h: Color, p: Color| {
                contrast_over(fg, f) >= WCAG_AA_TEXT
                    && contrast_over(fg, h) >= WCAG_AA_TEXT
                    && contrast_over(fg, p) >= WCAG_AA_TEXT
            };
            if !passes_all(ink, fill, hover, press) {
                ink = ensure_contrast(t.status.err, fill, WCAG_AA_TEXT, t.is_light);
                let fill_is_darker = relative_luminance(fill) < relative_luminance(ink);
                if contrast_over(ink, hover) < WCAG_AA_TEXT {
                    hover = ensure_contrast(hover, ink, WCAG_AA_TEXT, fill_is_darker);
                }
                if contrast_over(ink, press) < WCAG_AA_TEXT {
                    press = ensure_contrast(press, ink, WCAG_AA_TEXT, fill_is_darker);
                }
            }
            let darken_fg = relative_luminance(ink) < relative_luminance(fill);
            let shortcut_ink = resolve_shortcut_ink(ink, fill, &[fill, hover, press], darken_fg);
            ButtonColors {
                fill,
                hover,
                press,
                ink,
                shortcut_ink,
                border: composite_over(t.status.err_line, pane),
                top_lip: None,
            }
        }
    }
}

/// 1. State-free labeled action button (`role="button"`).
pub struct Button<'a> {
    key: String,
    label: String,
    a11y_label: Option<String>,
    tooltip: Option<String>,
    variant: ButtonVariant,
    size: ControlSize,
    icon: Option<IconId>,
    trailing_icon: Option<IconId>,
    shortcut: Option<String>,
    availability: Availability<'a>,
    full_width: bool,
    truncate_label: bool,
}

impl<'a> Button<'a> {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            a11y_label: None,
            tooltip: None,
            variant: ButtonVariant::Secondary,
            size: ControlSize::Md,
            icon: None,
            trailing_icon: None,
            shortcut: None,
            availability: Availability::Enabled,
            full_width: false,
            truncate_label: false,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    pub fn danger_soft(self) -> Self {
        self.variant(ButtonVariant::DangerSoft)
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn trailing_icon(mut self, icon: IconId) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    pub fn tooltip(mut self, tip: impl Into<String>) -> Self {
        self.tooltip = Some(tip.into());
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn aria_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }

    pub fn availability(mut self, availability: Availability<'a>) -> Self {
        self.availability = availability;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        if disabled {
            self.availability = Availability::Disabled;
        }
        self
    }

    pub fn full_width(mut self, full: bool) -> Self {
        self.full_width = full;
        self
    }

    /// Truncates the visible label on a single line with an ellipsis (`…`) when constrained inside
    /// a narrow container, while keeping icons, shortcut hints, and the full accessible name
    /// intact (default `false`).
    pub fn truncate_label(mut self, truncate: bool) -> Self {
        self.truncate_label = truncate;
        self
    }

    /// Builds the button with a state callback `on_press: Fn(&mut S)`.
    pub fn build<S: 'static>(self, ds: Ds<'_>, on_press: impl Fn(&mut S) + 'static) -> El {
        self.build_tx(ds, move |s, _| on_press(s))
    }

    /// Builds the button with a `(state, tx)` callback for focus or scroll commands.
    pub fn build_tx<S: 'static>(
        self,
        ds: Ds<'_>,
        on_press: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> El {
        let t = ds.tokens;
        let colors = button_colors(self.variant, ds);
        let px = t.space.sx(self.size.pad_x()).max(8.0);
        let py = t.space.sy(self.size.pad_y()).max(2.0);
        let min_h = self.size.min_height().max(MIN_HIT_TARGET);
        let font = match self.size {
            ControlSize::Sm => ds.ty.small_medium,
            ControlSize::Md | ControlSize::Lg => ds.ty.ui_medium,
        };

        let mut inner = row()
            .key(self.key)
            .items_center()
            .justify_center()
            .gap(t.space.sx(6.0).max(4.0))
            .px(px)
            .py(py)
            .radius(t.radius.control)
            .fill(colors.fill);

        if self.full_width {
            inner = inner.w_full();
        }
        if self.truncate_label {
            inner = inner.shrink().max_w_full();
        }
        if colors.border.a > 0.0 {
            inner = inner.border(1.0, colors.border);
        }
        if let Some(lip) = colors.top_lip {
            inner = inner.box_shadow(Shadow {
                x: 0.0,
                y: 1.0,
                blur: 0.0,
                spread: 0.0,
                color: lip,
                inset: true,
            });
        }

        if let Some(icon) = self.icon {
            inner = inner.child(icon.render(self.size.icon_pt(), colors.ink).a11y_hidden());
        }
        let mut label_el = text(self.label.clone()).font(font).color(colors.ink);
        if self.truncate_label {
            label_el = label_el.truncate();
            if self.tooltip.is_none() && !matches!(self.availability, Availability::Blocked(_)) {
                label_el = label_el.help_when_truncated(self.label.clone());
            }
        }
        inner = inner.child(label_el);
        if let Some(icon) = self.trailing_icon {
            inner = inner.child(icon.render(self.size.icon_pt(), colors.ink).a11y_hidden());
        }

        if let Some(ref sc) = self.shortcut {
            inner = inner.child(
                text(sc.clone())
                    .font(ds.ty.keycap)
                    .color(colors.shortcut_ink)
                    .a11y_hidden(),
            );
        }

        if let Some(tip) = self.tooltip {
            inner = inner.help(tip);
        }

        let inner = ensure_hit_target_size(inner, MIN_HIT_TARGET, min_h);
        let a11y_name = self.a11y_label.unwrap_or(self.label);

        match self.availability {
            Availability::Enabled => {
                let visual = focus_ring(
                    inner
                        .hover_fill(colors.hover)
                        .press_fill(colors.press)
                        .motion(t.motion.control_spring())
                        .cursor(Cursor::Pointer)
                        .hit(),
                    t,
                );
                let mut b = headless::Button::new(visual)
                    .label(a11y_name)
                    .press_on_return(true)
                    .on_press(on_press);
                if let Some(sc) = self.shortcut {
                    b = b.shortcut(sc);
                }
                b.build()
            }
            Availability::Disabled => headless::Button::new(inner.opacity(0.48))
                .label(a11y_name)
                .disabled(true)
                .build(),
            Availability::Blocked(reason) => {
                let visual = focus_ring(inner.opacity(0.48).help(reason), t);
                headless::Button::new(visual)
                    .label(a11y_name)
                    .description(reason)
                    .aria_disabled(true)
                    .build()
            }
            Availability::Busy => {
                let visual = focus_ring(inner.opacity(0.76).busy(true), t);
                headless::Button::new(visual)
                    .label(a11y_name)
                    .aria_disabled(true)
                    .build()
            }
        }
    }
}

/// 2. State-free icon-only button (`>= 24×24pt` target floor, mandatory accessible name).
pub struct IconButton<'a> {
    key: String,
    icon: IconId,
    label: String,
    variant: ButtonVariant,
    size: ControlSize,
    availability: Availability<'a>,
    tooltip: Option<String>,
}

impl<'a> IconButton<'a> {
    pub fn new(key: impl Into<String>, icon: IconId, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            icon,
            label: label.into(),
            variant: ButtonVariant::Ghost,
            size: ControlSize::Md,
            availability: Availability::Enabled,
            tooltip: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn availability(mut self, availability: Availability<'a>) -> Self {
        self.availability = availability;
        self
    }

    pub fn tooltip(mut self, tip: impl Into<String>) -> Self {
        self.tooltip = Some(tip.into());
        self
    }

    pub fn build<S: 'static>(self, ds: Ds<'_>, on_press: impl Fn(&mut S) + 'static) -> El {
        self.build_tx(ds, move |s, _| on_press(s))
    }

    pub fn build_tx<S: 'static>(
        self,
        ds: Ds<'_>,
        on_press: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> El {
        let t = ds.tokens;
        let colors = button_colors(self.variant, ds);
        let box_dim: f32 = match self.size {
            ControlSize::Sm => 28.0_f32,
            ControlSize::Md => 32.0_f32,
            ControlSize::Lg => 38.0_f32,
        }
        .max(MIN_HIT_TARGET);

        let a11y_name = if self.label.trim().is_empty() {
            self.icon.accessible_name().to_string()
        } else {
            self.label
        };

        let mut base = row()
            .key(self.key)
            .size(box_dim, box_dim)
            .center()
            .radius(t.radius.control)
            .fill(colors.fill)
            .child(self.icon.render(self.size.icon_pt(), colors.ink));

        if colors.border.a > 0.0 {
            base = base.border(1.0, colors.border);
        }
        if let Some(tip) = self.tooltip {
            base = base.help(tip);
        }
        let base = ensure_hit_target_size(base, MIN_HIT_TARGET, MIN_HIT_TARGET);

        match self.availability {
            Availability::Enabled => {
                let visual = focus_ring(
                    base.hover_fill(colors.hover)
                        .press_fill(colors.press)
                        .motion(t.motion.control_spring())
                        .cursor(Cursor::Pointer)
                        .hit(),
                    t,
                );
                headless::Button::new(visual)
                    .label(a11y_name)
                    .press_on_return(true)
                    .on_press(on_press)
                    .build()
            }
            Availability::Disabled => headless::Button::new(base.opacity(0.48))
                .label(a11y_name)
                .disabled(true)
                .build(),
            Availability::Blocked(reason) => {
                let visual = focus_ring(base.opacity(0.48).help(reason), t);
                headless::Button::new(visual)
                    .label(a11y_name)
                    .description(reason)
                    .aria_disabled(true)
                    .build()
            }
            Availability::Busy => {
                let visual = focus_ring(base.opacity(0.76).busy(true), t);
                headless::Button::new(visual)
                    .label(a11y_name)
                    .aria_disabled(true)
                    .build()
            }
        }
    }
}

/// 3. State-free pressable toggle button (`role="button"`, `aria-pressed`).
pub struct Toggle {
    key: String,
    label: String,
    a11y_label: Option<String>,
    description: Option<String>,
    tooltip: Option<String>,
    pressed: bool,
    icon: Option<IconId>,
    disabled: bool,
    inset_ring: bool,
    size: ControlSize,
    truncate_label: bool,
}

impl Toggle {
    pub fn new(key: impl Into<String>, label: impl Into<String>, pressed: bool) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            a11y_label: None,
            description: None,
            tooltip: None,
            pressed,
            icon: None,
            disabled: false,
            inset_ring: false,
            size: ControlSize::Md,
            truncate_label: false,
        }
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn aria_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn tooltip(mut self, tip: impl Into<String>) -> Self {
        self.tooltip = Some(tip.into());
        self
    }

    pub fn inset_ring(mut self, inset: bool) -> Self {
        self.inset_ring = inset;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Truncates the visible label on a single line with an ellipsis (`…`) when constrained inside
    /// a narrow container, while keeping the leading icon and full accessible name intact
    /// (default `false`).
    pub fn truncate_label(mut self, truncate: bool) -> Self {
        self.truncate_label = truncate;
        self
    }

    pub fn build<S: 'static>(self, ds: Ds<'_>, on_toggle: impl Fn(&mut S) + 'static) -> El {
        self.build_tx(ds, move |s, _| on_toggle(s))
    }

    /// Builds the toggle with a `(state, tx)` callback for focus or scroll commands.
    pub fn build_tx<S: 'static>(
        self,
        ds: Ds<'_>,
        on_toggle: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> El {
        let t = ds.tokens;
        let fill = if self.pressed {
            t.surface.card_2
        } else {
            Color::TRANSPARENT
        };
        let border = if self.pressed {
            t.accent.line
        } else {
            composite_over(t.border.hair_2, t.surface.pane)
        };
        let ink = if self.pressed {
            t.ink.text
        } else {
            t.ink.muted
        };
        let font = match self.size {
            ControlSize::Sm => ds.ty.small_medium,
            ControlSize::Md | ControlSize::Lg => ds.ty.ui_medium,
        };

        let mut content = row()
            .key(self.key)
            .items_center()
            .justify_center()
            .gap(t.space.sx(6.0).max(4.0))
            .px(t.space.sx(self.size.pad_x()).max(8.0))
            .py(t.space.sy(self.size.pad_y()).max(2.0))
            .radius(t.radius.control)
            .fill(fill)
            .border(1.0, border);

        if self.truncate_label {
            content = content.shrink().max_w_full();
        }

        if let Some(icon) = self.icon {
            content = content.child(icon.render(self.size.icon_pt(), ink).a11y_hidden());
        }
        let mut label_el = text(self.label.clone()).font(font).color(ink);
        if self.truncate_label {
            label_el = label_el.truncate();
            if self.tooltip.is_none() {
                label_el = label_el.help_when_truncated(self.label.clone());
            }
        }
        content = content.child(label_el);
        if let Some(tip) = self.tooltip {
            content = content.help(tip);
        }
        let content = ensure_hit_target_size(content, MIN_HIT_TARGET, self.size.min_height());
        let a11y_name = self.a11y_label.unwrap_or(self.label);

        if self.disabled {
            let mut toggle = headless::Toggle::new(self.pressed, content.opacity(0.48))
                .label(a11y_name)
                .disabled(true);
            if let Some(desc) = self.description {
                toggle = toggle.description(desc);
            }
            toggle.build()
        } else {
            let interactive = content
                .hover_fill(t.surface.hover)
                .press_fill(t.surface.pressed)
                .motion(t.motion.control_spring())
                .cursor(Cursor::Pointer)
                .hit();
            let visual = if self.inset_ring {
                focus_ring_inset(interactive, t)
            } else {
                focus_ring(interactive, t)
            };
            let mut toggle = headless::Toggle::new(self.pressed, visual)
                .label(a11y_name)
                .press_on_return(true)
                .on_toggle_tx(on_toggle);
            if let Some(desc) = self.description {
                toggle = toggle.description(desc);
            }
            toggle.build()
        }
    }
}

/// 4. State-free binary switch (`role="switch"`, `aria-checked`) with retargetable spring thumb.
pub struct Switch {
    key: String,
    label: String,
    checked: bool,
    disabled: bool,
    show_label: bool,
}

impl Switch {
    pub fn new(key: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            checked,
            disabled: false,
            show_label: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn show_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }

    /// Decorative (`a11y_hidden`) switch track for full-row toggles where the enclosing row owns
    /// the interactive role and single keyboard Tab stop.
    pub fn track_visual(t: &DesignTokens, checked: bool, inset: bool) -> El {
        let pad = if inset { 2.0 } else { 3.0 };
        let rest_fill = if inset {
            t.surface.code_bg
        } else {
            t.surface.field
        };
        let track_fill = if checked { t.accent.fill } else { rest_fill };
        let track_border = if checked {
            t.accent.fill
        } else {
            t.border.control_ui
        };
        let thumb_color = if checked { t.accent.ink } else { t.ink.text };
        let thumb = t.motion.apply_switch_thumb(
            el().size(14.0, 14.0)
                .radius(t.radius.pill)
                .fill(thumb_color),
            16.0,
            checked,
        );
        row()
            .size(32.0 + pad * 2.0, 16.0 + pad * 2.0)
            .px(pad)
            .items_center()
            .justify_start()
            .radius(t.radius.pill)
            .fill(track_fill)
            .border(1.0, track_border)
            .motion(t.motion.control_spring())
            .a11y_hidden()
            .child(thumb)
    }

    pub fn build<S: 'static>(self, ds: Ds<'_>, on_toggle: impl Fn(&mut S) + 'static) -> El {
        let t = ds.tokens;
        let track_fill = if self.checked {
            t.accent.fill
        } else {
            t.surface.field
        };
        let track_border = if self.checked {
            t.accent.fill
        } else {
            t.border.control_ui
        };
        let thumb_color = if self.checked {
            t.accent.ink
        } else {
            t.ink.text
        };

        let thumb = t.motion.apply_switch_thumb(
            el().key(format!("{}-thumb", self.key))
                .size(14.0, 14.0)
                .radius(t.radius.pill)
                .fill(thumb_color),
            16.0,
            self.checked,
        );

        let track = row()
            .size(36.0, 20.0)
            .px(2.0)
            .items_center()
            .radius(t.radius.pill)
            .fill(track_fill)
            .border(1.0, track_border)
            .motion(t.motion.control_spring())
            .child(thumb);

        let mut target = row()
            .key(self.key)
            .items_center()
            .gap(t.space.sx(8.0).max(6.0))
            .child(track);

        if self.show_label {
            target = target.child(text(self.label.clone()).font(ds.ty.ui).color(t.ink.body));
        }

        // Enforce >= 24pt vertical & horizontal hit target around the 36×20 visual track.
        let target = ensure_hit_target_size(target, 36.0, MIN_HIT_TARGET);

        if self.disabled {
            headless::Switch::new(self.checked, target.opacity(0.48))
                .label(self.label)
                .disabled(true)
                .build()
        } else {
            let visual = focus_ring(target.cursor(Cursor::Pointer).hit(), t);
            headless::Switch::new(self.checked, visual)
                .label(self.label)
                .press_on_return(true)
                .on_toggle(on_toggle)
                .build()
        }
    }
}

/// 5. State-free checkbox (`role="checkbox"`, supports checked and indeterminate states).
pub struct Checkbox {
    key: String,
    label: String,
    checked: bool,
    indeterminate: bool,
    disabled: bool,
    show_label: bool,
}

impl Checkbox {
    pub fn new(key: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            checked,
            indeterminate: false,
            disabled: false,
            show_label: true,
        }
    }

    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        self.indeterminate = indeterminate;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn show_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }

    /// Decorative (`a11y_hidden`) checkbox box for full-row selection items where the enclosing
    /// row owns the interactive role and single keyboard Tab stop.
    pub fn indicator_visual(t: &DesignTokens, checked: bool, indeterminate: bool) -> El {
        let active = checked || indeterminate;
        let box_fill = if active {
            t.accent.fill
        } else {
            t.surface.field
        };
        let box_border = if active {
            t.accent.fill
        } else {
            t.border.control_ui
        };
        let mut glyph_box = row()
            .size(18.0, 18.0)
            .center()
            .radius(t.radius.tag)
            .fill(box_fill)
            .border(1.0, box_border)
            .motion(t.motion.control_spring())
            .a11y_hidden();
        if indeterminate {
            glyph_box = glyph_box.child(IconId::Minus.render(12.0, t.accent.ink));
        } else if checked {
            glyph_box = glyph_box.child(IconId::Check.render(12.0, t.accent.ink));
        }
        glyph_box
    }

    pub fn build<S: 'static>(self, ds: Ds<'_>, on_toggle: impl Fn(&mut S) + 'static) -> El {
        let t = ds.tokens;
        let active = self.checked || self.indeterminate;
        let box_fill = if active {
            t.accent.fill
        } else {
            t.surface.field
        };
        let box_border = if active {
            t.accent.fill
        } else {
            t.border.control_ui
        };

        let mut glyph_box = row()
            .size(18.0, 18.0)
            .center()
            .radius(t.radius.tag)
            .fill(box_fill)
            .border(1.0, box_border)
            .motion(t.motion.control_spring());

        if self.indeterminate {
            glyph_box = glyph_box.child(IconId::Minus.render(12.0, t.accent.ink));
        } else if self.checked {
            glyph_box = glyph_box.child(IconId::Check.render(12.0, t.accent.ink));
        }

        let mut target = row()
            .key(self.key)
            .items_center()
            .gap(t.space.sx(8.0).max(6.0))
            .child(glyph_box);

        if self.show_label {
            target = target.child(text(self.label.clone()).font(ds.ty.ui).color(t.ink.body));
        }

        let target = ensure_hit_target_size(target, MIN_HIT_TARGET, MIN_HIT_TARGET);

        if self.disabled {
            headless::Checkbox::new(self.checked, target.opacity(0.48))
                .indeterminate(self.indeterminate)
                .label(self.label)
                .disabled(true)
                .build()
        } else {
            let visual = focus_ring(target.cursor(Cursor::Pointer).hit(), t);
            headless::Checkbox::new(self.checked, visual)
                .indeterminate(self.indeterminate)
                .label(self.label)
                .on_toggle(on_toggle)
                .build()
        }
    }
}

/// One option inside a [`SegmentedControl`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentItem {
    pub id: String,
    pub label: String,
    pub disabled: bool,
}

impl SegmentItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// 6. State-free mutually exclusive segmented control (`role="radiogroup"`, native Rune
/// roving `focus_group` with single Tab stop, horizontal arrows, Home/End, disabled-item skipping,
/// wraparound, and selection-follows-focus by default).
pub struct SegmentedControl {
    key: String,
    label: String,
    items: Vec<SegmentItem>,
    selected: usize,
    wrap: bool,
    manual_activation: bool,
}

impl SegmentedControl {
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        items: Vec<SegmentItem>,
        selected: usize,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            items,
            selected,
            wrap: true,
            manual_activation: false,
        }
    }

    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// When `true`, arrow/Home/End keys move focus without selecting until Enter/Space is pressed.
    pub fn manual_activation(mut self, manual: bool) -> Self {
        self.manual_activation = manual;
        self
    }

    pub fn build<S: 'static>(self, ds: Ds<'_>, on_select: impl Fn(&mut S, usize) + 'static) -> El {
        let t = ds.tokens;
        let on_select = Rc::new(on_select);
        let group_cfg = FocusGroupConfig {
            wrap: self.wrap,
            follows_selection: !self.manual_activation,
            ..FocusGroupConfig::radio_group()
        };

        let mut track = apply_focus_group(
            row()
                .key(self.key.clone())
                .role("radiogroup")
                .label(self.label)
                .orientation(Orientation::Horizontal)
                .items_center()
                .gap(2.0)
                .padding(3.0)
                .radius(t.radius.control)
                .fill(t.surface.field)
                .border(1.0, composite_over(t.border.hair, t.surface.pane)),
            group_cfg,
        );

        let total = self.items.len();
        for (idx, item) in self.items.into_iter().enumerate() {
            let is_selected = idx == self.selected;
            let seg_key = format!("{}-seg-{}", self.key, item.id);
            let fill = if is_selected {
                t.surface.raised
            } else {
                Color::TRANSPARENT
            };
            let ink = if is_selected { t.ink.text } else { t.ink.muted };

            let mut seg = row()
                .key(seg_key)
                .items_center()
                .justify_center()
                .px(t.space.sx(10.0).max(8.0))
                .py(t.space.sy(4.0).max(2.0))
                .radius(t.radius.seg)
                .fill(fill)
                .child(text(item.label.clone()).font(ds.ty.small_medium).color(ink));

            if is_selected && t.surface.lip.a > 0.0 {
                seg = seg.box_shadow(Shadow {
                    x: 0.0,
                    y: 1.0,
                    blur: 0.0,
                    spread: 0.0,
                    color: t.surface.lip,
                    inset: true,
                });
            }

            let seg = ensure_hit_target_size(seg, MIN_HIT_TARGET, MIN_HIT_TARGET);
            let built = if item.disabled {
                seg.role("radio")
                    .label(item.label)
                    .checked(is_selected)
                    .position_in_set(idx + 1, total)
                    .disabled(true)
                    .opacity(0.48)
            } else {
                let cb = Rc::clone(&on_select);
                let interactive = focus_ring_inset(
                    seg.hover_fill(if is_selected {
                        t.surface.raised
                    } else {
                        t.surface.hover
                    })
                    .motion(t.motion.switch_spring())
                    .cursor(Cursor::Pointer)
                    .hit(),
                    t,
                );
                headless::Button::new(interactive)
                    .label(item.label)
                    .press_on_return(true)
                    .on_press(move |s: &mut S| cb(s, idx))
                    .build()
                    .role("radio")
                    .checked(is_selected)
                    .focus_selected(is_selected)
                    .position_in_set(idx + 1, total)
            };

            track = track.child(built);
        }

        track
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::MotionPref;
    use crate::tokens::{
        AccentHue, Density, PaletteSpec, ThemeLook, ThemeMode, ThemeSpec, resolve_theme,
    };

    fn assert_danger_soft_aa(name: &str, spec: ThemeSpec) -> (f32, f32, f32) {
        let resolved = resolve_theme(&spec);
        let ds = Ds::from_resolved(&resolved);
        let colors = button_colors(ButtonVariant::DangerSoft, ds);
        let t = ds.tokens;

        let rest_cr = contrast_over(colors.ink, colors.fill);
        let hover_cr = contrast_over(colors.ink, colors.hover);
        let press_cr = contrast_over(colors.ink, colors.press);

        for (state, fill, cr) in [
            ("rest", colors.fill, rest_cr),
            ("hover", colors.hover, hover_cr),
            ("press", colors.press, press_cr),
        ] {
            assert!(
                cr >= WCAG_AA_TEXT,
                "{name}: DangerSoft {state} contrast {cr:.3} < {WCAG_AA_TEXT} (ink={:?}, fill={:?})",
                colors.ink,
                fill
            );
            let sc_cr = contrast_over(colors.shortcut_ink, fill);
            assert!(
                sc_cr >= WCAG_AA_TEXT,
                "{name}: DangerSoft {state} shortcut contrast {sc_cr:.3} < {WCAG_AA_TEXT} (shortcut_ink={:?}, fill={:?})",
                colors.shortcut_ink,
                fill
            );
            // Also verify after compositing over every content surface (pane, card, sheet).
            for (surface_name, surface) in [
                ("pane", t.surface.pane),
                ("card", t.surface.card),
                ("sheet", t.surface.sheet),
            ] {
                let eff_fill = composite_over(fill, surface);
                let eff_cr = contrast_over(colors.ink, eff_fill);
                assert!(
                    eff_cr >= WCAG_AA_TEXT,
                    "{name}: DangerSoft {state} over {surface_name} contrast {eff_cr:.3} < {WCAG_AA_TEXT}"
                );
                let eff_sc_cr = contrast_over(colors.shortcut_ink, eff_fill);
                assert!(
                    eff_sc_cr >= WCAG_AA_TEXT,
                    "{name}: DangerSoft {state} shortcut over {surface_name} contrast {eff_sc_cr:.3} < {WCAG_AA_TEXT}"
                );
            }
        }
        (rest_cr, hover_cr, press_cr)
    }

    #[test]
    fn danger_soft_meets_wcag_aa_across_looks_palettes_and_custom_red() {
        let pocket_dark = assert_danger_soft_aa("pocket-dark", ThemeSpec::pocket_dark());
        let pocket_light = assert_danger_soft_aa("pocket-light", ThemeSpec::pocket_light());
        let lantern = assert_danger_soft_aa("lantern", ThemeSpec::lantern());
        println!(
            "DangerSoft contrast: pocket-dark=({:.2}, {:.2}, {:.2}), pocket-light=({:.2}, {:.2}, {:.2}), lantern=({:.2}, {:.2}, {:.2})",
            pocket_dark.0,
            pocket_dark.1,
            pocket_dark.2,
            pocket_light.0,
            pocket_light.1,
            pocket_light.2,
            lantern.0,
            lantern.1,
            lantern.2
        );
        assert!(
            pocket_dark.0 >= WCAG_AA_TEXT
                && pocket_dark.1 >= WCAG_AA_TEXT
                && pocket_dark.2 >= WCAG_AA_TEXT
        );
        assert!(
            pocket_light.0 >= WCAG_AA_TEXT
                && pocket_light.1 >= WCAG_AA_TEXT
                && pocket_light.2 >= WCAG_AA_TEXT
        );
        assert!(
            lantern.0 >= WCAG_AA_TEXT && lantern.1 >= WCAG_AA_TEXT && lantern.2 >= WCAG_AA_TEXT
        );

        // Regression: custom `--o-red #d2766b` previously failed at 4.24:1 on rest.
        for (label, mut base_spec) in [
            ("pocket-dark--o-red-d2766b", ThemeSpec::pocket_dark()),
            ("pocket-light--o-red-d2766b", ThemeSpec::pocket_light()),
            ("lantern-dark--o-red-d2766b", ThemeSpec::lantern()),
            (
                "lantern-light--o-red-d2766b",
                ThemeSpec {
                    palette: PaletteSpec::pocket_neutral_light(),
                    look: ThemeLook::Lantern,
                    mode: ThemeMode::Light,
                    system_is_light: true,
                    ..ThemeSpec::lantern()
                },
            ),
        ] {
            base_spec.palette.apply_css_tokens([("--o-red", "#d2766b")]);
            let cr = assert_danger_soft_aa(label, base_spec);
            println!(
                "DangerSoft contrast: {label}=({:.2}, {:.2}, {:.2})",
                cr.0, cr.1, cr.2
            );
        }

        // All built-in palettes across both looks.
        let builtins = [
            ("pocket-neutral", PaletteSpec::pocket_neutral()),
            ("pocket-neutral-light", PaletteSpec::pocket_neutral_light()),
            ("tokyo-night", PaletteSpec::tokyo_night()),
            ("lantern", PaletteSpec::lantern()),
            ("catppuccin", PaletteSpec::catppuccin()),
            ("catppuccin-latte", PaletteSpec::catppuccin_latte()),
            ("gruvbox", PaletteSpec::gruvbox()),
            ("nord", PaletteSpec::nord()),
            ("flexoki-light", PaletteSpec::flexoki_light()),
            ("rose-pine", PaletteSpec::rose_pine()),
            ("vantablack", PaletteSpec::vantablack()),
            ("white", PaletteSpec::white()),
        ];
        for (name, palette) in builtins {
            for &look in ThemeLook::ALL {
                let spec = ThemeSpec {
                    palette,
                    look,
                    mode: if palette.is_light {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    },
                    system_is_light: palette.is_light,
                    density: Density::Comfortable,
                    motion_pref: MotionPref::Auto,
                    system_reduced_motion: false,
                    tiled: true,
                    stamp: name.to_string(),
                };
                assert_danger_soft_aa(&format!("{name}/{look:?}"), spec);
            }
        }

        // Adversarial mid-luminance panes where naive hover/press tints straddle the crossover.
        for (label, bg, is_light) in [
            ("midgrey-555555", 0x555555, false),
            ("midgrey-777777", 0x777777, false),
            ("midgrey-808080-light", 0x808080, true),
        ] {
            let mut palette = if is_light {
                PaletteSpec::pocket_neutral_light()
            } else {
                PaletteSpec::lantern()
            };
            palette.bg = bg;
            palette.bg_dark = bg;
            palette.bg_darker = bg;
            palette.bg_light = bg;
            palette.red = 0xd2766b;
            palette.accent_hue = AccentHue::Palette;
            for &look in ThemeLook::ALL {
                let spec = ThemeSpec {
                    palette,
                    look,
                    mode: if is_light {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    },
                    system_is_light: is_light,
                    density: Density::Comfortable,
                    motion_pref: MotionPref::Auto,
                    system_reduced_motion: false,
                    tiled: true,
                    stamp: label.to_string(),
                };
                assert_danger_soft_aa(&format!("{label}/{look:?}"), spec);
            }
        }
    }

    fn assert_variant_shortcut_aa(name: &str, variant: ButtonVariant, spec: &ThemeSpec) {
        let resolved = resolve_theme(spec);
        let ds = Ds::from_resolved(&resolved);
        let t = ds.tokens;
        let colors = button_colors(variant, ds);

        assert!(
            (colors.shortcut_ink.a - 1.0).abs() < 1e-4,
            "{name}/{variant:?}: shortcut_ink must be opaque to avoid blend-space contrast drift (a={})",
            colors.shortcut_ink.a
        );

        let content_surfaces = [
            ("pane", t.surface.pane),
            ("card", t.surface.card),
            ("sheet", t.surface.sheet),
        ];

        for (state, fill) in [
            ("rest", colors.fill),
            ("hover", colors.hover),
            ("press", colors.press),
        ] {
            if matches!(variant, ButtonVariant::Ghost | ButtonVariant::DangerSoft) {
                for (surface_name, surface) in content_surfaces {
                    let eff_fill = composite_over(fill, surface);
                    let sc_cr = contrast_over(colors.shortcut_ink, eff_fill);
                    assert!(
                        sc_cr >= WCAG_AA_TEXT,
                        "{name}/{variant:?} {state} over {surface_name}: shortcut contrast {sc_cr:.3} < {WCAG_AA_TEXT} (shortcut={:?}, eff_fill={:?})",
                        colors.shortcut_ink,
                        eff_fill
                    );
                }
            } else {
                let eff_fill = composite_over(fill, t.surface.pane);
                let sc_cr = contrast_over(colors.shortcut_ink, eff_fill);
                assert!(
                    sc_cr >= WCAG_AA_TEXT,
                    "{name}/{variant:?} {state}: shortcut contrast {sc_cr:.3} < {WCAG_AA_TEXT} (shortcut={:?}, eff_fill={:?})",
                    colors.shortcut_ink,
                    eff_fill
                );
            }
        }
    }

    #[test]
    fn button_shortcut_ink_meets_wcag_aa_and_preserves_hierarchy_across_variants_and_palettes() {
        let all_variants = [
            ButtonVariant::Primary,
            ButtonVariant::Secondary,
            ButtonVariant::Ghost,
            ButtonVariant::Danger,
            ButtonVariant::DangerSoft,
        ];

        // Regression check: naive `colors.ink.alpha(0.75)` fails AA on DangerSoft with `--o-red #d2766b`.
        let mut custom_dark = ThemeSpec::pocket_dark();
        custom_dark
            .palette
            .apply_css_tokens([("--o-red", "#d2766b")]);
        let custom_dark_resolved = resolve_theme(&custom_dark);
        let custom_dark_ds = Ds::from_resolved(&custom_dark_resolved);
        let custom_dark_colors = button_colors(ButtonVariant::DangerSoft, custom_dark_ds);
        let naive_press_cr =
            contrast_over(custom_dark_colors.ink.alpha(0.75), custom_dark_colors.press);
        assert!(
            naive_press_cr < WCAG_AA_TEXT,
            "regression sanity: naive alpha(0.75) on DangerSoft --o-red #d2766b press should fall below AA (got {naive_press_cr:.3})"
        );
        assert!(
            contrast_over(custom_dark_colors.shortcut_ink, custom_dark_colors.press)
                >= WCAG_AA_TEXT,
            "calibrated shortcut_ink must meet WCAG AA on DangerSoft --o-red #d2766b press"
        );

        // Secondary visual hierarchy is preserved whenever contrast headroom exists.
        for (name, spec) in [
            ("pocket-dark", ThemeSpec::pocket_dark()),
            ("pocket-light", ThemeSpec::pocket_light()),
            ("lantern", ThemeSpec::lantern()),
        ] {
            let resolved = resolve_theme(&spec);
            let ds = Ds::from_resolved(&resolved);
            let sec = button_colors(ButtonVariant::Secondary, ds);
            let label_cr = contrast_over(sec.ink, sec.fill);
            let sc_cr = contrast_over(sec.shortcut_ink, sec.fill);
            assert!(
                sc_cr >= WCAG_AA_TEXT && sc_cr < label_cr,
                "{name}: Secondary shortcut should stay visually softer than label while meeting AA (shortcut={sc_cr:.2}, label={label_cr:.2})"
            );
        }

        // Core looks + custom `--o-red #d2766b` across all 4 look/mode combinations.
        let mut custom_light = ThemeSpec::pocket_light();
        custom_light
            .palette
            .apply_css_tokens([("--o-red", "#d2766b")]);
        let mut custom_lantern = ThemeSpec::lantern();
        custom_lantern
            .palette
            .apply_css_tokens([("--o-red", "#d2766b")]);
        let mut custom_lantern_light = ThemeSpec {
            palette: PaletteSpec::pocket_neutral_light(),
            look: ThemeLook::Lantern,
            mode: ThemeMode::Light,
            system_is_light: true,
            ..ThemeSpec::lantern()
        };
        custom_lantern_light
            .palette
            .apply_css_tokens([("--o-red", "#d2766b")]);

        for (name, spec) in [
            ("pocket-dark", ThemeSpec::pocket_dark()),
            ("pocket-light", ThemeSpec::pocket_light()),
            ("lantern", ThemeSpec::lantern()),
            ("pocket-dark--o-red-d2766b", custom_dark),
            ("pocket-light--o-red-d2766b", custom_light),
            ("lantern-dark--o-red-d2766b", custom_lantern),
            ("lantern-light--o-red-d2766b", custom_lantern_light),
        ] {
            for variant in all_variants {
                assert_variant_shortcut_aa(name, variant, &spec);
            }
        }

        // All 12 built-in palettes across both looks.
        let builtins = [
            ("pocket-neutral", PaletteSpec::pocket_neutral()),
            ("pocket-neutral-light", PaletteSpec::pocket_neutral_light()),
            ("tokyo-night", PaletteSpec::tokyo_night()),
            ("lantern", PaletteSpec::lantern()),
            ("catppuccin", PaletteSpec::catppuccin()),
            ("catppuccin-latte", PaletteSpec::catppuccin_latte()),
            ("gruvbox", PaletteSpec::gruvbox()),
            ("nord", PaletteSpec::nord()),
            ("flexoki-light", PaletteSpec::flexoki_light()),
            ("rose-pine", PaletteSpec::rose_pine()),
            ("vantablack", PaletteSpec::vantablack()),
            ("white", PaletteSpec::white()),
        ];
        for (name, palette) in builtins {
            for &look in ThemeLook::ALL {
                let spec = ThemeSpec {
                    palette,
                    look,
                    mode: if palette.is_light {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    },
                    system_is_light: palette.is_light,
                    density: Density::Comfortable,
                    motion_pref: MotionPref::Auto,
                    system_reduced_motion: false,
                    tiled: true,
                    stamp: name.to_string(),
                };
                let label = format!("{name}/{look:?}");
                for variant in all_variants {
                    assert_variant_shortcut_aa(&label, variant, &spec);
                }
            }
        }

        // Adversarial mid-grey panes and mid-grey accent `#777777` across all variants.
        for (label, bg, accent, is_light) in [
            ("midgrey-555555", 0x555555, 0x777777, false),
            ("midgrey-777777", 0x777777, 0x777777, false),
            ("midgrey-808080-light", 0x808080, 0x777777, true),
        ] {
            let mut palette = if is_light {
                PaletteSpec::pocket_neutral_light()
            } else {
                PaletteSpec::lantern()
            };
            palette.bg = bg;
            palette.bg_dark = bg;
            palette.bg_darker = bg;
            palette.bg_light = bg;
            palette.accent = accent;
            palette.brand = accent;
            palette.red = 0xd2766b;
            palette.accent_hue = AccentHue::Palette;
            for &look in ThemeLook::ALL {
                let spec = ThemeSpec {
                    palette,
                    look,
                    mode: if is_light {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    },
                    system_is_light: is_light,
                    density: Density::Comfortable,
                    motion_pref: MotionPref::Auto,
                    system_reduced_motion: false,
                    tiled: true,
                    stamp: label.to_string(),
                };
                let ctx = format!("{label}/{look:?}");
                for variant in all_variants {
                    assert_variant_shortcut_aa(&ctx, variant, &spec);
                }
            }
        }
    }
}
