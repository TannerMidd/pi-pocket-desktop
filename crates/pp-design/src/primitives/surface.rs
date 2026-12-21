//! Surface, container, metadata, status, banner, and empty-state primitives:
//! [`Card`], [`SectionCard`], [`Well`], [`Badge`], [`StatusDot`], [`TagChip`], [`Banner`],
//! and [`EmptyState`].

use rune::{Color, El, col, el, row, text};

use crate::a11y::{alert_region, status_region};
use crate::icons::IconId;
use crate::layout::TextFlow;
use crate::tokens::{
    DesignTokens, WCAG_AA_TEXT, composite_over, composite_over_for_blend, ensure_contrast_on_all,
};

use super::button::{ButtonVariant, IconButton};
use super::{ControlSize, Ds};

/// Visual elevation tier for [`Card`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CardTone {
    /// Quiet tonal surface (`surface.card`) with subtle hairline (`elevation.flat`).
    #[default]
    Flat,
    /// Elevated plane (`surface.card_2`) with soft lift and top specular lip (`elevation.lift`).
    Raised,
}

/// 10. State-free tonal card container (`surface.card` / `surface.card_2`, `radius.card`).
pub struct Card {
    key: Option<String>,
    tone: CardTone,
    padding_x: f32,
    padding_y: f32,
    gap: f32,
    radius: Option<f32>,
}

impl Default for Card {
    fn default() -> Self {
        Self::new()
    }
}

