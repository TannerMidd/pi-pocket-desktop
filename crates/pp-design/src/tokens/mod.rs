//! Semantic design tokens mirroring Pi Pocket Web Theme API 1 (`THEME_API = 1`).
//!
//! All token resolution is pure and free of `thread_local!` state: pass a [`ThemeSpec`] to
//! [`resolve_theme`] to obtain a [`ResolvedTheme`] containing a `Copy` [`DesignTokens`] bundle
//! and a configured [`rune_kit::Kit`] (with `DesignTokens` attached via [`rune_kit::Kit::with_ext`]).

pub mod color;
pub mod contract;
pub mod palette;
pub mod resolve;
pub mod scale;

use rune::Color;
use rune_kit::{Kit, KitExt};

use crate::motion::MotionPolicy;

pub use color::{
    WCAG_AA_TEXT, WCAG_AA_UI, color_u32, color_u32_alpha, composite_over, composite_over_for_blend,
    composite_over_linear, contrast_over, contrast_over_for_blend, contrast_over_linear,
    contrast_ratio, contrasting_ink, delta_e_oklab, ensure_contrast, ensure_contrast_on_all,
    mix_oklab, mix_srgb, oklch_from, parse_css_hex_color, relative_luminance, to_srgb_u8,
    to_srgb_u32,
};
pub use contract::{
    CssOverrideReport, OverrideAccess, THEME_API, TokenSupport, WEB_TOKENS, WebTokenMapping,
    classify_css_override, token_contract_table, validate_css_overrides,
};
pub use palette::{AccentHue, PaletteSpec, ThemeLook, ThemeMode};
pub use resolve::{
    ChromeThemeKey, MotionKey, ReadingThemeKey, ResolvedTheme, ThemeSpec, build_kit, resolve_theme,
    resolve_tokens, scroll_bar_style, scroll_bar_style_on, scroll_bar_thumb,
    scroll_bar_thumb_for_blend, scroll_bar_thumb_on, tooltip_look,
};
pub use scale::{Density, ElevationLevel, ElevationScale, RadiusScale, SpacingScale};

/// Semantic surface planes (`--desk` through `--sheet` + `--lip`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceTokens {
    /// Deepest tiling backdrop canvas (`--desk`).
    pub desk: Color,
    /// Places rail surface (`color-mix(in oklab, panel 36%, desk)` in Pocket, `bg_dark` in Lantern).
    pub rail: Color,
    /// Sidebar / launcher plane (`--panel`).
    pub panel: Color,
    /// Main conversation reading ground (`--bg`).
    pub pane: Color,
    /// Sunken code block & well ground (`--code-bg`).
    pub code_bg: Color,
    /// Sunken text-input plane (`--field`).
    pub field: Color,
    /// Raised card surface (`--card`).
    pub card: Color,
    /// Elevated / active card & row surface (`--card-2`).
    pub card_2: Color,
    /// Selected segment thumb / elevated control (`--raised`).
    pub raised: Color,
    /// Modal / workspace sheet plane (`--sheet`).
    pub sheet: Color,
    /// Selected list row fill (`--row-on`).
    pub row_on: Color,
    /// Pointer hover overlay tint (`--hover`).
    pub hover: Color,
    /// Active / pressed overlay tint (`--pressed`).
    pub pressed: Color,
    /// Modal / overlay backdrop scrim (`--scrim`).
    pub scrim: Color,
    /// 1px top inset specular highlight (`--lip`).
    pub lip: Color,
}

/// Semantic typography & icon ink colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InkTokens {
    /// Primary headings, titles, emphasis (`--text`, >= 4.5:1 on all content planes).
    pub text: Color,
    /// Primary prose / body copy (`--body`, >= 4.5:1 on all content planes).
    pub body: Color,
    /// Secondary descriptive text (`--muted`, >= 4.5:1 on all content planes).
    pub muted: Color,
    /// Quiet tertiary metadata (`--faint`, >= 4.5:1 on ground in Pocket/Lantern).
    pub faint: Color,
    /// Non-text icon / glyph ink (`--glyph`, >= 3.0:1 WCAG 1.4.11; never for instructional words).
    pub glyph: Color,
}

