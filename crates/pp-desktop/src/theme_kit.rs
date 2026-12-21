#![allow(dead_code)]

use std::cell::{Cell, RefCell};

use pp_state::{
    AccentHue, CodeLigaturesPref, Palette, PaletteDef, ServerTheme, ThemeLook, palette_at,
    palette_by_id, split_palette_id,
};
use rune::{Color, Cx, El, HelpLook, TextStyle, Tx};
use rune_kit::{
    Kit, KitExt, PaletteFocus, PaletteSeed, Radius, ScrollBar, ScrollBarStyle, StateColors,
    TextRoles, TooltipAppearance, TooltipStyle,
};

use crate::app_state::DesktopState;

/// Self-contained sRGB palette specification (24-bit `0xRRGGBB` integers) matching
/// `pp_state::themes::PaletteDef` without coupling directly to `pp-state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PocketPaletteSpec {
    pub bg: u32,
    pub bg_dark: u32,
    pub bg_darker: u32,
    pub bg_light: u32,
    pub fg: u32,
    pub fg_dim: u32,
    pub fg_bright: u32,
    pub accent: u32,
    pub brand: u32,
    pub selection: u32,
    pub red: u32,
    pub yellow: u32,
    pub green: u32,
    pub cyan: u32,
    pub blue: u32,
    pub magenta: u32,
    pub is_light: bool,
    pub is_lantern: bool,
    /// The hue of the theme accent in the web Pocket look (SA-02).
    pub accent_hue: AccentHue,
}

impl Default for PocketPaletteSpec {
    fn default() -> Self {
        Self::pocket_dark()
    }
}

impl PocketPaletteSpec {
    /// Pi Pocket's default dark palette (web `pocket-neutral`, desktop `pocket-dark`).
    pub const fn pocket_dark() -> Self {
        Self {
            bg: 0x14161b,
            bg_dark: 0x0f1116,
            bg_darker: 0x0a0b0f,
            bg_light: 0x1e222a,
            fg: 0xdce1ea,
            fg_dim: 0x8991a1,
            fg_bright: 0xf6f8fc,
            accent: 0x7aa6e0,
            brand: 0xff7a5c,
            selection: 0x262d3a,
            red: 0xed7282,
            yellow: 0xe5b869,
            green: 0x78c896,
            cyan: 0x6dc4c0,
            blue: 0x7aa6e0,
            magenta: 0xb896e8,
            is_light: false,
            is_lantern: false,
            accent_hue: AccentHue::PocketNeutral,
        }
    }

    /// Pi Pocket's default light palette (web `pocket-neutral-light`, desktop `pocket-light`).
    pub const fn pocket_light() -> Self {
        Self {
            bg: 0xf5f7fa,
            bg_dark: 0xeceff4,
            bg_darker: 0xe4e8ef,
            bg_light: 0xffffff,
            fg: 0x1b2029,
            fg_dim: 0x5b6373,
            fg_bright: 0x10141c,
            accent: 0x386ab0,
            brand: 0xcc5036,
            selection: 0xdce4f2,
            red: 0xc84656,
            yellow: 0x9b6b18,
            green: 0x357c51,
            cyan: 0x2b787a,
            blue: 0x386ab0,
            magenta: 0x7b54a8,
            is_light: true,
            is_lantern: false,
            accent_hue: AccentHue::PocketNeutralLight,
        }
    }

    /// The Lantern look with its own colors (`web/themes/lantern/colors.toml`).
    pub const fn lantern() -> Self {
        Self {
            bg: 0x211e1b,
            bg_dark: 0x1b1816,
            bg_darker: 0x171412,
            bg_light: 0x2a2622,
            fg: 0xddd3c4,
            fg_dim: 0x8a8073,
            fg_bright: 0xebe3d6,
            accent: 0xd0a463,
            brand: 0xd69a6a,
            selection: 0x3a3125,
            red: 0xd98a7c,
            yellow: 0xd8b46a,
            green: 0xa3b58c,
            cyan: 0x8fb5ad,
            blue: 0x8fa8c8,
            magenta: 0xc49ab5,
            is_light: false,
            is_lantern: true,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Applies stylesheet `--o-*` token overrides (X-35, X-181) on top of this palette spec.
    pub fn apply_css_tokens(&mut self, tokens: &pp_state::CssTokens) {
        for (token, raw) in tokens {
            let Some(rgb) = pp_state::parse_palette_hex(raw) else {
                continue;
            };
            match token.as_str() {
                "--o-bg" => self.bg = rgb,
                "--o-bg-dark" => self.bg_dark = rgb,
                "--o-bg-darker" => self.bg_darker = rgb,
                "--o-bg-light" => self.bg_light = rgb,
                "--o-fg" => self.fg = rgb,
                "--o-fg-dim" => self.fg_dim = rgb,
                "--o-fg-bright" => self.fg_bright = rgb,
                "--o-accent" => {
                    self.accent = rgb;
                    self.accent_hue = AccentHue::Palette;
                }
                "--o-selection" => self.selection = rgb,
                "--o-red" => self.red = rgb,
                "--o-yellow" => self.yellow = rgb,
                "--o-orange" => self.brand = rgb,
                "--o-green" => self.green = rgb,
                "--o-cyan" => self.cyan = rgb,
                "--o-blue" => self.blue = rgb,
                "--o-magenta" => self.magenta = rgb,
                _ => {}
            }
        }
    }
}

// Unscaled roles. Use Kit::text for both measurement and painting.
pub(crate) const METADATA: TextStyle = TextStyle::new(11.5, 440.0).mono().lh(15.0);
pub(crate) const BADGE: TextStyle = TextStyle::new(10.0, 600.0).lh(12.0);
pub(crate) const KEYCAP: TextStyle = TextStyle::new(11.0, 520.0).mono().lh(14.0);

/// Pi Pocket semantic design tokens attached to a [`rune_kit::Kit`] via [`Kit::with_ext`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PocketTokens {
    // Surfaces
    pub desk: Color,
    pub rail: Color,
    pub panel: Color,
    pub pane: Color,
    pub card: Color,
    pub card_raised: Color,
    pub well: Color,
    pub field: Color,

    // Typography ink
    pub text: Color,
    pub body: Color,
    pub muted: Color,
    pub faint: Color,

    // Brand & interactive. In the Pocket look `--brand: var(--accent)` (`web.accent`), while in
    // the Lantern look `--brand: var(--o-orange)` (`spec.brand`, `style.css:220`). `brand_fill`
    // is `--accent-fill`, the accent under text (the π tile, `+ New`, rune-kit primary widgets),
    // with `brand_fill_ink` (`--accent-ink`) on it.
    pub brand: Color,
    pub brand_soft: Color,
    pub brand_ink: Color,
    pub brand_fill: Color,
    pub brand_fill_hover: Color,
    pub brand_fill_pressed: Color,
    pub brand_fill_ink: Color,
    // The π mark at the top of the rail. Pocket look: a tile in the accent fill
    // (`.rail-brand > span`, `themes/pocket/theme.css:311-323`). Lantern look: no tile, the π in
    // `color-mix(in oklab, var(--brand) 82%, var(--bg))` (`themes/lantern/frame.css:47-49`), with
    // `--hover` under it (`style.css:7708-7720`).
    pub mark_fill: Color,
    pub mark_fill_hover: Color,
    pub mark_ink: Color,
    pub mark_weight: f32,
    // A count on a rail place (`.rail-count`). Pocket look: `--text` with `--bg` on it
    // (`themes/pocket/theme.css:427-437`). Lantern look: the accent fill (`style.css:7773-7790`).
    pub count_fill: Color,
    pub count_ink: Color,
    pub link: Color,
    pub focus_ring: Color,

    // Borders & tiled window framing
    pub hair: Color,
    pub hair_strong: Color,
    pub window_border: Color,
    pub window_border_active: Color,

    // Status & accents
    pub ok: Color,
    pub ok_soft: Color,
    pub warn: Color,
    pub warn_soft: Color,
    pub err: Color,
    pub err_soft: Color,
    pub spark: Color,

    // Theme flags
    pub is_light: bool,
    pub is_lantern: bool,

    // Corner radii
    pub r_window: f32,
    pub r_card: f32,
    pub r_control: f32,
    pub r_row: f32,
    pub r_pill: f32,
    pub r_round: f32,
}

const POCKET_RADII: Radius = Radius {
    xs: 1.5,
    sm: 2.0,
    md: 3.0,
    lg: 4.0,
    xl: 5.0,
};
// Full rounding is for dots, avatars, radio indicators and switch tracks, not chips.
const ROUND: f32 = 999.0;

impl PocketTokens {
    pub(crate) fn status_dot(&self, size: f32, color: Color) -> El {
        rune::el().size(size, size).radius(self.r_round).fill(color)
    }

    pub(crate) fn overlay_shadow(&self, y: f32) -> rune::Shadow {
        rune::Shadow {
            x: 0.0,
            y,
            blur: 12.0,
            spread: 0.0,
            color: Color::BLACK.alpha(if self.is_light { 0.08 } else { 0.22 }),
            inset: false,
        }
    }

    /// Returns a high-contrast foreground ink (`>= 4.5:1` WCAG AA) for any filled surface `bg`
    /// such as `t.brand`, `t.ok`, `t.warn`, `t.err`, or `t.text`.
    #[inline]
    pub fn ink_on(&self, surface: Color) -> Color {
        let dark_cand = if self.is_light { self.text } else { self.desk };
        let light_cand = if self.is_light { Color::WHITE } else { self.text };
        contrasting_ink(surface, dark_cand, light_cand)
    }