impl Card {
    pub fn new() -> Self {
        Self {
            key: None,
            tone: CardTone::Flat,
            padding_x: 16.0,
            padding_y: 14.0,
            gap: 10.0,
            radius: None,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn tone(mut self, tone: CardTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn padding(mut self, px: f32, py: f32) -> Self {
        self.padding_x = px.max(0.0);
        self.padding_y = py.max(0.0);
        self
    }

    /// Removes default card padding and inter-child gap for full-bleed layouts (e.g. composer cards
    /// with a full-width top banner and separately padded inner body).
    pub fn flush(mut self) -> Self {
        self.padding_x = 0.0;
        self.padding_y = 0.0;
        self.gap = 0.0;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius.max(0.0));
        self
    }

    pub fn build(self, ds: Ds<'_>, body: El) -> El {
        let t = ds.tokens;
        let (fill, elev) = match self.tone {
            CardTone::Flat => (t.surface.card, t.elevation.flat),
            CardTone::Raised => (t.surface.card_2, t.elevation.lift),
        };
        let px = if self.padding_x <= 0.0 {
            0.0
        } else {
            t.space.sx(self.padding_x).max(8.0)
        };
        let py = if self.padding_y <= 0.0 {
            0.0
        } else {
            t.space.sy(self.padding_y).max(6.0)
        };
        let gap = if self.gap <= 0.0 {
            0.0
        } else {
            t.space.sy(self.gap).max(4.0)
        };
        let mut container = col()
            .w_full()
            .min_w(0.0)
            .px(px)
            .py(py)
            .gap(gap)
            .radius(self.radius.unwrap_or(t.radius.card))
            .fill(fill)
            .child(body);
        if let Some(k) = self.key {
            container = container.key(k);
        }
        elev.apply(container)
    }
}

/// 11. State-free sunken well container (`surface.code_bg`, `radius.card`, optional header & footer).
pub struct Well {
    key: Option<String>,
    title: Option<String>,
    trailing: Option<El>,
    footer: Option<El>,
    omission: Option<(usize, String)>,
    flush: bool,
    radius: Option<f32>,
}

impl Default for Well {
    fn default() -> Self {
        Self::new()
    }
}

impl Well {
    pub fn new() -> Self {
        Self {
            key: None,
            title: None,
            trailing: None,
            footer: None,
            omission: None,
            flush: false,
            radius: None,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn trailing(mut self, el: El) -> Self {
        self.trailing = Some(el);
        self
    }

    /// Mounts `body` directly inside the well without an extra padded wrapper (useful for
    /// ANSI/code views that manage their own padding or virtualized diff rows).
    pub fn flush(mut self, flush: bool) -> Self {
        self.flush = flush;
        self
    }

    /// Overrides the corner radius (defaults to `t.radius.card`; use `t.radius.row` for compact
    /// transcript tool output wells).
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius.max(0.0));
        self
    }

    /// Attaches a custom footer separated by a top hairline.
    pub fn footer(mut self, footer: El) -> Self {
        self.footer = Some(footer);
        self
    }

    /// Attaches the canonical truncated-output footer (`… {hidden} more {unit} omitted`) when
    /// `hidden > 0`.
    pub fn omission_footer(mut self, hidden: usize, unit: impl Into<String>) -> Self {
        if hidden > 0 {
            self.omission = Some((hidden, unit.into()));
        }
        self
    }

    pub fn build(self, ds: Ds<'_>, body: El) -> El {
        let t = ds.tokens;
        let border = composite_over(t.border.hair, t.surface.pane);
        let radius = self.radius.unwrap_or(t.radius.card);
        let key_prefix = self.key.clone();
        let mut root = col()
            .w_full()
            .min_w(0.0)
            .radius(radius)
            .fill(t.surface.code_bg)
            .border(1.0, border)
            .clip_rounded(radius);

        if let Some(k) = self.key {
            root = root.key(k);
        }

        if self.title.is_some() || self.trailing.is_some() {
            let mut header = row()
                .w_full()
                .min_w(0.0)
                .items_center()
                .justify_between()
                .px(t.space.sx(12.0).max(8.0))
                .py(t.space.sy(6.0).max(4.0));
            if let Some(title) = self.title {
                header = header.child(
                    text(title)
                        .font(ds.ty.metadata)
                        .color(t.ink.muted)
                        .truncate(),
                );
            }
            if let Some(trailing) = self.trailing {
                header = header.child(trailing);
            }
            root = root.child(header).child(el().w_full().h(1.0).fill(border));
        }

        root = if self.flush {
            root.child(body)
        } else {
            root.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(t.space.sx(12.0).max(8.0))
                    .py(t.space.sy(10.0).max(6.0))
                    .child(body),
            )
        };

        if let Some(footer) = self.footer {
            root = root.child(el().w_full().h(1.0).fill(border)).child(footer);
        } else if let Some((hidden, unit)) = self.omission {
            let mut more = el()
                .w_full()
                .px(t.space.sx(10.0).max(8.0))
                .py(t.space.sy(5.0).max(3.0))
                .border_sides([1.0, 0.0, 0.0, 0.0], border)
                .child(
                    text(format!("… {hidden} more {unit} omitted"))
                        .font(ds.ty.small)
                        .color(t.ink.faint),
                );
            if let Some(prefix) = key_prefix {
                more = more.key(format!("{prefix}-more"));
            }
            root = root.child(more);
        }

        root
    }
}

/// Semantic tone for [`Badge`] and [`StatusDot`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BadgeTone {
    #[default]
    Neutral,
    Accent,
    /// Hyperlink / informational tone (`accent.link` ink calibrated for WCAG AA `>= 4.5:1` over
    /// the active blend-space composited subtle link fill/border in soft mode, or
    /// `ink_on(accent.link)` in solid mode).
    Link,
    Ok,
    Warn,
    Err,
    Spark,
}