/// Semantic hairline, divider, control-boundary, and tiled window border tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderTokens {
    /// Quietest 1px divider (`--hair`).
    pub hair: Color,
    /// Stronger 1px hairline for popovers and cards (`--hair-2`).
    pub hair_2: Color,
    /// Opaque subtle structural line (`--line`).
    pub line: Color,
    /// Opaque stronger structural line (`--line-strong`).
    pub line_strong: Color,
    /// Translucent structural edge (`--edge`).
    pub edge: Color,
    /// High-contrast UI control boundary (checkbox/switch/input unchecked edge, >= 3.0:1 on pane/card).
    pub control_ui: Color,
    /// Inactive tiled window border (`--window-border`).
    pub window: Color,
    /// Inactive tiled window border on wide Pocket viewports `>= 960pt` (`6%` body alpha).
    pub window_tiled: Color,
    /// Active tiled window border (`--window-border-active`).
    pub window_active: Color,
}

/// Brand, accent, link, focus ring, rail mark, and counter badge tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccentTokens {
    /// Accent ink for text, active marks, icons (`--accent`, >= 4.5:1 on pane/card).
    pub accent: Color,
    /// Solid fill under primary buttons, badges, switches (`--accent-fill`).
    pub fill: Color,
    /// Hover state of `fill` (`--accent-fill-hover`, >= 4.5:1 vs `ink`).
    pub fill_hover: Color,
    /// Pressed state of `fill` (`>= 4.5:1` vs `ink`).
    pub fill_pressed: Color,
    /// Foreground ink on `fill`, `fill_hover`, `fill_pressed` (`--accent-ink`, >= 4.5:1).
    pub ink: Color,
    /// Soft translucent accent wash (`--accent-soft`).
    pub soft: Color,
    /// Accent border line (`--accent-line`).
    pub line: Color,
    /// Brand accent (`--brand`: `--accent` in Pocket, `--o-orange` in Lantern).
    pub brand: Color,
    /// Soft translucent brand wash.
    pub brand_soft: Color,
    /// High-contrast ink on solid `brand`.
    pub brand_ink: Color,
    /// Hyperlink color (`--link`, blue on Pocket neutral, >= 4.5:1 on pane/card).
    pub link: Color,
    /// Keyboard focus-visible outline (`--focus-ring`, >= 3.0:1 on pane/card, never removed).
    pub focus_ring: Color,
    /// Soft focus aura (`--focus-soft`).
    pub focus_soft: Color,
    /// Secondary accent for thoughts/loaders (`--spark` / `--accent-2`).
    pub spark: Color,
    /// Rail π brand mark fill (`accent_fill` in Pocket, transparent in Lantern).
    pub mark_fill: Color,
    pub mark_fill_hover: Color,
    pub mark_ink: Color,
    pub mark_weight: f32,
    /// Rail notification count badge fill & ink.
    pub count_fill: Color,
    pub count_ink: Color,
}

/// Semantic status colors (`ok`, `warn`, `err`) with soft tints, borders, and broad washes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusTokens {
    pub ok: Color,
    pub ok_soft: Color,
    pub ok_wash: Color,
    pub ok_ink: Color,

    pub warn: Color,
    pub warn_soft: Color,
    pub warn_line: Color,
    pub warn_wash: Color,
    pub warn_ink: Color,

    pub err: Color,
    pub err_soft: Color,
    pub err_line: Color,
    pub err_wash: Color,
    pub err_ink: Color,
}

/// Code syntax highlighting tokens (`--hl-*`, >= 3.0:1 on `surface.code_bg`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntaxTokens {
    pub kw: Color,
    pub str_: Color,
    pub num: Color,
    pub fn_: Color,
    pub ty: Color,
    pub op: Color,
    pub tag: Color,
}

/// Single immutable, `Copy` semantic token bundle attached to [`rune_kit::Kit`] via [`Kit::with_ext`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DesignTokens {
    pub look: ThemeLook,
    pub is_light: bool,
    pub surface: SurfaceTokens,
    pub ink: InkTokens,
    pub border: BorderTokens,
    pub accent: AccentTokens,
    pub status: StatusTokens,
    pub syntax: SyntaxTokens,
    pub radius: RadiusScale,
    pub space: SpacingScale,
    pub elevation: ElevationScale,
    pub motion: MotionPolicy,
}

impl DesignTokens {
    /// Returns a guaranteed WCAG AA (`>= 4.5:1`) foreground ink for any filled `surface`.
    #[inline]
    pub fn ink_on(&self, surface: Color) -> Color {
        let dark_cand = if self.is_light {
            self.ink.text
        } else {
            self.surface.desk
        };
        let light_cand = if self.is_light {
            Color::WHITE
        } else {
            self.ink.text
        };
        contrasting_ink(surface, dark_cand, light_cand)
    }
}

impl KitExt for DesignTokens {
    fn derive(kit: &Kit) -> Self {
        let spec = if kit.dark {
            ThemeSpec::pocket_dark()
        } else {
            ThemeSpec::pocket_light()
        };
        resolve_tokens(&spec)
    }
}