    /// Alias for `self.brand_ink`, guaranteed `>= 4.5:1` contrast against `self.brand`.
    #[inline]
    pub fn on_brand(&self) -> Color {
        self.brand_ink
    }
}

impl KitExt for PocketTokens {
    fn derive(kit: &Kit) -> Self {
        let c = &kit.c;
        let is_light = !kit.dark;
        Self {
            desk: c.page,
            rail: c.bg_deep,
            panel: c.bg_base,
            pane: c.bg_base,
            card: c.layer_01,
            card_raised: c.layer_02,
            well: c.bg_deep,
            field: c.layer_01,
            text: c.text_strong,
            body: c.text_base,
            muted: c.text_muted,
            faint: c.text_faint,
            brand: c.bg_accent,
            brand_soft: c.bg_accent.alpha(0.14),
            brand_ink: c.text_inverse,
            brand_fill: c.bg_accent,
            brand_fill_hover: c.bg_accent,
            brand_fill_pressed: c.bg_accent,
            brand_fill_ink: c.text_inverse,
            mark_fill: c.bg_accent,
            mark_fill_hover: c.bg_accent,
            mark_ink: c.text_inverse,
            mark_weight: 720.0,
            count_fill: c.text_strong,
            count_ink: c.bg_base,
            link: c.text_accent,
            focus_ring: c.border_focus,
            hair: c.border_muted,
            hair_strong: c.border_base,
            window_border: c.border_muted,
            window_border_active: c.border_focus,
            ok: c.success.fg,
            ok_soft: c.success.bg,
            warn: c.warning.fg,
            warn_soft: c.warning.bg,
            err: c.danger.fg,
            err_soft: c.danger.bg,
            spark: c.info.fg,
            is_light,
            is_lantern: false,
            r_window: kit.radius.xl,
            r_card: kit.radius.lg,
            r_control: kit.radius.md,
            r_row: kit.radius.sm,
            r_pill: kit.radius.sm,
            r_round: ROUND,
        }
    }
}

/// The look of every `El::help` tooltip, from the palette tokens: a raised card with a
/// hairline ring and strong text, so it follows dark, light and Lantern themes. Without it,
/// Rune draws the system tooltip, which is white when the desktop is light (L-017).
pub fn tooltip_look(k: &Kit) -> HelpLook {
    let t = k.ext::<PocketTokens>();
    TooltipStyle::from_kit(k, TooltipAppearance::Compact)
        .fill(t.card_raised)
        .border(1.0, t.hair_strong)
        .ink(t.text)
        .max_width(320.0)
        .help_look()
}

/// Sets the view-wide defaults that come from the theme. Call it on every run of the root
/// view, after the kit is built: `theme_kit::apply_view_defaults(cx, &k);`.
pub fn apply_view_defaults(cx: &mut Cx<DesktopState>, k: &Kit) {
    cx.help_look(tooltip_look(k));
}

/// The scroll bar of every long list, as the web app draws it (`style.css`, "Thin round
/// scrollbars, on hairline thumbs"): an 8 pt strip with a 4 pt `hair_strong` pill that turns
/// `muted` under the pointer. It stays visible while the content overflows, so a long list
/// shows that it scrolls (L-032).
pub fn scroll_bar_style(k: &Kit) -> ScrollBarStyle {
    let t = k.ext::<PocketTokens>();
    ScrollBarStyle::native(t.hair_strong, t.muted)
        .webkit_parts(8.0, 2.0, 4.0)
        .inside()
        .always_visible()
}

/// `viewport.pocket_scroll_bar(k)`: the [`scroll_bar_style`] bar on a scroll viewport. Use it
/// in place of `rune_kit::ScrollBar::scroll_bar` for lists that can run past the window.
pub trait PocketScrollBar {
    #[track_caller]
    fn pocket_scroll_bar(self, k: &Kit) -> El;
}

impl PocketScrollBar for El {
    #[track_caller]
    fn pocket_scroll_bar(self, k: &Kit) -> El {
        self.scroll_bar_styled(scroll_bar_style(k))
    }
}

/// Decodes a packed 24-bit sRGB `0xRRGGBB` integer into a linear-light [`rune::Color`].
#[inline]
pub fn color_u32(rgb: u32) -> Color {
    Color::srgb(rgb)
}

/// WCAG 2.1 relative luminance for a linear-light [`rune::Color`].
#[inline]
pub fn relative_luminance(c: Color) -> f32 {
    0.2126 * c.r.clamp(0.0, 1.0)
        + 0.7152 * c.g.clamp(0.0, 1.0)
        + 0.0722 * c.b.clamp(0.0, 1.0)
}

/// WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque linear-light colors.
#[inline]
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Chooses a high-contrast foreground ink (`>= 4.5:1`) for any filled `surface`.
///
/// Prefers the palette's own dark (`dark_candidate`) or light (`light_candidate`) ink
/// when it already reaches `4.5:1`, falling back to crisp near-black (`#0c0e12`) or
/// `Color::WHITE` (mathematically guaranteed `>= 4.58:1` on every sRGB color).
pub fn contrasting_ink(surface: Color, dark_candidate: Color, light_candidate: Color) -> Color {
    const MIN_AA: f32 = 4.5;
    let pure_dark = color_u32(0x0c0e12);
    let pure_light = Color::WHITE;

    let dark_cr = contrast_ratio(surface, dark_candidate);
    let light_cr = contrast_ratio(surface, light_candidate);
    let pure_dark_cr = contrast_ratio(surface, pure_dark);
    let pure_light_cr = contrast_ratio(surface, pure_light);

    if pure_light_cr >= pure_dark_cr {
        if light_cr >= MIN_AA {
            light_candidate
        } else {
            pure_light
        }
    } else if dark_cr >= MIN_AA {
        dark_candidate
    } else {
        pure_dark
    }
}

/// Adjusts `fg` in OKLab by shifting lightness (while preserving hue and vividness)
/// by the minimum amount required to achieve `min_contrast` against `surface`.
pub fn ensure_contrast(fg: Color, surface: Color, min_contrast: f32, darken: bool) -> Color {
    if contrast_ratio(fg, surface) >= min_contrast {
        return fg;
    }
    let lab = fg.to_oklab();
    let target_l = if darken { 0.16_f32 } else { 0.94_f32 };
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut best = fg;
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        let l = lab[0] + (target_l - lab[0]) * mid;
        let chroma_scale = 1.0 - 0.28 * mid;
        let cand = Color::from_oklab([l, lab[1] * chroma_scale, lab[2] * chroma_scale, lab[3]]);
        if contrast_ratio(cand, surface) >= min_contrast {
            best = cand;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    if contrast_ratio(best, surface) < min_contrast {
        let fallback = if darken {
            color_u32(0x0c0e12)
        } else {
            Color::WHITE
        };
        return mix(fg, fallback, 0.85);
    }
    best
}

/// Perceptually interpolates `t` (`0.0..=1.0`) of the way from `a` to `b` in OKLab.
#[inline]
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let la = a.to_oklab();
    let lb = b.to_oklab();
    Color::from_oklab([
        la[0] + (lb[0] - la[0]) * t,
        la[1] + (lb[1] - la[1]) * t,
        la[2] + (lb[2] - la[2]) * t,
        la[3] + (lb[3] - la[3]) * t,
    ])
}

/// The theme accent as the web app draws it (SA-02): `--accent` for text, glyphs, and marks,
/// `--accent-fill` under text, `--accent-ink` on the fill, and `--accent-fill-hover`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WebAccent {
    pub accent: Color,
    pub fill: Color,
    pub fill_hover: Color,
    pub ink: Color,
}

/// `oklch(from <hue> l calc(c * c_scale) h)`, or with the chroma `c_abs` when it is given.
/// Out-of-gamut channels clip, as the browser paints them (`80a9fe` for Tokyo Night's fill).
fn oklch_from(hue: Color, l: f32, c_scale: f32, c_abs: Option<f32>) -> Color {
    let [_, a, b, _] = hue.to_oklab();
    let h = b.atan2(a);
    let c = c_abs.unwrap_or((a * a + b * b).sqrt() * c_scale);
    Color::from_oklab([l, c * h.cos(), c * h.sin(), 1.0])
}

/// The web app's theme accent for `spec`.
///
/// Pocket look (`web/themes/pocket/theme.css`): the hue is the palette accent, or Pocket
/// neutral's coral ([`AccentHue`]); `--accent` and `--accent-fill` set its OKLCH lightness and
/// chroma (lines 124-134, 153-162, 205-216, 237-249). Lantern look (web base `style.css`
/// lines 208-211 and 356-368, not changed by `themes/lantern`): the palette accent as it is.
pub fn web_accent(spec: &PocketPaletteSpec) -> WebAccent {
    let accent = color_u32(spec.accent);
    let bg = color_u32(spec.bg);
    let body = color_u32(spec.fg);
    let text = color_u32(spec.fg_bright);
    if spec.is_lantern {
        let (fill, ink) = if spec.is_light {
            (mix(accent, body, 0.24), Color::WHITE)
        } else {
            (accent, bg)
        };
        return WebAccent {
            accent,
            fill,
            fill_hover: mix(fill, text, 0.15),
            ink,
        };
    }
    let hue = color_u32(spec.accent_hue.rgb(spec.accent));
    let pocket_ink = color_u32(0x14161b);
    let (accent_l, accent_c, fill_l, fill_c, ink) = match (spec.accent_hue, spec.is_light) {
        (AccentHue::PocketNeutralLight, _) => (0.52, 1.12, 0.56, 1.12, Some(Color::WHITE)),
        (AccentHue::PocketNeutral, false) => (0.74, 1.06, 0.72, 1.04, Some(pocket_ink)),
        (AccentHue::PocketNeutral, true) => (0.49, 1.25, 0.74, 1.0, Some(pocket_ink)),
        (AccentHue::Palette, true) => (0.49, 1.25, 0.74, 1.0, None),
        (AccentHue::Palette, false) => (0.76, 1.15, 0.74, 1.0, None),
    };
    let fill = oklch_from(hue, fill_l, fill_c, None);
    let fill_hover = if spec.is_light {
        mix(fill, Color::BLACK, 0.10)
    } else {
        mix(fill, Color::WHITE, 0.12)
    };
    WebAccent {
        accent: oklch_from(hue, accent_l, accent_c, None),
        fill,
        fill_hover,
        ink: ink.unwrap_or_else(|| oklch_from(hue, 0.2, 1.0, Some(0.02))),
    }
}

/// Converts a built-in static `pp_state::PaletteDef` + `ThemeLook` into [`PocketPaletteSpec`].
pub fn palette_spec_from_def(p: &PaletteDef, look: ThemeLook) -> PocketPaletteSpec {
    PocketPaletteSpec {
        bg: p.bg,
        bg_dark: p.bg_dark,
        bg_darker: p.bg_darker,
        bg_light: p.bg_light,
        fg: p.fg,
        fg_dim: p.fg_dim,
        fg_bright: p.fg_bright,
        accent: p.accent,
        brand: p.brand,
        selection: p.selection,
        red: p.red,
        yellow: p.yellow,
        green: p.green,
        cyan: p.cyan,
        blue: p.blue,
        magenta: p.magenta,
        is_light: p.is_light,
        is_lantern: look == ThemeLook::Lantern,
        accent_hue: p.accent_hue(),
    }
}

/// Converts an owned `pp_state::Palette` (including dynamic Omarchy desktop themes) into [`PocketPaletteSpec`].
pub fn palette_spec_from_palette(p: &Palette, look: ThemeLook) -> PocketPaletteSpec {
    PocketPaletteSpec {
        bg: p.bg,
        bg_dark: p.bg_dark,
        bg_darker: p.bg_darker,
        bg_light: p.bg_light,
        fg: p.fg,
        fg_dim: p.fg_dim,
        fg_bright: p.fg_bright,
        accent: p.accent,
        brand: p.brand,
        selection: p.selection,
        red: p.red,
        yellow: p.yellow,
        green: p.green,
        cyan: p.cyan,
        blue: p.blue,
        magenta: p.magenta,
        is_light: p.is_light,
        is_lantern: look == ThemeLook::Lantern,
        accent_hue: p.accent_hue(),
    }
}

/// Resolved desktop theme combining static palettes and live Omarchy desktop theme support.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PocketTheme {
    pub spec: PocketPaletteSpec,
    pub stamp: String,
    pub name: String,
    pub is_desktop: bool,
}

impl PocketTheme {
    fn resolve_desktop(state: &DesktopState) -> Self {
        if let Some(dt) = &state.app.desktop_theme {
            let pal = Palette::from_desktop_theme(&dt.name, &dt.colors);
            return Self {
                spec: palette_spec_from_palette(&pal, state.app.look),
                stamp: dt.stamp.clone(),
                name: pal.name,
                is_desktop: true,
            };
        }
        let fallback = palette_by_id("tokyo-night")
            .map(|(_, p)| p)
            .unwrap_or_else(|| palette_at(0));
        Self {
            spec: palette_spec_from_def(fallback, state.app.look),
            stamp: "desktop-fallback:tokyo-night".to_string(),
            name: fallback.name.to_string(),
            is_desktop: true,
        }
    }

    /// Resolves one preview palette id (`"desktop"`, built-in palette id, or server palette id).
    pub(crate) fn resolve_preview_id(state: &DesktopState, id: &str) -> Option<Self> {
        if id == "desktop" {
            return Some(Self::resolve_desktop(state));
        }
        if let Some((_, p)) = palette_by_id(id) {
            return Some(Self {
                spec: palette_spec_from_def(p, state.app.look),
                stamp: p.id.to_string(),
                name: p.name.to_string(),
                is_desktop: false,
            });
        }
        let pal = state
            .app
            .server_themes
            .as_deref()
            .and_then(|themes| pp_state::server_palette(themes, id, system_light()))?;
        Some(Self {
            spec: palette_spec_from_palette(&pal, state.app.look),
            stamp: format!("server:{}", pal.id),
            name: pal.name,
            is_desktop: false,
        })
    }

    /// Resolves the active theme from [`DesktopState`].
    ///
    /// Honors live hover preview (`preview_palette_id`, including built-in, desktop, and server
    /// palettes: X-180), then the chosen `theme_id` / `palette_index`, and layers any active
    /// stylesheet server look's `--o-*` tokens on top (X-181).
    pub fn from_state(state: &DesktopState) -> Self {
        let mut theme = if let Some(preview) = state
            .app
            .preview_palette_id
            .as_deref()
            .and_then(|id| Self::resolve_preview_id(state, id))
        {
            preview
        } else if state.theme_id == "desktop" {
            Self::resolve_desktop(state)
        } else if palette_by_id(&state.theme_id).is_none()
            && let Some(pal) = state.app.server_themes.as_deref().and_then(|themes| {
                pp_state::server_palette(themes, &state.theme_id, system_light())
            })
        {
            Self {
                spec: palette_spec_from_palette(&pal, state.app.look),
                stamp: format!("server:{}", pal.id),
                name: pal.name,
                is_desktop: false,
            }
        } else {
            let p = state.app.active_palette();
            Self {
                spec: palette_spec_from_def(p, state.app.look),
                stamp: p.id.to_string(),
                name: p.name.to_string(),
                is_desktop: false,
            }
        };
        if let Some(look_theme) = state.active_server_look() {
            theme.spec.apply_css_tokens(&look_theme.css_tokens);
            theme.stamp.push_str(&format!(
                "+look:{}:{}",
                look_theme.id,
                look_theme.rev.as_deref().unwrap_or("")
            ));
        }
        theme
    }
}

thread_local! {
    /// The system is light, as the last view frame read it (`Cx::system_dark`). Dark until then.
    static SYSTEM_LIGHT: Cell<bool> = const { Cell::new(false) };
    /// The theme fonts last given to Rune ([`follow_theme_fonts`]).
    static APPLIED_FONTS: RefCell<Option<ThemeFonts>> = const { RefCell::new(None) };
}

/// Notes the system's light or dark setting before the view resolves the theme (X-178). Rune reads
/// it on its own thread (the XDG portal `org.freedesktop.appearance` `color-scheme` on Linux, the
/// platform setting elsewhere) and draws every window again when it changes.
pub fn follow_system_scheme(cx: &Cx<DesktopState>) {
    SYSTEM_LIGHT.with(|light| light.set(!cx.system_dark()));
}

/// The system is light: a palette pair chosen by its id (`<id>`, no half) shows its light half,
/// as the web app follows `prefers-color-scheme`.
pub fn system_light() -> bool {
    SYSTEM_LIGHT.with(Cell::get)
}

/// The fonts of the server theme in use (X-176), as Rune family lists for the sans and mono slots,
/// and the theme's ligatures for all text (X-218; `None`: no server theme, so no setting).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeFonts {
    pub sans: String,
    pub mono: String,
    pub ligatures: Option<bool>,
}