impl BadgeTone {
    /// Resolves `(fill, ink, border)` for a [`Badge`] of this tone using `tokens` and an explicit
    /// `blends_srgb` blend-space flag (`true` for sRGB alpha blending, `false` for linear-light
    /// alpha blending; pure equivalent of [`Self::badge_colors`]).
    ///
    /// For [`BadgeTone::Link`], soft mode authors a subtle translucent link wash (`accent.link` at
    /// `14%` alpha) and subtle link hairline (`42%` alpha). Under sRGB blending
    /// (`blends_srgb == true`), those authored translucent colors are emitted directly; under
    /// linear-light blending (`blends_srgb == false`), both translucent tokens are
    /// alpha-compensated via [`rune::theme::srgb_equivalent`] against `tokens.surface.pane` so the
    /// painted wash preserves the authored sRGB tint without blowing out luminance on dark
    /// surfaces. In both blend spaces, foreground ink is calibrated via [`ensure_contrast_on_all`]
    /// against the blend-space-composited badge fill across all content surfaces (`pane`, `panel`,
    /// `card`, `card_2`, `sheet`, `code_bg`, `raised`) to guarantee WCAG 2.1 AA (`>= 4.5:1`).
    /// Solid mode uses opaque `accent.link` fill paired with `tokens.ink_on(accent.link)`
    /// (`>= 4.5:1` in both blend spaces).
    pub fn badge_colors_for_blend(
        self,
        tokens: &DesignTokens,
        solid: bool,
        blends_srgb: bool,
    ) -> (Color, Color, Color) {
        let t = tokens;
        match (self, solid) {
            (Self::Neutral, false) => (
                t.surface.card_2,
                t.ink.muted,
                composite_over(t.border.hair, t.surface.pane),
            ),
            (Self::Neutral, true) => (t.accent.count_fill, t.accent.count_ink, Color::TRANSPARENT),
            (Self::Accent, false) => (t.accent.soft, t.accent.accent, t.accent.line),
            (Self::Accent, true) => (t.accent.fill, t.accent.ink, Color::TRANSPARENT),
            (Self::Link, false) => {
                let authored_fill = t.accent.link.alpha(0.14);
                let authored_border = t.accent.link.alpha(0.42);
                let (fill, border) = if blends_srgb {
                    (authored_fill, authored_border)
                } else {
                    (
                        rune::theme::srgb_equivalent(authored_fill, t.surface.pane),
                        rune::theme::srgb_equivalent(authored_border, t.surface.pane),
                    )
                };
                let composited = [
                    composite_over_for_blend(fill, t.surface.pane, blends_srgb),
                    composite_over_for_blend(fill, t.surface.panel, blends_srgb),
                    composite_over_for_blend(fill, t.surface.card, blends_srgb),
                    composite_over_for_blend(fill, t.surface.card_2, blends_srgb),
                    composite_over_for_blend(fill, t.surface.sheet, blends_srgb),
                    composite_over_for_blend(fill, t.surface.code_bg, blends_srgb),
                    composite_over_for_blend(fill, t.surface.raised, blends_srgb),
                ];
                let ink =
                    ensure_contrast_on_all(t.accent.link, &composited, WCAG_AA_TEXT, t.is_light);
                (fill, ink, border)
            }
            (Self::Link, true) => (t.accent.link, t.ink_on(t.accent.link), Color::TRANSPARENT),
            (Self::Ok, false) => (t.status.ok_soft, t.status.ok, Color::TRANSPARENT),
            (Self::Ok, true) => (t.status.ok, t.status.ok_ink, Color::TRANSPARENT),
            (Self::Warn, false) => (t.status.warn_soft, t.status.warn, t.status.warn_line),
            (Self::Warn, true) => (t.status.warn, t.status.warn_ink, Color::TRANSPARENT),
            (Self::Err, false) => (t.status.err_soft, t.status.err, t.status.err_line),
            (Self::Err, true) => (t.status.err, t.status.err_ink, Color::TRANSPARENT),
            (Self::Spark, false) => (
                t.accent.spark.alpha(0.14),
                t.accent.spark,
                Color::TRANSPARENT,
            ),
            (Self::Spark, true) => (t.accent.spark, t.ink_on(t.accent.spark), Color::TRANSPARENT),
        }
    }

    /// Resolves `(fill, ink, border)` for a [`Badge`] of this tone using `tokens` in Rune's
    /// active blend space ([`rune::theme::blends_srgb`]).
    #[inline]
    pub fn badge_colors(self, tokens: &DesignTokens, solid: bool) -> (Color, Color, Color) {
        self.badge_colors_for_blend(tokens, solid, rune::theme::blends_srgb())
    }
}

