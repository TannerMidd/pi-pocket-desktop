#![allow(dead_code)]

use pp_state::{Palette, PaletteDef, ThemeLook, palette_at, palette_by_id};
use rune::{Color, Cx, El, HelpLook, TextStyle};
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
}

impl Default for PocketPaletteSpec {
    fn default() -> Self {
        Self::pocket_dark()
    }
}

impl PocketPaletteSpec {
    /// Pi Pocket's default dark palette (`pocket-neutral`).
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
        }
    }

    /// Pi Pocket's default light palette (`pocket-light`).
    pub const fn pocket_light() -> Self {
        Self {
            bg: 0xf5f7fa,
            bg_dark: 0xeceff4,
            bg_darker: 0xe3e7ef,
            bg_light: 0xffffff,
            fg: 0x1b2029,
            fg_dim: 0x555e70,
            fg_bright: 0x10141c,
            accent: 0x2e5fa3,
            brand: 0xc44329,
            selection: 0xd9e4f5,
            red: 0xc03244,
            yellow: 0x966310,
            green: 0x1f7646,
            cyan: 0x187373,
            blue: 0x2e5fa3,
            magenta: 0x7244b8,
            is_light: true,
            is_lantern: false,
        }
    }

    /// Pi Pocket's warm dark Lantern theme (`lantern`).
    pub const fn lantern() -> Self {
        Self {
            bg: 0x211e1b,
            bg_dark: 0x1b1815,
            bg_darker: 0x141210,
            bg_light: 0x2c2824,
            fg: 0xddd3c4,
            fg_dim: 0x968a7b,
            fg_bright: 0xefe7da,
            accent: 0xd0a463,
            brand: 0xd0a463,
            selection: 0x3b3329,
            red: 0xd46a6a,
            yellow: 0xd0a463,
            green: 0x84a97c,
            cyan: 0x73a9a4,
            blue: 0x7e9cc4,
            magenta: 0xb28ab8,
            is_light: false,
            is_lantern: true,
        }
    }
}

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

    // Brand & interactive
    pub brand: Color,
    pub brand_soft: Color,
    pub brand_ink: Color,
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
}

impl PocketTokens {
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
            r_pill: 999.0,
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
        is_lantern: look == ThemeLook::Lantern || p.id == "lantern",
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
        is_lantern: look == ThemeLook::Lantern || p.id == "lantern",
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
    /// Resolves the active theme from [`DesktopState`].
    ///
    /// When `state.theme_id == "desktop"` (and no hover preview is active):
    /// - Uses `state.app.desktop_theme` via [`Palette::from_desktop_theme`] when available.
    /// - Falls back cleanly to `tokyo-night` if `desktop_theme` has not loaded yet.
    pub fn from_state(state: &DesktopState) -> Self {
        if let Some(preview_idx) = state.app.preview_palette_index {
            let p = palette_at(preview_idx);
            return Self {
                spec: palette_spec_from_def(p, state.app.look),
                stamp: p.id.to_string(),
                name: p.name.to_string(),
                is_desktop: false,
            };
        }

        if state.theme_id == "desktop" {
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
            return Self {
                spec: palette_spec_from_def(fallback, state.app.look),
                stamp: "desktop-fallback:tokyo-night".to_string(),
                name: fallback.name.to_string(),
                is_desktop: true,
            };
        }

        let p = state.app.active_palette();
        Self {
            spec: palette_spec_from_def(p, state.app.look),
            stamp: p.id.to_string(),
            name: p.name.to_string(),
            is_desktop: false,
        }
    }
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

/// Resolves [`PocketTheme::from_state`] and returns a cached [`Kit`] keyed by `(spec, stamp, font_size)`.
pub fn build_kit_cached_for_state(state: &DesktopState) -> Kit {
    let theme = PocketTheme::from_state(state);
    build_kit_cached_stamped(&theme.spec, &theme.stamp, state.app.font_size)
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
    let brand = color_u32(spec.brand);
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
    let brand = if is_light {
        ensure_contrast(brand, pane, 4.6, true)
    } else {
        ensure_contrast(brand, pane, 4.5, false)
    };
    let ok = ensure_contrast(green, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let ok_soft = blend(ok.alpha(if is_light { 0.12 } else { 0.14 }));
    let warn = ensure_contrast(yellow, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let warn_soft = blend(warn.alpha(0.12));
    let err = ensure_contrast(red, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let err_soft = blend(err.alpha(if is_light { 0.12 } else { 0.14 }));
    let info_fg = ensure_contrast(cyan, pane, if is_light { 4.8 } else { 4.5 }, is_light);
    let spark = ensure_contrast(magenta, pane, if is_light { 4.6 } else { 4.5 }, is_light);

    let link = ensure_contrast(accent, pane, if is_light { 4.6 } else { 4.5 }, is_light);
    let accent_fill = if is_light { link } else { accent };
    let brand_soft = blend(brand.alpha(if is_light { 0.13 } else { 0.14 }));
    let brand_ink = if is_light {
        contrasting_ink(brand, text, Color::WHITE)
    } else {
        contrasting_ink(brand, bg_darker, text)
    };
    let focus_ring = link;

    let window_border = hair;
    let window_border_active = if is_lantern {
        mix(hair_strong, brand, if is_light { 0.32 } else { 0.34 })
    } else {
        blend(focus_ring.alpha(if is_light { 0.45 } else { 0.50 }))
    };

    let r_window = 10.0;
    let r_card = 8.0;
    let r_control = if is_lantern { 8.0 } else { 7.0 };
    let r_row = 6.0;
    let r_pill = 999.0;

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
        r_window,
        r_card,
        r_control,
        r_row,
        r_pill,
    };

    let seed = PaletteSeed { bg, fg: body, accent: accent_fill };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Custom(focus_ring));
    k.dark = !is_light;
    k.glyph = rune_theme_opencode::GLYPHS;
    k.popover_escape = true;

    let layer_03 = mix(bg, body, if is_light { 0.11 } else { 0.12 });
    let layer_04 = selection;
    let hover = blend(body.alpha(if is_light { 0.06 } else { 0.07 }));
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
    k.c.bg_accent = accent_fill;
    k.c.submit_fg = brand_ink;
    k.c.submit_icon = brand_ink;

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

    k.radius = Radius {
        xs: 3.0,
        sm: 5.0,
        md: r_control,
        lg: r_card,
        xl: r_window,
    };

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
        assert_eq!(ext.brand, color_u32(spec.brand));
        assert_eq!(ext.r_window, 10.0);
        assert_eq!(ext.r_card, 8.0);
        assert_eq!(ext.r_control, 7.0);
        assert_eq!(ext.r_row, 6.0);
        assert_eq!(ext.r_pill, 999.0);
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
        assert_eq!(lantern_tok.r_control, 8.0);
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
                assert!(
                    relative_luminance(t.card) > relative_luminance(t.pane),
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
}