impl ThemeFonts {
    pub fn from_state(state: &DesktopState) -> Self {
        let (app_sans, app_mono) = rune_theme_opencode::FAMILIES;
        let set = fonts_theme(state).and_then(|theme| theme.typography.as_ref());
        let ligatures = match state.app.code_ligatures {
            CodeLigaturesPref::On => Some(true),
            CodeLigaturesPref::Off => Some(false),
            CodeLigaturesPref::Theme => Some(set.is_some_and(|set| set.ligatures)),
        };
        Self {
            sans: family_stack(set.and_then(|set| set.sans.as_deref()), app_sans),
            mono: family_stack(set.and_then(|set| set.mono.as_deref()), app_mono),
            ligatures,
        }
    }

    /// The named families of the sans and mono lists: the ligature setting applies to all text,
    /// matching the web's `* { font-variant-ligatures: var(--ligatures) !important; }` (X-218).
    fn named_families(&self) -> impl Iterator<Item = &str> {
        self.sans
            .split(',')
            .chain(self.mono.split(','))
            .map(|family| family.trim().trim_matches('"'))
            .filter(|family| !family.is_empty() && !GENERIC_FAMILIES.contains(family))
    }
}

const GENERIC_FAMILIES: [&str; 6] = [
    "system-ui",
    "ui-sans-serif",
    "ui-monospace",
    "sans-serif",
    "monospace",
    "serif",
];

/// The server theme whose fonts the app draws with: the theme whose colors are in use when it has
/// stylesheets, else the theme of the desktop's look. A theme of colors only keeps the look's fonts.
fn fonts_theme(state: &DesktopState) -> Option<&ServerTheme> {
    let themes = state.app.server_themes.as_deref()?;
    let usable = |id: &str| themes.iter().find(|theme| theme.id == id && theme.usable);
    split_palette_id(&state.theme_id)
        .and_then(|(base, _)| usable(base))
        .filter(|theme| !theme.css.is_empty())
        .or_else(|| usable(state.active_look_id()))
}

/// A family list for a Rune slot: the family that a theme names (a web font name of
/// `THEME_TEXT_FONTS` maps to its real family), then the bundled `app` family behind it.
fn family_stack(family: Option<&str>, app: &str) -> String {
    let Some(family) = family.map(str::trim).filter(|family| !family.is_empty()) else {
        return app.to_string();
    };
    let named = match family {
        "Pocket Sans" => "Geist".to_string(),
        "Pocket Inter" => "Inter".to_string(),
        "Pocket Mono" => "JetBrains Mono".to_string(),
        "Pocket Fira Code" => "Fira Code".to_string(),
        "Pocket IBM Plex Mono" => "IBM Plex Mono".to_string(),
        "Pocket Iosevka" => "Iosevka".to_string(),
        generic if GENERIC_FAMILIES.contains(&generic) => generic.to_string(),
        other => {
            let clean: String = other
                .chars()
                .filter(|c| !matches!(c, '"' | '\'' | ',' | ';' | '\\') && !c.is_control())
                .collect();
            let clean = clean.trim();
            if clean.is_empty() {
                return app.to_string();
            }
            format!("\"{clean}\"")
        }
    };
    if named.trim_matches('"').eq_ignore_ascii_case(app) {
        app.to_string()
    } else {
        format!("{named}, {app}")
    }
}

/// Puts the fonts of the server theme in use behind the app's sans and mono slots, and sets the
/// theme's ligatures on all active text and code families (X-176, X-218). The app poll calls it;
/// it asks Rune only when the fonts change. Returns whether it asked.
pub fn follow_theme_fonts(state: &DesktopState, tx: &mut Tx) -> bool {
    let next = ThemeFonts::from_state(state);
    APPLIED_FONTS.with_borrow_mut(|applied| {
        if applied.as_ref() == Some(&next) {
            return false;
        }
        if let Some(before) = applied.as_ref() {
            for family in before.named_families() {
                tx.clear_family_features(family);
            }
        }
        tx.set_font_families(next.sans.clone(), next.mono.clone());
        if let Some(on) = next.ligatures {
            let css = if on {
                "'calt' 1, 'liga' 1"
            } else {
                "'calt' 0, 'liga' 0, 'clig' 0, 'dlig' 0"
            };
            for family in next.named_families() {
                tx.set_family_features(family, css);
            }
        }
        *applied = Some(next);
        true
    })
}

/// Cached wrapper around [`build_kit`] that reuses the last built [`Kit`] whenever
/// `(spec, font_size)` hasn't changed, avoiding per-frame OKLab palette derivation.
pub fn build_kit_cached(spec: &PocketPaletteSpec, font_size: f32) -> Kit {
    build_kit_cached_stamped(spec, "", font_size)
}

/// Cached wrapper around [`build_kit`] that keys on `(spec, stamp, font_size)` so
/// live Omarchy desktop theme reloads with updated `dt.stamp` invalidate cleanly.
pub fn build_kit_cached_stamped(spec: &PocketPaletteSpec, stamp: &str, font_size: f32) -> Kit {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<Option<(PocketPaletteSpec, String, u32, Kit)>> =
            const { RefCell::new(None) };
    }
    let scale_bits = font_size.to_bits();
    CACHE.with(|cell| {
        if let Some((cached_spec, cached_stamp, cached_bits, cached_kit)) = cell.borrow().as_ref()
            && cached_spec == spec
            && cached_stamp == stamp
            && *cached_bits == scale_bits
        {
            return cached_kit.clone();
        }
        let kit = build_kit(spec, font_size);
        *cell.borrow_mut() = Some((*spec, stamp.to_string(), scale_bits, kit.clone()));
        kit
    })
}

pub(crate) fn conversation_font(s: &DesktopState, k: &Kit) -> TextStyle {
    let size = pp_state::conversation_text_size(s.app.font_size);
    TextStyle {
        size,
        line_height: size * 1.6,
        ..k.ty.body
    }
}

pub(crate) const CODE_SCALE: f32 = 5.0 / 6.0;

pub(crate) fn conversation_code_font(body: TextStyle, k: &Kit) -> TextStyle {
    TextStyle {
        size: body.size * CODE_SCALE,
        line_height: body.size * 1.25,
        ..k.ty.mono
    }
}

/// The shell keeps its own metrics. Only conversation text uses the reading preference.
pub fn build_kit_cached_for_state(state: &DesktopState) -> Kit {
    let theme = PocketTheme::from_state(state);
    build_kit_cached_stamped(&theme.spec, &theme.stamp, 14.0)
}