/// 12. State-free compact status or count pill (`radius.pill`, WCAG-calibrated ink).
///
/// `Badge` is non-interactive by default (not focusable, no click handler). For interactive or
/// focusable link pills, wrap `Badge::new(...).tone(BadgeTone::Link).build(ds)` in an interactive
/// control with [`crate::a11y::ensure_hit_target`] (`>= 24×24pt`), [`crate::a11y::focus_ring`],
/// and an explicit accessible label (e.g. `rune_kit::headless::Button` with `.role("link")` or
/// `"button"`).
pub struct Badge {
    key: Option<String>,
    label: String,
    a11y_label: Option<String>,
    tooltip: Option<String>,
    icon: Option<IconId>,
    tone: BadgeTone,
    solid: bool,
    truncate_label: bool,
}

impl Badge {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            key: None,
            label: label.into(),
            a11y_label: None,
            tooltip: None,
            icon: None,
            tone: BadgeTone::Neutral,
            solid: false,
            truncate_label: false,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn aria_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }

    pub fn tooltip(mut self, tip: impl Into<String>) -> Self {
        self.tooltip = Some(tip.into());
        self
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tone(mut self, tone: BadgeTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn solid(mut self, solid: bool) -> Self {
        self.solid = solid;
        self
    }

    /// Truncates the visible label on a single line with an ellipsis (`…`) when constrained inside
    /// a narrow container, while keeping the leading icon and full accessible name intact
    /// (default `false`).
    pub fn truncate_label(mut self, truncate: bool) -> Self {
        self.truncate_label = truncate;
        self
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let (fill, ink, border) = self.tone.badge_colors(t, self.solid);

        let mut pill = row()
            .items_center()
            .justify_center()
            .gap(4.0)
            .px(7.0)
            .py(2.0)
            .radius(t.radius.pill)
            .fill(fill);
        if self.truncate_label {
            pill = pill.shrink().min_w(0.0).max_w_full();
        }
        if let Some(k) = self.key {
            pill = pill.key(k);
        }
        if let Some(icon) = self.icon {
            pill = pill.child(icon.render(11.5, ink).a11y_hidden());
        }
        let mut label_el = text(self.label.clone()).font(ds.ty.badge).color(ink);
        if self.truncate_label {
            label_el = label_el.truncate();
            if self.tooltip.is_none() {
                label_el = label_el.help_when_truncated(self.label.clone());
            }
        }
        if let Some(a11y_label) = self.a11y_label {
            pill = pill.label(a11y_label);
            label_el = label_el.a11y_hidden();
        } else if self.tooltip.is_some() {
            // Preserve the badge's full label as its accessible name so an explicit tooltip
            // becomes aria-description instead of replacing the name.
            pill = pill.label(self.label);
            label_el = label_el.a11y_hidden();
        }
        pill = pill.child(label_el);
        if let Some(tip) = self.tooltip {
            pill = pill.help(tip);
        }
        if border.a > 0.0 {
            pill = pill.border(1.0, border);
        }
        pill
    }
}

/// 13. State-free removable tag chip (`radius.tag`, `TextFlow::fluid` truncation-safe).
pub struct TagChip {
    key: String,
    label: String,
    icon: Option<IconId>,
    accent: bool,
}

impl TagChip {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            icon: None,
            accent: false,
        }
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    /// Renders a static (non-removable) chip.
    pub fn build(self, ds: Ds<'_>) -> El {
        self.build_inner::<()>(ds, None)
    }

    /// Renders a removable chip with a `>= 24×24pt` accessible remove button.
    pub fn build_removable<S: 'static>(
        self,
        ds: Ds<'_>,
        on_remove: impl Fn(&mut S) + 'static,
    ) -> El {
        self.build_inner(ds, Some(Box::new(on_remove)))
    }

    fn build_inner<S: 'static>(
        self,
        ds: Ds<'_>,
        on_remove: Option<Box<dyn Fn(&mut S) + 'static>>,
    ) -> El {
        let t = ds.tokens;
        let (fill, ink, border) = if self.accent {
            (t.accent.soft, t.accent.accent, t.accent.line)
        } else {
            (
                t.surface.card_2,
                t.ink.body,
                composite_over(t.border.hair_2, t.surface.pane),
            )
        };

        let mut chip = row()
            .key(self.key.clone())
            .fluid()
            .items_center()
            .gap(4.0)
            .pl(8.0)
            .pr(if on_remove.is_some() { 2.0 } else { 8.0 })
            .py(2.0)
            .radius(t.radius.tag)
            .fill(fill)
            .border(1.0, border);

        if let Some(icon) = self.icon {
            chip = chip.child(icon.render(12.0, ink));
        }
        chip = chip.child(
            text(self.label.clone())
                .font(ds.ty.small_medium)
                .color(ink)
                .truncate(),
        );

        if let Some(remove_cb) = on_remove {
            chip = chip.child(
                IconButton::new(
                    format!("{}-remove", self.key),
                    IconId::Close,
                    format!("Remove {}", self.label),
                )
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Sm)
                .build(ds, move |s: &mut S| remove_cb(s)),
            );
        }

        chip
    }
}

/// 14. State-free empty-state callout (icon tile, heading, description, optional CTA).
pub struct EmptyState {
    key: Option<String>,
    icon: IconId,
    title: String,
    description: String,
    action: Option<El>,
}

impl EmptyState {
    pub fn new(icon: IconId, title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            key: None,
            icon,
            title: title.into(),
            description: description.into(),
            action: None,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn action(mut self, action: El) -> Self {
        self.action = Some(action);
        self
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let icon_tile = row()
            .size(44.0, 44.0)
            .center()
            .radius(t.radius.card)
            .fill(t.accent.brand_soft)
            .child(self.icon.render(22.0, t.accent.brand));

        let mut stack = col()
            .w_full()
            .min_w(0.0)
            .max_w(380.0)
            .items_center()
            .px(t.space.sx(20.0).max(12.0))
            .py(t.space.sy(28.0).max(16.0))
            .gap(t.space.sy(10.0).max(6.0))
            .child(icon_tile)
            .child(
                text(self.title)
                    .font(ds.ty.section)
                    .color(t.ink.text)
                    .flow(),
            )
            .child(
                text(self.description)
                    .font(ds.ty.ui)
                    .color(t.ink.muted)
                    .flow(),
            );

        if let Some(action) = self.action {
            stack = stack.child(action);
        }
        if let Some(k) = self.key {
            stack = stack.key(k);
        }
        stack
    }
}

/// 14b. State-free titled section container built on [`Card`] for settings and inspector panels.
pub struct SectionCard {
    key: Option<String>,
    title: String,
    description: Option<String>,
    trailing: Option<El>,
    tone: CardTone,
}

impl SectionCard {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            key: None,
            title: title.into(),
            description: None,
            trailing: None,
            tone: CardTone::Flat,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn trailing(mut self, trailing: El) -> Self {
        self.trailing = Some(trailing);
        self
    }

    pub fn tone(mut self, tone: CardTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn build(self, ds: Ds<'_>, body: El) -> El {
        let t = ds.tokens;
        let divider = composite_over(t.border.hair, t.surface.card);
        let mut titles = col().fluid().gap(2.0).child(
            text(self.title.clone())
                .role("heading")
                .level(3)
                .font(ds.ty.section)
                .color(t.ink.text)
                .flow(),
        );
        if let Some(desc) = self.description {
            titles = titles.child(text(desc).font(ds.ty.small).color(t.ink.muted).flow());
        }

        let mut head = row()
            .w_full()
            .min_w(0.0)
            .items_center()
            .justify_between()
            .gap(t.space.sx(10.0).max(6.0))
            .child(titles);
        if let Some(tr) = self.trailing {
            head = head.child(tr);
        }

        let inner = col()
            .w_full()
            .min_w(0.0)
            .gap(t.space.sy(10.0).max(6.0))
            .child(head)
            .child(el().w_full().h(1.0).fill(divider))
            .child(body);

        let mut card = Card::new().tone(self.tone);
        if let Some(k) = self.key {
            card = card.key(k);
        }
        card.build(ds, inner)
    }
}

/// 14c. State-free circular status indicator (`radius.pill`, semantic tone color).
pub struct StatusDot {
    tone: BadgeTone,
    size: f32,
    label: Option<String>,
}

impl StatusDot {
    pub fn new(tone: BadgeTone) -> Self {
        Self {
            tone,
            size: 8.0,
            label: None,
        }
    }