/// Builds a [`rune_kit::Kit`] tuned to Pi Pocket's semantic tokens and aesthetic,
/// with [`PocketTokens`] attached as a [`KitExt`] extension.
pub fn build_kit(spec: &PocketPaletteSpec, font_size: f32) -> Kit {
    let bg = color_u32(spec.bg);
    let bg_dark = color_u32(spec.bg_dark);
    let bg_darker = color_u32(spec.bg_darker);
    let bg_light = color_u32(spec.bg_light);
    let body = color_u32(spec.fg);
    let text = color_u32(spec.fg_bright);
    let accent = color_u32(spec.accent);
    let web = web_accent(spec);
    let selection = color_u32(spec.selection);
    let red = color_u32(spec.red);
    let yellow = color_u32(spec.yellow);
    let green = color_u32(spec.green);
    let cyan = color_u32(spec.cyan);
    let magenta = color_u32(spec.magenta);

    let is_light = spec.is_light;
    let is_lantern = spec.is_lantern;

    let blend = |c: Color| rune::theme::for_blend(c, bg);

    // Surfaces (mirrors Pi Pocket's style.css & lantern/frame.css).
    // On Light Mode, build a crisp paper elevation hierarchy:
    //   desk (cool/deepest) < rail < panel (subtle sidebar) < pane (reading canvas) < card (paper)
    //   with `well` softly recessed and `card_raised` subtly tinted for bubbles/active chips.
    let pane = bg;
    let (desk, rail, panel, card, card_raised, well, field) = if is_light {
        let l_bg = relative_luminance(bg);
        let rail = if l_bg - relative_luminance(bg_dark) >= 0.015 {
            bg_dark
        } else {
            mix(bg, body, 0.05)
        };
        let desk = if l_bg - relative_luminance(bg_darker) >= 0.03 {
            bg_darker
        } else {
            mix(bg, body, 0.09)
        };
        let panel = if is_lantern {
            rail
        } else {
            mix(bg, rail, 0.52)
        };
        let paper = if relative_luminance(bg_light) - l_bg >= 0.008 {
            bg_light
        } else {
            mix(bg, Color::WHITE, 0.72)
        };
        let raised = if relative_luminance(selection) > 0.52 {
            mix(paper, selection, 0.34)
        } else {
            mix(paper, rail, 0.45)
        };
        let well = mix(rail, desk, 0.25);
        (desk, rail, panel, paper, raised, well, paper)
    } else {
        let desk = bg_darker;
        let rail = bg_dark;
        let panel = if is_lantern { bg_dark } else { bg };
        let card = mix(bg, body, if is_lantern { 0.032 } else { 0.04 });
        let card_raised = mix(bg, body, if is_lantern { 0.068 } else { 0.08 });
        let well = bg_dark;
        (desk, rail, panel, card, card_raised, well, card)
    };

    // Secondary text tones in OKLab for reliable contrast across every palette.
    let muted = ensure_contrast(
        if is_lantern {
            mix(bg, body, if is_light { 0.80 } else { 0.78 })
        } else if is_light {
            mix(bg, body, 0.80)
        } else {
            mix(bg, body, 0.76)
        },
        pane,
        4.5,
        is_light,
    );
    let muted = ensure_contrast(muted, card, 4.5, is_light);
    let muted = ensure_contrast(muted, card_raised, 4.5, is_light);
    let faint = if is_lantern {
        mix(bg, body, if is_light { 0.64 } else { 0.66 })
    } else if is_light {
        mix(bg, body, 0.64)
    } else {
        mix(bg, body, 0.56)
    };

    // Hairlines & tiled window borders (quieter & warmer in Lantern mode, crisp in Light mode).
    let hair = blend(body.alpha(if is_lantern {
        if is_light { 0.10 } else { 0.08 }
    } else if is_light {
        0.12
    } else {
        0.10
    }));
    let hair_strong = blend(body.alpha(if is_lantern {
        if is_light { 0.18 } else { 0.145 }
    } else if is_light {
        0.22
    } else {
        0.17
    }));

    // Brand, accent & status colors: enforce crisp WCAG AA legibility against `pane`
    // (especially on Light Mode so green/amber/red/brand are never neon pastel on white!).
    // Web Lantern sets `--brand: var(--o-orange)` (`style.css:220`); Pocket sets `--brand: var(--accent)`.
    let brand_src = if is_lantern {
        color_u32(spec.brand)
    } else {
        web.accent
    };
    let brand = if is_light {
        ensure_contrast(brand_src, pane, 4.6, true)
    } else {
        ensure_contrast(brand_src, pane, 4.5, false)
    };
    let brand_fill = web.fill;
    let brand_fill_ink = if contrast_ratio(brand_fill, web.ink) >= 4.5 {
        web.ink
    } else {
        contrasting_ink(brand_fill, desk, text)
    };
    let dark_fill = relative_luminance(brand_fill) < relative_luminance(brand_fill_ink);
    let brand_fill_hover = ensure_contrast(web.fill_hover, brand_fill_ink, 4.5, dark_fill);
    let pressed_fill = if is_light {
        mix(brand_fill, text, 0.22)
    } else {
        mix(brand_fill, desk, 0.14)
    };
    let brand_fill_pressed = ensure_contrast(pressed_fill, brand_fill_ink, 4.5, dark_fill);
    let ok = ensure_contrast(green, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let ok_soft = blend(ok.alpha(if is_light { 0.12 } else { 0.14 }));
    let warn = ensure_contrast(yellow, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let warn_soft = blend(warn.alpha(0.12));
    let err = ensure_contrast(red, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let err_soft = blend(err.alpha(if is_light { 0.12 } else { 0.14 }));
    let info_fg = ensure_contrast(cyan, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let spark = ensure_contrast(magenta, pane, if is_light { 4.6 } else { 4.5 }, is_light);

    let link = ensure_contrast(accent, pane, if is_light { 4.6 } else { 4.5 }, is_light);
    let brand_soft = blend(brand.alpha(if is_light { 0.13 } else { 0.14 }));
    let brand_ink = if is_light {
        contrasting_ink(brand, text, Color::WHITE)
    } else {
        contrasting_ink(brand, bg_darker, text)
    };
    let focus_ring = link;
    let hover = blend(body.alpha(if is_light { 0.06 } else { 0.07 }));
    let (mark_fill, mark_fill_hover, mark_ink, mark_weight) = if is_lantern {
        let orange = color_u32(spec.brand);
        (Color::TRANSPARENT, hover, mix(orange, bg, 0.18), 400.0)
    } else {
        (brand_fill, brand_fill_hover, brand_fill_ink, 720.0)
    };
    let (count_fill, count_ink) = if is_lantern {
        (brand_fill, brand_fill_ink)
    } else {
        (text, pane)
    };

    let window_border = hair;
    let window_border_active = if is_lantern {
        mix(hair_strong, brand, if is_light { 0.32 } else { 0.34 })
    } else {
        blend(focus_ring.alpha(if is_light { 0.45 } else { 0.50 }))
    };

    let tokens = PocketTokens {
        desk,
        rail,
        panel,
        pane,
        card,
        card_raised,
        well,
        field,
        text,
        body,
        muted,
        faint,
        brand,
        brand_soft,
        brand_ink,
        brand_fill,
        brand_fill_hover,
        brand_fill_pressed,
        brand_fill_ink,
        mark_fill,
        mark_fill_hover,
        mark_ink,
        mark_weight,
        count_fill,
        count_ink,
        link,
        focus_ring,
        hair,
        hair_strong,
        window_border,
        window_border_active,
        ok,
        ok_soft,
        warn,
        warn_soft,
        err,
        err_soft,
        spark,
        is_light,
        is_lantern,
        r_window: POCKET_RADII.xl,
        r_card: POCKET_RADII.lg,
        r_control: POCKET_RADII.md,
        r_row: POCKET_RADII.sm,
        r_pill: POCKET_RADII.sm,
        r_round: ROUND,
    };

    let seed = PaletteSeed { bg, fg: body, accent: brand_fill };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Custom(focus_ring));
    k.dark = !is_light;
    k.glyph = rune_theme_opencode::GLYPHS;
    k.popover_escape = true;

    let layer_03 = mix(bg, body, if is_light { 0.11 } else { 0.12 });
    let layer_04 = selection;
    let pressed = blend(body.alpha(if is_light { 0.13 } else { 0.16 }));
    let border_strong = blend(body.alpha(if is_light { 0.30 } else { 0.26 }));

    let state_colors = |fg: Color| StateColors {
        bg: mix(bg, fg, 0.12),
        fg,
        border: mix(bg, fg, 0.36),
        icon: fg,
    };

    // Refine Palette tokens so every rune-kit component matches Pi Pocket's look.
    k.c.page = desk;
    k.c.bg_base = pane;
    k.c.bg_deep = well;
    k.c.layer_01 = card;
    k.c.layer_02 = card_raised;
    k.c.layer_03 = layer_03;
    k.c.layer_04 = layer_04;
    k.c.bg_button_neutral = card_raised;
    k.c.bg_accent = brand_fill;
    k.c.submit_fg = brand_fill_ink;
    k.c.submit_icon = brand_fill_ink;

    k.c.text_base = body;
    k.c.text_strong = text;
    k.c.text_muted = muted;
    k.c.text_weak = muted;
    k.c.text_faint = faint;
    k.c.text_accent = link;
    k.c.std_text = body;

    k.c.icon_base = body;
    k.c.icon_muted = muted;
    k.c.icon_faint = faint;
    k.c.icon_accent = link;
    k.c.icon_weaker = faint;
    k.c.std_icon = muted;
    k.c.std_icon_strong = text;

    k.c.border_muted = hair;
    k.c.border_base = hair_strong;
    k.c.border_strong = border_strong;
    k.c.border_focus = focus_ring;
    k.c.border_weak = mix(bg, body, 0.10);
    k.c.border_hover = mix(bg, body, 0.20);
    k.c.border_active = window_border_active;
    k.c.std_border = mix(bg, body, 0.17);

    k.c.hover = hover;
    k.c.pressed = pressed;
    k.c.scrim = blend(desk.alpha(0.55));

    k.c.surface_base = card;
    k.c.surface_weak = well;
    k.c.surface_hover = hover;
    k.c.surface_raised = card_raised;
    k.c.surface_raised_base = card_raised;
    k.c.surface_raised_hover = layer_03;

    k.c.success = state_colors(ok);
    k.c.warning = state_colors(warn);
    k.c.danger = state_colors(err);
    k.c.info = state_colors(info_fg);

    k.roles = TextRoles {
        meta: Some(muted),
        link: Some(link),
        code: None,
        added: Some(ok),
        removed: Some(err),
        error: Some(err),
    };

    k.radius = POCKET_RADII;

    // Match OpenCode's crisp Inter / IBM Plex Mono baseline weights before scaling.
    k.ty.ui = TextStyle::new(13.0, 440.0).lh(20.0).tracking(-0.04);
    k.ty.ui_medium = TextStyle::new(13.0, 530.0).lh(20.0).tracking(-0.04);
    k.ty.ui_compact = TextStyle::new(13.0, 440.0).lh(16.0).tracking(-0.04);
    k.ty.body = TextStyle::new(14.0, 400.0).lh(22.0);
    k.ty.body_medium = TextStyle::new(14.0, 520.0).lh(22.0);
    k.ty.mono = TextStyle::new(12.5, 400.0).mono().lh(19.0);

    let scale = if font_size.is_finite() && font_size > 0.0 {
        (font_size / 14.0).clamp(0.5, 3.0)
    } else {
        1.0
    };
    k = k.with_text_scale(scale);

    k.with_ext(tokens)
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;

    #[test]
    fn pocket_dark_builds_kit_with_ext_and_scale() {
        let spec = PocketPaletteSpec::pocket_dark();
        let kit = build_kit(&spec, 14.5);

        assert!(kit.dark);
        assert_eq!(kit.c.page, color_u32(spec.bg_darker));
        assert_eq!(kit.c.bg_base, color_u32(spec.bg));
        assert_eq!(kit.c.bg_deep, color_u32(spec.bg_dark));
        assert_eq!(kit.c.text_base, color_u32(spec.fg));
        assert_eq!(kit.c.text_strong, color_u32(spec.fg_bright));
        assert_eq!(kit.c.text_accent, color_u32(spec.accent));
        assert_eq!(kit.c.border_focus, color_u32(spec.accent));
        assert!((kit.ty.body.size - 14.5).abs() < 0.01);

        let ext = kit.ext::<PocketTokens>();
        assert!(matches!(ext, Cow::Borrowed(_)));
        assert!(!ext.is_light);
        assert!(!ext.is_lantern);
        assert_eq!(ext.desk, color_u32(spec.bg_darker));
        assert_eq!(ext.pane, color_u32(spec.bg));
        assert_eq!(ext.brand, web_accent(&spec).accent);
    }

    #[test]
    fn corner_scale_matches_kit_across_looks_and_keeps_round_indicators() {
        for spec in [
            PocketPaletteSpec::pocket_dark(),
            PocketPaletteSpec::pocket_light(),
            PocketPaletteSpec::lantern(),
        ] {
            let kit = build_kit(&spec, 14.0);
            let t = kit.ext::<PocketTokens>();
            let r = &kit.radius;
            assert_eq!([r.xs, r.sm, r.md, r.lg, r.xl], [1.5, 2.0, 3.0, 4.0, 5.0]);
            assert_eq!(
                [t.r_row, t.r_control, t.r_card, t.r_window],
                [r.sm, r.md, r.lg, r.xl]
            );
            assert_eq!(t.r_pill, r.sm);
            assert_eq!(t.r_round, 999.0);
            let shadow = t.overlay_shadow(3.0);
            assert_eq!(shadow.blur, 12.0);
            assert_eq!(shadow.color.a, if t.is_light { 0.08 } else { 0.22 });
        }
    }

    #[test]
    fn status_dots_stay_circular_at_every_size() {
        use rune::{Env, Runtime};

        fn view(t: &PocketTokens, _: &mut Cx<PocketTokens>) -> El {
            let mut row = rune::row().w(100.0).h(20.0);
            for size in [6.0, 6.5, 7.0, 8.0] {
                row = row.child(t.status_dot(size, t.ok).key(format!("dot-{size}")));
            }
            row
        }
        let k = build_kit(&PocketPaletteSpec::pocket_dark(), 14.0);
        let tokens = k.ext::<PocketTokens>().into_owned();
        let mut rt = Runtime::new(tokens, view, (100.0, 20.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let all = rt.elements();
        for size in [6.0, 6.5, 7.0, 8.0] {
            let key = format!("dot-{size}");
            let dot = all.iter().find(|e| e.key.as_ref() == Some(&key)).unwrap();
            assert_eq!(dot.target[2..], [size, size]);
            assert!(dot.radius >= size / 2.0);
        }
    }

    #[test]
    fn tiled_chat_uses_shared_corners_and_keeps_the_account_avatar_round() {
        use rune::{Env, Runtime};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.tiling = true;
        let kit = build_kit_cached_for_state(&st);
        let t = kit.ext::<PocketTokens>();
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        let all = rt.elements();
        for (key, radius) in [
            ("nav-window", t.r_window),
            ("main-pane", t.r_window),
            ("composer-card", t.r_card),
            ("composer-send-btn", t.r_control),
        ] {
            let el = all
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"));
            assert_eq!(el.radius, radius, "{key}");
        }
        assert!(all.iter().any(|e| {
            !e.exiting
                && e.path.contains("rail-dest-Account")
                && e.target[2..] == [25.0, 25.0]
                && e.radius >= 12.5
        }));
    }

    #[test]
    fn light_and_lantern_modes_apply_expected_overrides() {
        let light = build_kit(&PocketPaletteSpec::pocket_light(), 14.0);
        assert!(!light.dark);
        let light_tok = light.ext::<PocketTokens>();
        assert!(light_tok.is_light);
        assert_eq!(light_tok.brand_ink, Color::WHITE);

        let lantern = build_kit(&PocketPaletteSpec::lantern(), 14.0);
        assert!(lantern.dark);
        let lantern_tok = lantern.ext::<PocketTokens>();
        assert!(lantern_tok.is_lantern);
        assert_eq!(lantern_tok.panel, color_u32(PocketPaletteSpec::lantern().bg_dark));
    }

    fn scroll_probe(pocket: bool) -> (Vec<rune::ElementInfo>, PocketTokens) {
        use rune::{Env, Runtime, ScrollSpec, col, text};
        struct S(bool);
        fn view(s: &S, _: &mut rune::Cx<S>) -> El {
            let k = build_kit(&PocketPaletteSpec::pocket_dark(), 14.0);
            let mut list = col()
                .key("list")
                .w(240.0)
                .h(200.0)
                .scroll(ScrollSpec::default());
            for i in 0..60 {
                list = list.child(text(format!("row {i}")));
            }
            let list = if s.0 {
                list.pocket_scroll_bar(&k)
            } else {
                list.scroll_bar(&k)
            };
            col().key("root").w(400.0).h(400.0).child(list)
        }
        let mut rt = Runtime::new(S(pocket), view, (400.0, 400.0), Env::new(true, 1.0));
        for step in 0..6 {
            rt.frame(step as f64 * 0.5);
        }
        let k = build_kit(&PocketPaletteSpec::pocket_dark(), 14.0);
        let t = *k.ext::<PocketTokens>();
        (rt.elements(), t)
    }

    fn visible_thumbs(els: &[rune::ElementInfo], thumb: Color) -> usize {
        els.iter()
            .filter(|e| {
                !e.exiting
                    && e.rect[2] > 0.0
                    && e.rect[3] > 0.0
                    && e.opacity > 0.0
                    && e.layer_opacity > 0.0
                    && e.effective_fill.unwrap_or(e.fill) == thumb
            })
            .count()
    }

    #[test]
    fn long_list_shows_its_scroll_thumb_at_rest() {
        let (els, t) = scroll_probe(true);
        assert!(
            visible_thumbs(&els, t.hair_strong) >= 1,
            "the pocket scroll bar must show a hairline thumb at rest (L-032)"
        );
    }

    #[test]
    fn kit_scroll_bar_hides_at_rest_under_the_overlay_setting() {
        // The control case: the plain kit bar follows the system setting (overlay in a
        // headless run), so a list at rest shows no thumb. This is why L-032 needs the pocket bar.
        let (els, t) = scroll_probe(false);
        let k = build_kit(&PocketPaletteSpec::pocket_dark(), 14.0);
        assert_eq!(visible_thumbs(&els, k.c.border_base), 0);
        assert_eq!(visible_thumbs(&els, t.hair_strong), 0);
    }

    #[test]
    fn tooltip_look_follows_dark_and_light_tokens() {
        for spec in [
            PocketPaletteSpec::pocket_dark(),
            PocketPaletteSpec::pocket_light(),
            PocketPaletteSpec::lantern(),
        ] {
            let k = build_kit(&spec, 14.0);
            let t = k.ext::<PocketTokens>();
            let look = tooltip_look(&k);
            assert_eq!(look.fill, t.card_raised);
            assert_eq!(look.ink, t.text);
            assert!(contrast_ratio(look.fill, look.ink) >= 4.5);
            if !spec.is_light {
                assert!(relative_luminance(look.fill) < 0.1, "dark tooltip fill");
            }
        }
    }

    #[test]
    fn mix_endpoints_are_exact() {
        let a = color_u32(0x14161b);
        let b = color_u32(0xdce1ea);
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
    }

    #[test]
    fn all_palettes_meet_wcag_aa_contrast_and_light_surface_hierarchy() {
        for pal in pp_state::PALETTES {
            let spec = palette_spec_from_def(pal, pal.look_hint);
            let kit = build_kit(&spec, 14.0);
            let t = kit.ext::<PocketTokens>();

            // Brand button/pill ink contrast >= 4.5:1 across all dark & light palettes
            let brand_cr = contrast_ratio(t.brand, t.brand_ink);
            assert!(
                brand_cr >= 4.5,
                "palette `{}` brand_ink contrast {brand_cr:.2} < 4.5",
                pal.id
            );

            for fill in [t.brand_fill, t.brand_fill_hover, t.brand_fill_pressed] {
                assert!(contrast_ratio(fill, t.brand_fill_ink) >= 4.5, "{}: button", pal.id);
            }
            for surface in [t.card, t.card_raised] {
                assert!(contrast_ratio(surface, t.muted) >= 4.5, "{}: card", pal.id);
            }

            // Status, link & muted readability against reading pane
            for (role, fg) in [
                ("ok", t.ok),
                ("warn", t.warn),
                ("err", t.err),
                ("link", t.link),
                ("brand", t.brand),
                ("muted", t.muted),
                ("body", t.body),
            ] {
                let cr = contrast_ratio(fg, t.pane);
                assert!(
                    cr >= 4.5,
                    "palette `{}` {role} vs pane contrast {cr:.2} < 4.5",
                    pal.id
                );
            }

            // ink_on() guarantees >= 4.5:1 on every semantic filled badge
            for (role, fill) in [
                ("brand", t.brand),
                ("ok", t.ok),
                ("warn", t.warn),
                ("err", t.err),
                ("text", t.text),
            ] {
                let ink = t.ink_on(fill);
                let cr = contrast_ratio(fill, ink);
                assert!(
                    cr >= 4.5,
                    "palette `{}` ink_on({role}) contrast {cr:.2} < 4.5",
                    pal.id
                );
            }

            // Light palettes have crisp paper surface elevation hierarchy
            if pal.is_light {
                // A pure white ground (web `white`) has no brighter paper: the card stays white.
                let white_ground = pal.bg == 0xffffff;
                assert!(
                    relative_luminance(t.card) > relative_luminance(t.pane)
                        || (white_ground
                            && relative_luminance(t.card) >= relative_luminance(t.pane) - 1e-4),
                    "light palette `{}` card must be brighter paper than pane",
                    pal.id
                );
                assert!(
                    relative_luminance(t.pane) > relative_luminance(t.panel),
                    "light palette `{}` sidebar panel must subtly separate from pane",
                    pal.id
                );
                assert!(
                    relative_luminance(t.panel) > relative_luminance(t.desk),
                    "light palette `{}` desk must be deeper than sidebar panel",
                    pal.id
                );
                assert!(
                    relative_luminance(t.card) > relative_luminance(t.well),
                    "light palette `{}` well must be recessed relative to card",
                    pal.id
                );
            }
        }
    }

    #[test]
    fn omarchy_light_theme_with_bright_accents_preserves_legibility() {
        let mut colors = std::collections::HashMap::new();
        colors.insert("background".into(), "#f8f9fb".into());
        colors.insert("foreground".into(), "#1e222b".into());
        colors.insert("accent".into(), "#48a0ff".into());
        colors.insert("orange".into(), "#ffbb33".into());
        colors.insert("green".into(), "#44ee66".into());
        colors.insert("yellow".into(), "#ffee22".into());
        colors.insert("red".into(), "#ff6677".into());
        colors.insert("cyan".into(), "#33dddd".into());
        colors.insert("mode".into(), "light".into());

        let pal = Palette::from_desktop_theme("Neon Light", &colors);
        assert!(pal.is_light);
        let spec = palette_spec_from_palette(&pal, ThemeLook::Pocket);
        let kit = build_kit(&spec, 14.0);
        let t = kit.ext::<PocketTokens>();

        assert!(contrast_ratio(t.brand, t.brand_ink) >= 4.5);
        assert!(contrast_ratio(t.ok, t.pane) >= 4.5);
        assert!(contrast_ratio(t.warn, t.pane) >= 4.5);
        assert!(contrast_ratio(t.err, t.pane) >= 4.5);
        assert!(contrast_ratio(t.link, t.pane) >= 4.5);
        assert!(relative_luminance(t.card) > relative_luminance(t.pane));
        assert!(relative_luminance(t.pane) > relative_luminance(t.desk));
    }

    #[test]
    fn desktop_theme_resolves_omarchy_colors_and_falls_back_to_tokyo_night() {
        let mut st = DesktopState::default();
        st.theme_id = "desktop".into();

        // Fallback to tokyo-night when desktop_theme is None
        let fallback = PocketTheme::from_state(&st);
        assert!(fallback.is_desktop);
        assert_eq!(fallback.spec.bg, 0x1a1b26);

        // Live Omarchy desktop theme with stamp
        let mut colors = std::collections::HashMap::new();
        colors.insert("background".into(), "#102030".into());
        colors.insert("foreground".into(), "#e0e8f0".into());
        colors.insert("accent".into(), "#ff8800".into());
        st.app.desktop_theme = Some(pp_protocol::DesktopTheme {
            name: "Omarchy Custom".into(),
            colors,
            wallpaper: false,
            stamp: "stamp-1".into(),
        });
        let live = PocketTheme::from_state(&st);
        assert!(live.is_desktop);
        assert_eq!(live.stamp, "stamp-1");
        assert_eq!(live.spec.bg, 0x102030);
        assert_eq!(live.spec.accent, 0xff8800);

        let k1 = build_kit_cached_for_state(&st);
        assert_eq!(k1.c.bg_base, color_u32(0x102030));
        if let Some(dt) = st.app.desktop_theme.as_mut() {
            dt.colors.insert("background".into(), "#203040".into());
            dt.stamp = "stamp-2".into();
        }
        let k2 = build_kit_cached_for_state(&st);
        assert_eq!(k2.c.bg_base, color_u32(0x203040));
    }

    // ── SA-02: the theme accent, as the web app paints it ──────────────────────────────────

    /// sRGB bytes of a color.
    fn rgb8(c: Color) -> [u8; 3] {
        let hex = c.hex();
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
        [byte(1), byte(3), byte(5)]
    }

    fn close(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1)
    }

    /// The browser's `oklch(from #hue l calc(c * scale) h)` (or chroma `c_abs`), in f64 and
    /// apart from the code under test: OKLab, then the channels clip, as Chrome paints them.
    fn css_oklch(hue: u32, l: f64, scale: f64, c_abs: Option<f64>) -> [u8; 3] {
        let dec = |v: u32| {
            let c = f64::from(v & 0xff) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (dec(hue >> 16), dec(hue >> 8), dec(hue));
        let lm = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let mm = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let sm = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let a = 1.9779984951 * lm - 2.4285922050 * mm + 0.4505937099 * sm;
        let bb = 0.0259040371 * lm + 0.7827717662 * mm - 0.8086757660 * sm;
        let h = bb.atan2(a);
        let c = c_abs.unwrap_or(a.hypot(bb) * scale);
        let (a, bb) = (c * h.cos(), c * h.sin());
        let l_ = (l + 0.3963377774 * a + 0.2158037573 * bb).powi(3);
        let m_ = (l - 0.1055613458 * a - 0.0638541728 * bb).powi(3);
        let s_ = (l - 0.0894841775 * a - 1.2914855480 * bb).powi(3);
        let enc = |x: f64| {
            let x = x.clamp(0.0, 1.0);
            let e = if x <= 0.0031308 {
                12.92 * x
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            };
            (e * 255.0).round() as u8
        };
        [
            enc(4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_),
            enc(-1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_),
            enc(-0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_),
        ]
    }

    /// OKLCH hue angle in degrees.
    fn hue_deg(c: Color) -> f32 {
        let [_, a, b, _] = c.to_oklab();
        b.atan2(a).to_degrees().rem_euclid(360.0)
    }

    fn hue_gap(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    /// The web Pocket look (`web/themes/pocket/theme.css`): `(hue, --accent, --accent-fill,
    /// --accent-ink)` of a built-in palette, restated from the CSS rules.
    fn web_pocket_reference(pal: &PaletteDef) -> (u32, [u8; 3], [u8; 3], [u8; 3]) {
        match (pal.id, pal.is_light) {
            ("pocket-dark", _) => (
                0xff7a5c,
                css_oklch(0xff7a5c, 0.74, 1.06, None),
                css_oklch(0xff7a5c, 0.72, 1.04, None),
                [0x14, 0x16, 0x1b],
            ),
            ("pocket-light", _) => (
                0xe05638,
                css_oklch(0xe05638, 0.52, 1.12, None),
                css_oklch(0xe05638, 0.56, 1.12, None),
                [0xff, 0xff, 0xff],
            ),
            (_, light) => (
                pal.accent,
                css_oklch(
                    pal.accent,
                    if light { 0.49 } else { 0.76 },
                    if light { 1.25 } else { 1.15 },
                    None,
                ),
                css_oklch(pal.accent, 0.74, 1.0, None),
                css_oklch(pal.accent, 0.2, 1.0, Some(0.02)),
            ),
        }
    }

    #[test]
    fn every_builtin_theme_paints_its_accent_chrome_in_the_web_accent() {
        for pal in pp_state::PALETTES {
            for look in [ThemeLook::Pocket, ThemeLook::Lantern] {
                let spec = palette_spec_from_def(pal, look);
                let kit = build_kit(&spec, 14.0);
                let t = *kit.ext::<PocketTokens>();
                let at = format!("{} in the {} look", pal.id, look.label());

                let hue = if spec.is_lantern {
                    // Web base `style.css`: `--brand: var(--o-orange)` (line 220, X-124), while
                    // `--accent` / `--accent-fill` / `--accent-ink` come from `--o-accent`.
                    let raw_brand = color_u32(pal.brand);
                    if contrast_ratio(raw_brand, t.pane) >= 4.6 {
                        assert_eq!(t.brand, raw_brand, "{at}: --brand (--o-orange)");
                    }
                    let raw = color_u32(pal.accent);
                    if !pal.is_light {
                        assert_eq!(t.brand_fill, raw, "{at}: --accent-fill");
                        if contrast_ratio(raw, color_u32(pal.bg)) >= 4.5 {
                            assert_eq!(t.brand_fill_ink, color_u32(pal.bg), "{at}: --accent-ink");
                        }
                    }
                    pal.accent
                } else {
                    let (hue, accent, fill, ink) = web_pocket_reference(pal);
                    assert!(
                        close(rgb8(t.brand), accent),
                        "{at}: brand {:?} != web --accent {accent:?}",
                        rgb8(t.brand)
                    );
                    assert!(
                        close(rgb8(t.brand_fill), fill),
                        "{at}: fill {:?} != web --accent-fill {fill:?}",
                        rgb8(t.brand_fill)
                    );
                    // An exact grey accent (web `white`, `#6e6e6e`) has no hue: the ink's 0.02
                    // chroma then points where rounding puts it. Its lightness still holds.
                    let [_, ha, hb, _] = color_u32(hue).to_oklab();
                    if ha.hypot(hb) < 1e-3 {
                        let [l, ..] = t.brand_fill_ink.to_oklab();
                        assert!((l - 0.2).abs() < 0.01, "{at}: ink lightness {l:.3}");
                    } else {
                        assert!(
                            close(rgb8(t.brand_fill_ink), ink),
                            "{at}: ink {:?} != web --accent-ink {ink:?}",
                            rgb8(t.brand_fill_ink)
                        );
                    }
                    hue
                };

                // The hue is the theme accent of `themes.rs` (coral only for Pocket neutral).
                let want = hue_deg(color_u32(hue));
                // A Lantern light fill is mixed toward the body text (`color-mix(… 76%, --body)`).
                let lantern_light = spec.is_lantern && pal.is_light;
                // A grey accent (web `vantablack`, `white`, `solitude`) has no hue to keep.
                let [_, ha, hb, _] = color_u32(hue).to_oklab();
                let grey = ha.hypot(hb) < 0.03;
                for (role, c) in [("brand", t.brand), ("brand_fill", t.brand_fill)] {
                    if grey || (lantern_light && role == "brand_fill") {
                        continue;
                    }
                    // In Lantern look, `brand` is `--o-orange` (`pal.brand`, X-124), while
                    // `brand_fill` keeps the theme accent hue (`pal.accent`).
                    let target_hue = if spec.is_lantern && role == "brand" {
                        let [_, ba, bb, _] = color_u32(pal.brand).to_oklab();
                        if ba.hypot(bb) < 0.03 {
                            continue;
                        }
                        hue_deg(color_u32(pal.brand))
                    } else {
                        want
                    };
                    let gap = hue_gap(hue_deg(c), target_hue);
                    assert!(
                        gap < 8.0,
                        "{at}: {role} hue is {gap:.1} deg from expected hue"
                    );
                }
                let brand_gap = hue_gap(hue_deg(color_u32(pal.brand)), want);
                if hue == pal.accent && brand_gap > 20.0 && !lantern_light && !grey {
                    let gap = hue_gap(hue_deg(t.brand_fill), hue_deg(color_u32(pal.brand)));
                    assert!(
                        gap > 14.0,
                        "{at}: the fill still has the brand (orange) hue"
                    );
                }

                // Text sits on the fill (`+ New`, the π tile), and the marks sit on the pane.
                let ink_cr = contrast_ratio(t.brand_fill, t.brand_fill_ink);
                assert!(ink_cr >= 4.5, "{at}: + New text contrast {ink_cr:.2} < 4.5");
                let mark_cr = contrast_ratio(t.brand, t.pane);
                assert!(
                    mark_cr >= 4.5,
                    "{at}: accent on the pane {mark_cr:.2} < 4.5"
                );
            }
        }
    }

    #[test]
    fn web_screenshots_pin_the_fill_of_tokyo_night_and_catppuccin_latte() {
        // Pixels of `+ New` and the π tile in evidence/SW-A/45-… and 46-…-web-1280x800.png.
        for (id, web_pixel) in [
            ("tokyo-night", [0x80, 0xa9, 0xfe]),
            ("catppuccin-latte", [0x57, 0xa2, 0xff]),
        ] {
            let (_, pal) = palette_by_id(id).unwrap();
            let t = *build_kit(&palette_spec_from_def(pal, ThemeLook::Pocket), 14.0)
                .ext::<PocketTokens>();
            assert!(
                close(rgb8(t.brand_fill), web_pixel),
                "{id}: {:?}",
                rgb8(t.brand_fill)
            );
        }
    }

    #[test]
    fn accent_hue_maps_pocket_neutral_to_coral_and_every_other_palette_to_its_accent() {
        for pal in pp_state::PALETTES {
            let want = match pal.id {
                "pocket-dark" => AccentHue::PocketNeutral,
                "pocket-light" => AccentHue::PocketNeutralLight,
                _ => AccentHue::Palette,
            };
            assert_eq!(pal.accent_hue(), want, "{}", pal.id);
            assert_eq!(Palette::from(pal).accent_hue(), want, "{}", pal.id);
        }
        assert_eq!(
            AccentHue::of_palette("pocket-neutral", false),
            AccentHue::PocketNeutral
        );
        assert_eq!(
            AccentHue::of_palette("pocket-neutral-light", true),
            AccentHue::PocketNeutralLight
        );
        assert_eq!(AccentHue::of_palette("desktop", false), AccentHue::Palette);
    }

    /// The main window drawn headless in a theme and a look (the chat scene, as SW-A compared it).
    fn main_window_in(theme: &str, look: ThemeLook) -> (rune::Runtime<DesktopState>, PocketTokens) {
        let mut st = DesktopState::default();
        st.apply_scene("chat");
        st.app.look = look;
        st.select_theme_id(theme);
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        let mut rt = rune::Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            rune::Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        (rt, t)
    }

    fn live(rt: &rune::Runtime<DesktopState>) -> Vec<rune::ElementInfo> {
        rt.elements().into_iter().filter(|e| !e.exiting).collect()
    }

    fn keyed(els: &[rune::ElementInfo], key: &str) -> rune::ElementInfo {
        els.iter()
            .find(|e| e.key.as_deref() == Some(key))
            .cloned()
            .unwrap_or_else(|| panic!("no element keyed {key}"))
    }

    #[test]
    fn main_window_paints_the_rail_mark_new_button_tile_and_pi_in_the_theme_accent() {
        for (theme, look) in [
            ("tokyo-night", ThemeLook::Pocket),
            ("gruvbox", ThemeLook::Pocket),
            ("gruvbox", ThemeLook::Lantern),
        ] {
            let (rt, t) = main_window_in(theme, look);
            let els = live(&rt);
            assert_eq!(rt.state.app.look, look, "{theme}: the palette keeps the look");
            let pal = palette_by_id(theme).unwrap().1;
            let orange = color_u32(pal.brand);

            // `+ New`: the accent fill, with the accent ink on it.
            let new = keyed(&els, "sidebar-new-session");
            assert_eq!(new.fill, t.brand_fill, "{theme}: + New fill");
            assert_ne!(new.fill, orange, "{theme}: + New is not the brand orange");
            let label = els
                .iter()
                .find(|e| e.path.starts_with(&new.path) && e.text.as_deref() == Some("New"))
                .expect("+ New label");
            assert_eq!(
                label.text_color,
                Some(t.brand_fill_ink),
                "{theme}: + New text"
            );
            assert!(contrast_ratio(new.fill, t.brand_fill_ink) >= 4.5);

            // The π at the top of the rail: a tile in the accent fill (Pocket), no tile (Lantern).
            let tile = keyed(&els, "rail-brand-home");
            let pi_mark = els
                .iter()
                .find(|e| e.path.starts_with(&tile.path) && e.text.as_deref() == Some("π"))
                .expect("rail π");
            if look == ThemeLook::Pocket {
                assert_eq!(tile.fill, t.brand_fill, "{theme}: π tile fill");
                assert_eq!(pi_mark.text_color, Some(t.brand_fill_ink), "{theme}: π on the tile");
            } else {
                assert_eq!(tile.fill.a, 0.0, "{theme}: no π tile in the Lantern look");
                // `color-mix(in oklab, var(--brand) 82%, var(--bg))`, `--brand` the palette orange.
                let want = mix(orange, color_u32(pal.bg), 0.18);
                assert_eq!(pi_mark.text_color, Some(want), "{theme}: Lantern π color");
            }

            // The active rail mark: the 2.5 pt bar beside the open place.
            let place = els
                .iter()
                .find(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("rail-dest-"))
                        && els.iter().any(|m| {
                            m.path.starts_with(&e.path) && m.rect[2] < 3.0 && m.fill == t.brand
                        })
                })
                .unwrap_or_else(|| panic!("{theme}: no rail place shows the accent mark"));
            let mark = els
                .iter()
                .find(|m| m.path.starts_with(&place.path) && m.rect[2] < 3.0 && m.rect[3] > 10.0)
                .expect("rail mark");
            assert_eq!(mark.fill, t.brand, "{theme}: rail mark");
            if look == ThemeLook::Pocket {
                assert_ne!(
                    mark.fill, orange,
                    "{theme}: rail mark is not the brand orange"
                );
            }

            // The assistant's π beside a reply.
            let pi = els
                .iter()
                .find(|e| e.text.as_deref() == Some("π") && e.path.contains("-asst-"))
                .unwrap_or_else(|| panic!("{theme}: no assistant π"));
            assert_eq!(pi.text_color, Some(t.brand), "{theme}: assistant π");
        }

        let (_, tokyo) = main_window_in("tokyo-night", ThemeLook::Pocket);
        assert_eq!(
            rgb8(tokyo.brand_fill),
            [0x80, 0xa9, 0xfe],
            "the web pixel of + New"
        );
    }

    #[test]
    fn a_theme_card_press_does_no_blocking_work_on_the_ui_thread() {
        use std::sync::{Arc, Mutex};

        // The write path records the thread and the theme of each write. No clock: the test
        // proves where the write runs, not how long a press takes (X-98).
        let writes: Arc<Mutex<Vec<(std::thread::ThreadId, String)>>> = Arc::default();
        let sink_writes = Arc::clone(&writes);
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        // A debounce longer than the test: every press only queues its snapshot.
        st.set_prefs_saver_for_test(
            std::time::Duration::from_secs(3600),
            Arc::new(move |prefs| {
                sink_writes
                    .lock()
                    .unwrap()
                    .push((std::thread::current().id(), prefs.theme_id.clone()));
                Ok(())
            }),
        );
        let mut rt = rune::Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            rune::Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        let ui_thread = std::thread::current().id();
        let cards = ["catppuccin-mocha", "everforest", "catppuccin-mocha", "gruvbox"];
        for (n, card) in cards.into_iter().enumerate() {
            let key = format!("pal-card-{card}");
            rt.update(|_, tx| {
                tx.scroll_center_in_instant("settings-workspace-scroll", &key);
            });
            rt.frame(1.5 + n as f64 * 0.1);
            rt.click(&key);
            assert_eq!(rt.state.theme_id, card);
            assert!(
                writes.lock().unwrap().is_empty(),
                "a theme card press wrote the prefs on the press"
            );
            rt.frame(2.0 + n as f64 * 0.5);
        }
        // Shutdown hands the newest snapshot of the burst to the writer: one write, off the UI thread.
        drop(rt);
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1, "one write for a burst of presses: {writes:?}");
        assert_ne!(writes[0].0, ui_thread, "the write ran on the UI thread");
        assert_eq!(writes[0].1, "gruvbox", "the newest snapshot");
    }

    // ── T-48b: the web palettes, the look, the accent fills, and the palette cards ──────────

    #[test]
    fn gruvbox_accent_chrome_resolves_to_the_web_aqua() {
        // `gruvbox` in `web/themes.js:180-202`: the accent is aqua `#7daea3`, not gold `#d79921`.
        let (_, pal) = palette_by_id("gruvbox").unwrap();
        assert_eq!(pal.accent, 0x7daea3);
        let pocket = *build_kit(&palette_spec_from_def(pal, ThemeLook::Pocket), 14.0)
            .ext::<PocketTokens>();
        let accent = css_oklch(0x7daea3, 0.76, 1.15, None);
        let fill = css_oklch(0x7daea3, 0.74, 1.0, None);
        let ink = css_oklch(0x7daea3, 0.2, 1.0, Some(0.02));
        assert!(close(rgb8(pocket.brand), accent), "--accent {:?}", rgb8(pocket.brand));
        assert!(close(rgb8(pocket.brand_fill), fill), "--accent-fill {:?}", rgb8(pocket.brand_fill));
        assert!(close(rgb8(pocket.brand_fill_ink), ink), "--accent-ink {:?}", rgb8(pocket.brand_fill_ink));
        let aqua = hue_deg(color_u32(0x7daea3));
        for c in [pocket.brand, pocket.brand_fill, pocket.mark_fill] {
            assert!(hue_gap(hue_deg(c), aqua) < 8.0, "aqua hue");
        }
        let lantern = *build_kit(&palette_spec_from_def(pal, ThemeLook::Lantern), 14.0)
            .ext::<PocketTokens>();
        assert_eq!(lantern.brand, color_u32(pal.brand), "Lantern: --brand is --o-orange (X-124)");
        assert_eq!(lantern.brand_fill, color_u32(0x7daea3));
        assert_eq!(lantern.brand_fill_ink, color_u32(0x282828), "Lantern: --accent-ink is --bg");
    }

    /// The web's own text-on-fill pair for a palette in a look, restated from the CSS rules:
    /// Pocket `themes/pocket/theme.css:66-81`, `124-134`, `153-162`; Lantern `style.css:208-211`,
    /// `356-368`.
    fn web_fill_pair(pal: &PaletteDef, look: ThemeLook) -> ([u8; 3], [u8; 3]) {
        if look == ThemeLook::Pocket {
            let (_, _, fill, ink) = web_pocket_reference(pal);
            return (fill, ink);
        }
        if pal.is_light {
            let fill = mix(color_u32(pal.accent), color_u32(pal.fg), 0.24);
            (rgb8(fill), [0xff, 0xff, 0xff])
        } else {
            (rgb8(color_u32(pal.accent)), rgb8(color_u32(pal.bg)))
        }
    }

    fn contrast_u8(a: [u8; 3], b: [u8; 3]) -> f32 {
        let c = |v: [u8; 3]| color_u32((u32::from(v[0]) << 16) | (u32::from(v[1]) << 8) | u32::from(v[2]));
        contrast_ratio(c(a), c(b))
    }

    #[test]
    fn text_on_every_accent_fill_reads_at_aa_or_as_the_web_has_it() {
        let mut web_under_aa = Vec::new();
        for pal in pp_state::PALETTES {
            for look in [ThemeLook::Pocket, ThemeLook::Lantern] {
                let t = *build_kit(&palette_spec_from_def(pal, look), 14.0).ext::<PocketTokens>();
                let at = format!("{} in the {} look", pal.id, look.label());
                let (web_fill, web_ink) = web_fill_pair(pal, look);
                let web_cr = contrast_u8(web_fill, web_ink);
                if web_cr < 4.5 {
                    web_under_aa.push(format!("{at}: web {web_cr:.2}"));
                }
                for (role, fill, ink) in [
                    ("accent fill", t.brand_fill, t.brand_fill_ink),
                    ("rail count", t.count_fill, t.count_ink),
                ] {
                    let cr = contrast_ratio(fill, ink);
                    let as_web = close(rgb8(fill), web_fill) && close(rgb8(ink), web_ink);
                    assert!(cr >= 4.5 || as_web, "{at}: {role} text {cr:.2} < 4.5");
                }
                if look == ThemeLook::Pocket {
                    assert_eq!((t.mark_fill, t.mark_ink), (t.brand_fill, t.brand_fill_ink), "{at}");
                }
            }
        }
        // Reported, not changed: a web pair under 4.5:1 (the desktop takes an AA ink instead).
        eprintln!("web accent fill pairs under 4.5:1: {web_under_aa:#?}");
    }

    #[test]
    fn choosing_a_palette_keeps_the_look() {
        for look in [ThemeLook::Pocket, ThemeLook::Lantern] {
            let mut st = DesktopState::default();
            st.app.look = look;
            for pal in pp_state::PALETTES {
                st.select_theme_id(pal.id);
                assert_eq!(st.app.look, look, "{}", pal.id);
                assert_eq!(st.app.active_palette().id, pal.id);
                let theme = PocketTheme::from_state(&st);
                assert_eq!(theme.spec.is_lantern, look == ThemeLook::Lantern, "{}", pal.id);
            }
            st.select_theme_id("desktop");
            assert_eq!(st.app.look, look, "desktop");
        }
    }

    #[test]
    fn appearance_cards_show_six_palette_dots_and_switches_take_the_accent_fill() {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.select_theme_id("catppuccin-latte");
        st.app.fold_activity = true;
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        let mut rt = rune::Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            rune::Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let els = live(&rt);
        for pal in pp_state::PALETTES {
            let card = keyed(&els, &format!("pal-card-{}", pal.id));
            assert_eq!(card.fill, color_u32(pal.bg), "{}: the card is in its own ground", pal.id);
            let dots = keyed(&els, &format!("pal-dots-{}", pal.id));
            let fills: Vec<Color> = els
                .iter()
                .filter(|e| {
                    e.path.starts_with(&dots.path)
                        && e.path != dots.path
                        && (e.rect[2] - 10.0).abs() < 0.5
                        && (e.rect[3] - 10.0).abs() < 0.5
                })
                .map(|e| e.fill)
                .collect();
            let want: Vec<Color> = [pal.red, pal.yellow, pal.green, pal.cyan, pal.blue, pal.magenta]
                .into_iter()
                .map(color_u32)
                .collect();
            assert_eq!(fills, want, "{}: red to magenta", pal.id);
        }

        // Item 4: an Appearance switch that is on is the accent fill with the accent ink knob.
        assert_ne!(t.brand_fill, t.brand, "Catppuccin Latte: the fill is not the text accent");
        let track = els
            .iter()
            .find(|e| (e.rect[2] - 36.0).abs() < 0.5 && (e.rect[3] - 20.0).abs() < 0.5 && e.fill == t.brand_fill)
            .expect("an on switch in the accent fill");
        let knob = els
            .iter()
            .find(|e| e.path.starts_with(&track.path) && e.path != track.path && (e.rect[2] - 14.0).abs() < 0.5)
            .expect("switch knob");
        assert_eq!(knob.fill, t.brand_fill_ink);
        assert!(contrast_ratio(track.fill, knob.fill) >= 4.5);
    }

    /// The largest difference per linear-light channel between a computed color and a snapshot
    /// recorded on another system. The OKLab and OKLCH paths call `cbrt`, `powf`, `atan2`, `sin`
    /// and `cos`, and each system's math library rounds their last bit in its own way: MSVC's
    /// gives up to 5e-7 more or less than glibc's (CIFIX-4, CI run 4). The smallest visible step,
    /// 1 of 255 in sRGB near black, is 1 / 255 / 12.92 = 3.0e-4 in linear light, 30 times more.
    const SNAPSHOT_COLOR_TOLERANCE: f32 = 1e-5;

    /// Asserts that 2 lists of computed colors are equal to [`SNAPSHOT_COLOR_TOLERANCE`].
    #[track_caller]
    fn assert_colors_close(actual: &[Color], expected: &[Color], what: &str) {
        let close = |a: f32, b: f32| (a - b).abs() <= SNAPSHOT_COLOR_TOLERANCE;
        assert!(
            actual.len() == expected.len()
                && actual.iter().zip(expected).all(|(a, e)| {
                    close(a.r, e.r) && close(a.g, e.g) && close(a.b, e.b) && close(a.a, e.a)
                }),
            "{what} (tolerance {SNAPSHOT_COLOR_TOLERANCE} per channel)\n  left: {actual:?}\n right: {expected:?}"
        );
    }

    #[test]
    fn cifix4_assert_colors_close_rejects_a_visible_step() {
        let snapshot = [Color { r: 0.5, g: 0.002, b: 0.9, a: 1.0 }];
        assert_colors_close(
            &[Color { r: 0.500_000_5, g: 0.002, b: 0.899_999_5, a: 1.0 }],
            &snapshot,
            "a last-bit difference of the math library",
        );
        let step = 1.0 / 255.0 / 12.92;
        let moved = [Color { r: 0.5, g: 0.002 + step, b: 0.9, a: 1.0 }];
        assert!(
            std::panic::catch_unwind(|| assert_colors_close(&moved, &snapshot, "a visible step"))
                .is_err(),
            "1 sRGB step near black must fail the snapshot comparison"
        );
    }

    #[test]
    fn t56_x124_lantern_brand_is_o_orange_and_pocket_tokens_unchanged() {
        // Snapshot Pocket-look tokens for 3 palettes against exact pre-change values (unchanged).
        let pocket_snapshots: &[(&str, [Color; 10])] = &[
            (
                "pocket-dark",
                [
                    Color { r: 0.00303527, g: 0.0033465356, b: 0.0047769533, a: 1.0 }, // desk
                    Color { r: 0.00699541, g: 0.008023192, b: 0.010960094, a: 1.0 },   // pane
                    Color { r: 0.92158204, g: 0.9386859, b: 0.9734455, a: 1.0 },       // text
                    Color { r: 1.0, g: 0.19283296, b: 0.10142934, a: 1.0 },            // brand
                    Color { r: 0.00303527, g: 0.0033465356, b: 0.0047769533, a: 1.0 }, // brand_ink
                    Color { r: 0.99649024, g: 0.17574117, b: 0.09159571, a: 1.0 },     // brand_fill
                    Color { r: 0.00699541, g: 0.008023192, b: 0.010960094, a: 1.0 },   // brand_fill_ink
                    Color { r: 0.99649024, g: 0.17574117, b: 0.09159571, a: 1.0 },     // mark_fill
                    Color { r: 0.00699541, g: 0.008023192, b: 0.010960094, a: 1.0 },   // mark_ink
                    Color { r: 0.19461781, g: 0.3813261, b: 0.74540436, a: 1.0 },      // link
                ],
            ),
            (
                "tokyo-night",
                [
                    Color { r: 0.004391442, g: 0.004391442, b: 0.00699541, a: 1.0 },   // desk
                    Color { r: 0.010329823, g: 0.010960094, b: 0.019382361, a: 1.0 },  // pane
                    Color { r: 0.5271152, g: 0.5906189, b: 0.9130987, a: 1.0 },        // text
                    Color { r: 0.21441275, g: 0.4225613, b: 1.0, a: 1.0 },             // brand
                    Color { r: 0.004391442, g: 0.004391442, b: 0.00699541, a: 1.0 },   // brand_ink
                    Color { r: 0.21690154, g: 0.39508095, b: 0.99306893, a: 1.0 },     // brand_fill
                    Color { r: 0.005791283, g: 0.008021044, b: 0.013894895, a: 1.0 },  // brand_fill_ink
                    Color { r: 0.21690154, g: 0.39508095, b: 0.99306893, a: 1.0 },     // mark_fill
                    Color { r: 0.005791283, g: 0.008021044, b: 0.013894895, a: 1.0 },  // mark_ink
                    Color { r: 0.19461781, g: 0.36130688, b: 0.9301109, a: 1.0 },      // link
                ],
            ),
            (
                "catppuccin-latte",
                [
                    Color { r: 0.67954254, g: 0.68668544, b: 0.71569365, a: 1.0 },     // desk
                    Color { r: 0.8631573, g: 0.87962234, b: 0.9130987, a: 1.0 },       // pane
                    Color { r: 0.07227186, g: 0.07818743, b: 0.1412633, a: 1.0 },      // text
                    Color { r: 0.0, g: 0.04725294, b: 0.9690739, a: 1.0 },             // brand
                    Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },                          // brand_ink
                    Color { r: 0.094350606, g: 0.36226562, b: 1.0, a: 1.0 },           // brand_fill
                    Color { r: 0.0056346655, g: 0.0080855815, b: 0.013876265, a: 1.0 }, // brand_fill_ink
                    Color { r: 0.094350606, g: 0.36226562, b: 1.0, a: 1.0 },           // mark_fill
                    Color { r: 0.0056346655, g: 0.0080855815, b: 0.013876265, a: 1.0 }, // mark_ink
                    Color { r: 0.010753125, g: 0.121929556, b: 0.8637149, a: 1.0 },    // link
                ],
            ),
        ];
        for (id, expected) in pocket_snapshots {
            let (_, pal) = palette_by_id(id).unwrap();
            let t = *build_kit(&palette_spec_from_def(pal, ThemeLook::Pocket), 14.0)
                .ext::<PocketTokens>();
            let actual = [
                t.desk,
                t.pane,
                t.text,
                t.brand,
                t.brand_ink,
                t.brand_fill,
                t.brand_fill_ink,
                t.mark_fill,
                t.mark_ink,
                t.link,
            ];
            assert_colors_close(
                &actual,
                expected,
                &format!("X-124: Pocket look tokens for `{id}` must remain unchanged"),
            );
        }

        // In Lantern look, t.brand comes from the palette's o_orange (`pal.brand`), AA-floored on pane.
        for pal in pp_state::PALETTES {
            let spec = palette_spec_from_def(pal, ThemeLook::Lantern);
            let t = *build_kit(&spec, 14.0).ext::<PocketTokens>();
            let raw_orange = color_u32(pal.brand);
            let expected = ensure_contrast(
                raw_orange,
                t.pane,
                if pal.is_light { 4.6 } else { 4.5 },
                pal.is_light,
            );
            assert_eq!(
                t.brand, expected,
                "X-124 ({} Lantern): t.brand must equal palette o_orange (AA-floored when needed)",
                pal.id
            );
            assert!(
                contrast_ratio(t.brand, t.pane) >= 4.5,
                "X-124 ({} Lantern): t.brand contrast on pane < 4.5",
                pal.id
            );
        }

        // Exact o_orange match on key Lantern palettes (including pocket-dark, gruvbox, tokyo-night, lantern).
        for id in ["pocket-dark", "gruvbox", "tokyo-night", "lantern"] {
            let (_, pal) = palette_by_id(id).unwrap();
            let t = *build_kit(&palette_spec_from_def(pal, ThemeLook::Lantern), 14.0)
                .ext::<PocketTokens>();
            assert_eq!(
                t.brand,
                color_u32(pal.brand),
                "X-124 ({id} Lantern): t.brand must equal exact o_orange"
            );
        }
    }

    #[test]
    fn t56_x123_kit_accent_pair_uses_web_accent_fill_and_meets_aa_contrast() {
        let mut under_aa = Vec::new();
        for pal in pp_state::PALETTES {
            for look in [ThemeLook::Pocket, ThemeLook::Lantern] {
                let spec = palette_spec_from_def(pal, look);
                let kit = build_kit(&spec, 14.0);
                let t = *kit.ext::<PocketTokens>();
                let at = format!("{} ({})", pal.id, look.label());

                assert_eq!(
                    kit.c.bg_accent, t.brand_fill,
                    "X-123 {at}: kit.c.bg_accent must map to --accent-fill (t.brand_fill)"
                );
                assert_eq!(
                    kit.c.submit_fg, t.brand_fill_ink,
                    "X-123 {at}: kit.c.submit_fg must map to --accent-ink (t.brand_fill_ink)"
                );
                assert_eq!(
                    kit.c.submit_icon, t.brand_fill_ink,
                    "X-123 {at}: kit.c.submit_icon must map to --accent-ink (t.brand_fill_ink)"
                );

                let cr = contrast_ratio(kit.c.bg_accent, kit.c.submit_fg);
                if cr < 4.5 {
                    under_aa.push(format!("{at}: {cr:.2}"));
                }
            }
        }
        eprintln!("t56_x123 kit accent pair under 4.5:1: {under_aa:?}");
        assert!(
            under_aa.is_empty(),
            "X-123: rune-kit bg_accent/submit_fg must meet >= 4.5:1 contrast in all 25 palettes: {under_aa:?}"
        );
    }
}

#[cfg(test)]
mod t79_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use rune::{Env, Runtime};

    use super::PocketTheme;
    use crate::app_state::DesktopState;
    use crate::worker::BackendEvent;

    /// The app's own look, a pair of colors only, a stylesheet theme with fonts of its own and
    /// ligatures on, and one with no fonts.
    const THEMES: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "typography": {"ligatures": false}, "rev": "r1", "usable": true},
      {"id": "cat", "name": "Cat", "builtIn": false, "css": [],
       "colors": {"mode": "dark", "background": "#1e1e2e", "foreground": "#cdd6f4", "accent": "#89b4fa"},
       "colorsLight": {"mode": "light", "background": "#eff1f5", "foreground": "#4c4f69", "accent": "#1e66f5"},
       "fonts": [], "typography": {"ligatures": false}, "rev": "c1", "usable": true},
      {"id": "slate", "name": "Slate", "builtIn": false, "css": ["/themes/slate/s1/theme.css"],
       "colors": {"background": "#202020", "foreground": "#e0e0e0", "accent": "#c08040"},
       "fonts": [], "typography": {"sans": "Pocket Sans", "mono": "Pocket Fira Code", "ligatures": true},
       "rev": "s1", "usable": true}
    ]"##;

    fn themed_state(palette: &str) -> DesktopState {
        let mut st = DesktopState::default();
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let list: Vec<ThemeInfo> = serde_json::from_str(THEMES).expect("the theme list parses");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        st.select_theme_id(palette);
        st
    }

    fn run(st: DesktopState, system_dark: bool) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(system_dark, 1.0),
        );
        for step in 0..3 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    /// One app poll (`AppSpec::poll`), then a frame that takes what it asked for.
    fn poll(rt: &mut Runtime<DesktopState>, now: f64) {
        rt.update(|s, tx| {
            crate::poll(s, now, tx);
        });
        rt.frame(now);
    }

    #[test]
    fn t79_x176_theme_typography_sets_kit_fonts() {
        let mut rt = run(themed_state("slate"), true);
        poll(&mut rt, 2.0);
        assert_eq!(
            rt.font_families(),
            ("Geist, Inter", "Fira Code, IBM Plex Mono"),
            "the theme's text and code fonts are the app's sans and mono families, with the \
             bundled ones behind them"
        );
        let calt_on = rt.family_features("Fira Code").to_vec();
        assert!(
            calt_on.contains(&(*b"calt", 1)) && calt_on.contains(&(*b"liga", 1)),
            "the theme's ligatures are on for its code font: {calt_on:?}"
        );

        // Colors only: the desktop's look (Pocket, no fonts of its own) gives the fonts again.
        rt.update(|s, _tx| s.use_server_theme("cat"));
        poll(&mut rt, 3.0);
        assert_eq!(rt.font_families(), rune_theme_opencode::FAMILIES);
        assert!(
            rt.family_features("Fira Code").is_empty(),
            "a code font no longer in use keeps no ligature setting"
        );
    }

    /// The colors in use for `palette` under a system scheme, and after the system changes it.
    #[inline(never)]
    fn scheme_case(palette: &str, system_dark: bool) -> (u32, u32) {
        let mut rt = run(themed_state(palette), system_dark);
        let first = PocketTheme::from_state(&rt.state).spec.bg;
        rt.set_system_dark(!system_dark);
        rt.invalidate();
        rt.frame(5.0);
        (first, PocketTheme::from_state(&rt.state).spec.bg)
    }

    #[test]
    fn t79_x178_light_system_picks_light_half() {
        const DARK: u32 = 0x1e1e2e;
        const LIGHT: u32 = 0xeff1f5;
        assert_eq!(
            scheme_case("cat", false),
            (LIGHT, DARK),
            "a pair chosen as `cat` follows the system: light, then dark"
        );
        assert_eq!(
            scheme_case("cat@dark", false),
            (DARK, DARK),
            "a half chosen by name keeps it"
        );
        assert_eq!(scheme_case("cat@light", true), (LIGHT, LIGHT));
    }
}