    pub fn size(mut self, pt: f32) -> Self {
        self.size = pt.clamp(5.0, 16.0);
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let color = match self.tone {
            BadgeTone::Neutral => t.ink.glyph,
            BadgeTone::Accent => t.accent.accent,
            BadgeTone::Link => t.accent.link,
            BadgeTone::Ok => t.status.ok,
            BadgeTone::Warn => t.status.warn,
            BadgeTone::Err => t.status.err,
            BadgeTone::Spark => t.accent.spark,
        };
        let dot = el()
            .size(self.size, self.size)
            .radius(t.radius.pill)
            .fill(color);
        if let Some(lbl) = self.label {
            dot.role("status").label(lbl)
        } else {
            dot.a11y_hidden()
        }
    }
}

/// Semantic tone for inline [`Banner`] callouts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BannerTone {
    #[default]
    Info,
    Ok,
    Warn,
    Err,
}

/// 14d. State-free inline status/alert banner with tinted wash, icon, copy, and optional action.
pub struct Banner {
    key: Option<String>,
    title: String,
    description: Option<String>,
    tone: BannerTone,
    action: Option<El>,
}

impl Banner {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            key: None,
            title: title.into(),
            description: None,
            tone: BannerTone::Info,
            action: None,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn tone(mut self, tone: BannerTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn action(mut self, action: El) -> Self {
        self.action = Some(action);
        self
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let (icon, accent, fill, border) = match self.tone {
            BannerTone::Info => (IconId::Info, t.accent.link, t.accent.soft, t.accent.line),
            BannerTone::Ok => (
                IconId::Check,
                t.status.ok,
                t.status.ok_wash,
                t.status.ok.alpha(0.42),
            ),
            BannerTone::Warn => (
                IconId::Alert,
                t.status.warn,
                t.status.warn_wash,
                t.status.warn_line,
            ),
            BannerTone::Err => (
                IconId::Alert,
                t.status.err,
                t.status.err_wash,
                t.status.err_line,
            ),
        };

        let mut copy = col().fluid().gap(2.0).child(
            text(self.title)
                .font(ds.ty.ui_medium)
                .color(t.ink.text)
                .flow(),
        );
        if let Some(desc) = self.description {
            copy = copy.child(text(desc).font(ds.ty.small).color(t.ink.body).flow());
        }

        let mut bar = row()
            .w_full()
            .min_w(0.0)
            .items_center()
            .justify_between()
            .gap(t.space.sx(10.0).max(6.0))
            .px(t.space.sx(12.0).max(8.0))
            .py(t.space.sy(10.0).max(6.0))
            .radius(t.radius.card)
            .fill(composite_over(fill, t.surface.pane))
            .border(1.0, composite_over(border, t.surface.pane))
            .child(
                row()
                    .fluid()
                    .items_center()
                    .gap(t.space.sx(10.0).max(6.0))
                    .child(icon.render(16.0, accent))
                    .child(copy),
            );

        if let Some(action) = self.action {
            bar = bar.child(action);
        }
        if let Some(k) = self.key {
            bar = bar.key(k);
        }

        match self.tone {
            BannerTone::Warn | BannerTone::Err => alert_region(bar),
            BannerTone::Info | BannerTone::Ok => status_region(bar),
        }
    }
}