#[cfg(test)]
mod t31_tests {
    use std::path::{Path, PathBuf};

    use pp_state::ActiveModal;
    use rune::{Env, Runtime};

    use super::{PocketTokens, build_kit_cached_for_state};
    use crate::app_state::DesktopState;

    /// Viewports under `src/ui/` that intentionally keep plain `.scroll_bar(k)` instead of
    /// `.pocket_scroll_bar(k)`. Empty: every scrollable UI viewport uses the visible pocket bar.
    const ALLOW_LIST: &[&str] = &[];

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()))
            .map(|res| res.expect("dir entry"))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn t31_x46_no_plain_scroll_bar_left() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let ui_dir = manifest_dir.join("src/ui");
        let mut files = Vec::new();
        collect_rs_files(&ui_dir, &mut files);
        assert!(
            !files.is_empty(),
            "expected Rust sources under {}",
            ui_dir.display()
        );

        let mut hits = Vec::new();
        for path in files {
            let rel = path
                .strip_prefix(manifest_dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if ALLOW_LIST.contains(&rel.as_str()) {
                continue;
            }
            let src = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            for (idx, line) in src.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if code.contains(".scroll_bar(") {
                    hits.push(format!("{rel}:{}: {}", idx + 1, line.trim()));
                }
            }
        }

        assert!(
            hits.is_empty(),
            "X-46: found {} plain `.scroll_bar(` site(s) in src/ui/ (use `.pocket_scroll_bar(k)`):\n{}",
            hits.len(),
            hits.join("\n")
        );
    }

    #[inline(never)]
    fn shortcuts_runtime() -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.active_modal = Some(ActiveModal::Shortcuts);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..6 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    #[test]
    fn t31_x46_shortcuts_overlay_shows_scroll_thumb_at_rest() {
        let rt = shortcuts_runtime();
        let kit = build_kit_cached_for_state(&rt.state);
        let t = *kit.ext::<PocketTokens>();
        let els = rt.elements();

        let sr = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("shortcuts-scroll"))
            .expect("shortcuts-scroll viewport must be present")
            .rect;

        let thumbs = els
            .iter()
            .filter(|e| {
                !e.exiting
                    && e.rect[2] > 0.0
                    && e.rect[2] <= 8.0
                    && e.rect[3] >= 12.0
                    && e.opacity > 0.0
                    && e.layer_opacity > 0.0
                    && e.rect[0] >= sr[0] + sr[2] - 12.0
                    && e.rect[0] + e.rect[2] <= sr[0] + sr[2] + 1.0
                    && e.rect[1] >= sr[1] - 1.0
                    && e.rect[1] + e.rect[3] <= sr[1] + sr[3] + 1.0
                    && e.effective_fill.unwrap_or(e.fill) == t.hair_strong
            })
            .count();

        assert!(
            thumbs >= 1,
            "X-46: overflowing shortcuts-scroll viewport ({sr:?}) must show a visible pocket scroll bar thumb at rest"
        );
    }
}

#[cfg(test)]
mod t96_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use rune::text::{FontConfig, TextSystem};
    use rune::{Env, Family, Runtime};

    use super::family_stack;
    use crate::app_state::DesktopState;
    use crate::worker::BackendEvent;

    const THEMES: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "typography": {"ligatures": false}, "rev": "r1", "usable": true},
      {"id": "cat", "name": "Cat", "builtIn": false, "css": [],
       "colors": {"mode": "dark", "background": "#1e1e2e", "foreground": "#cdd6f4", "accent": "#89b4fa"},
       "fonts": [], "typography": {"ligatures": false}, "rev": "c1", "usable": true},
      {"id": "slate", "name": "Slate", "builtIn": false, "css": ["/themes/slate/s1/theme.css"],
       "colors": {"background": "#202020", "foreground": "#e0e0e0", "accent": "#c08040"},
       "fonts": [], "typography": {"sans": "Pocket Sans", "mono": "Pocket Fira Code", "ligatures": true},
       "rev": "s1", "usable": true}
    ]"##;

    fn themed_state(palette: &str) -> DesktopState {
        let mut st = DesktopState::default();
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let list: Vec<ThemeInfo> = serde_json::from_str(THEMES).expect("the theme list parses");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        st.select_theme_id(palette);
        st
    }

    #[inline(never)]
    fn run_runtime(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..2 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn poll(rt: &mut Runtime<DesktopState>, now: f64) {
        rt.update(|s, tx| {
            crate::poll(s, now, tx);
        });
        rt.frame(now);
    }

    #[test]
    fn t96_x217_theme_font_resolves_to_bundled_family() {
        let fonts = crate::app_fonts();
        let woff2_count = fonts
            .iter()
            .filter(|bytes| rune::text::is_woff2(bytes))
            .count();
        assert_eq!(
            woff2_count, 10,
            "X-217: app_fonts must bundle all 10 theme WOFF2 files (Geist, JetBrains Mono x2, Fira Code, Iosevka x6)"
        );
        for (idx, bytes) in fonts.iter().enumerate() {
            if rune::text::is_woff2(bytes) {
                let decoded = rune::text::decode_woff2(bytes).unwrap_or_else(|err| {
                    panic!("X-217: bundled WOFF2 font #{idx} failed to decode: {err}")
                });
                assert!(
                    !decoded.is_empty(),
                    "X-217: bundled WOFF2 font #{idx} decoded to empty SFNT"
                );
            }
        }

        let (app_sans, app_mono) = rune_theme_opencode::FAMILIES;
        let mut ts = TextSystem::with_config(
            FontConfig::new()
                .fonts(fonts)
                .families(app_sans, app_mono)
                .system_fonts(false),
        );
        assert!(
            !ts.system_fonts_allowed(),
            "test must prove bundled fonts without system font fallback"
        );

        let sans_cases = [
            ("Pocket Sans", "Geist"),
            ("Pocket Inter", "Inter"),
        ];
        for (web_name, expected) in sans_cases {
            let stack = family_stack(Some(web_name), app_sans);
            ts.set_families(&stack, app_mono);
            assert_eq!(
                ts.resolved_family(Family::Sans).as_deref(),
                Some(expected),
                "X-217: `{web_name}` (stack `{stack}`) must resolve to bundled family `{expected}`"
            );
        }

        let mono_cases = [
            ("Pocket Mono", "JetBrains Mono"),
            ("Pocket Fira Code", "Fira Code"),
            ("Pocket Iosevka", "Iosevka"),
            ("Pocket IBM Plex Mono", "IBM Plex Mono"),
        ];
        for (web_name, expected) in mono_cases {
            let stack = family_stack(Some(web_name), app_mono);
            ts.set_families(app_sans, &stack);
            assert_eq!(
                ts.resolved_family(Family::Mono).as_deref(),
                Some(expected),
                "X-217: `{web_name}` (stack `{stack}`) must resolve to bundled family `{expected}`"
            );
        }
    }

    #[test]
    fn t96_x218_ligatures_apply_to_sans_text() {
        let mut rt = run_runtime(themed_state("slate"));
        poll(&mut rt, 2.0);

        let geist = rt.family_features("Geist").to_vec();
        assert!(
            geist.contains(&(*b"calt", 1)) && geist.contains(&(*b"liga", 1)),
            "X-218: ligatures on must apply to theme sans font Geist: {geist:?}"
        );
        let inter_on = rt.family_features("Inter").to_vec();
        assert!(
            inter_on.contains(&(*b"calt", 1)) && inter_on.contains(&(*b"liga", 1)),
            "X-218: ligatures on must apply to fallback sans font Inter: {inter_on:?}"
        );

        // Switch to colors-only theme whose look (Pocket) has ligatures: false.
        rt.update(|s, _tx| s.use_server_theme("cat"));
        poll(&mut rt, 3.0);

        assert!(
            rt.family_features("Geist").is_empty(),
            "X-218: sans family no longer in use must clear its ligature setting"
        );
        let inter_off = rt.family_features("Inter").to_vec();
        assert!(
            inter_off.contains(&(*b"calt", 0))
                && inter_off.contains(&(*b"liga", 0))
                && inter_off.contains(&(*b"clig", 0))
                && inter_off.contains(&(*b"dlig", 0)),
            "X-218: ligatures off must apply to active sans font Inter: {inter_off:?}"
        );
    }

    #[test]
    fn alpha7_code_ligatures_pref_defaults_off_and_overrides_theme() {
        // 1. Offline / no server theme: default `CodeLigaturesPref::Theme` matches web `--ligatures: none`.
        let mut st = DesktopState::default();
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        assert_eq!(st.app.code_ligatures, pp_state::CodeLigaturesPref::Theme);

        let mut rt = run_runtime(st);
        poll(&mut rt, 1.0);
        let mono_default = rt.family_features("IBM Plex Mono").to_vec();
        assert!(
            mono_default.contains(&(*b"calt", 0)) && mono_default.contains(&(*b"liga", 0)),
            "default code ligatures with no server theme must match web off: {mono_default:?}"
        );

        // 2. Local `On` enables ligatures even without a custom server theme.
        rt.update(|s, _| s.app.code_ligatures = pp_state::CodeLigaturesPref::On);
        poll(&mut rt, 2.0);
        let mono_on = rt.family_features("IBM Plex Mono").to_vec();
        assert!(
            mono_on.contains(&(*b"calt", 1)) && mono_on.contains(&(*b"liga", 1)),
            "CodeLigaturesPref::On must enable calt/liga on active mono font: {mono_on:?}"
        );

        // 3. Server theme `slate` enables ligatures under `Theme`, while `Off` overrides it off.
        let mut rt_themed = run_runtime(themed_state("slate"));
        poll(&mut rt_themed, 1.0);
        let fira_theme = rt_themed.family_features("Fira Code").to_vec();
        assert!(
            fira_theme.contains(&(*b"calt", 1)) && fira_theme.contains(&(*b"liga", 1)),
            "CodeLigaturesPref::Theme must follow server theme ligatures=true: {fira_theme:?}"
        );

        rt_themed.update(|s, _| s.app.code_ligatures = pp_state::CodeLigaturesPref::Off);
        poll(&mut rt_themed, 2.0);
        let fira_off = rt_themed.family_features("Fira Code").to_vec();
        assert!(
            fira_off.contains(&(*b"calt", 0))
                && fira_off.contains(&(*b"liga", 0))
                && fira_off.contains(&(*b"clig", 0))
                && fira_off.contains(&(*b"dlig", 0)),
            "CodeLigaturesPref::Off must override server theme ligatures=true: {fira_off:?}"
        );

        rt_themed.update(|s, _| s.app.code_ligatures = pp_state::CodeLigaturesPref::Theme);
        poll(&mut rt_themed, 3.0);
        let fira_restored = rt_themed.family_features("Fira Code").to_vec();
        assert!(
            fira_restored.contains(&(*b"calt", 1)) && fira_restored.contains(&(*b"liga", 1)),
            "returning to Theme must restore server theme ligatures=true: {fira_restored:?}"
        );
    }
}
