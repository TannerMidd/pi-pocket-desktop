//! Pi Pocket Web Theme API 1 (`web/theme-surface.js`) contract table and CSS override validation.

use std::collections::BTreeSet;

/// Canonical Theme API version matching `web/theme-surface.js` (`export const THEME_API = 1`).
pub const THEME_API: u32 = 1;

/// How a web Theme API 1 CSS variable maps onto `pp-design`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenSupport {
    /// Directly represented and derived in [`super::DesignTokens`] / [`super::PaletteSpec`].
    Native,
    /// Derived on demand from typography, layout, or motion helpers in `pp-design`.
    Derived,
    /// Web/DOM-only token with an explicit native exception (e.g. CSS background wallpaper URL).
    WebOnly,
}

/// Mapping record for one canonical Theme API 1 CSS variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebTokenMapping {
    pub css_var: &'static str,
    pub support: TokenSupport,
    pub native_path: &'static str,
}

/// All 108 canonical Theme API 1 CSS tokens from `web/theme-surface.js` (0.36.7 / 0.36.10).
pub const WEB_TOKENS: &[WebTokenMapping] = &[
    // Palette (--o-*)
    WebTokenMapping {
        css_var: "--o-bg",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.bg",
    },
    WebTokenMapping {
        css_var: "--o-bg-dark",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.bg_dark",
    },
    WebTokenMapping {
        css_var: "--o-bg-darker",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.bg_darker",
    },
    WebTokenMapping {
        css_var: "--o-bg-light",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.bg_light",
    },
    WebTokenMapping {
        css_var: "--o-fg",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.fg",
    },
    WebTokenMapping {
        css_var: "--o-fg-dim",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.fg_dim",
    },
    WebTokenMapping {
        css_var: "--o-fg-light",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.fg_light",
    },
    WebTokenMapping {
        css_var: "--o-fg-bright",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.fg_bright",
    },
    WebTokenMapping {
        css_var: "--o-accent",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.accent",
    },
    WebTokenMapping {
        css_var: "--o-selection",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.selection",
    },
    WebTokenMapping {
        css_var: "--o-red",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.red",
    },
    WebTokenMapping {
        css_var: "--o-yellow",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.yellow",
    },
    WebTokenMapping {
        css_var: "--o-orange",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.brand",
    },
    WebTokenMapping {
        css_var: "--o-green",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.green",
    },
    WebTokenMapping {
        css_var: "--o-cyan",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.cyan",
    },
    WebTokenMapping {
        css_var: "--o-blue",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.blue",
    },
    WebTokenMapping {
        css_var: "--o-magenta",
        support: TokenSupport::Native,
        native_path: "PaletteSpec.magenta",
    },
    // Surfaces
    WebTokenMapping {
        css_var: "--desk",
        support: TokenSupport::Native,
        native_path: "surface.desk",
    },
    WebTokenMapping {
        css_var: "--bg",
        support: TokenSupport::Native,
        native_path: "surface.pane",
    },
    WebTokenMapping {
        css_var: "--panel",
        support: TokenSupport::Native,
        native_path: "surface.panel",
    },
    WebTokenMapping {
        css_var: "--card",
        support: TokenSupport::Native,
        native_path: "surface.card",
    },
    WebTokenMapping {
        css_var: "--card-2",
        support: TokenSupport::Native,
        native_path: "surface.card_2",
    },
    WebTokenMapping {
        css_var: "--raised",
        support: TokenSupport::Native,
        native_path: "surface.raised",
    },
    WebTokenMapping {
        css_var: "--hover",
        support: TokenSupport::Native,
        native_path: "surface.hover",
    },
    WebTokenMapping {
        css_var: "--pressed",
        support: TokenSupport::Native,
        native_path: "surface.pressed",
    },
    WebTokenMapping {
        css_var: "--scrim",
        support: TokenSupport::Native,
        native_path: "surface.scrim",
    },
    WebTokenMapping {
        css_var: "--code-bg",
        support: TokenSupport::Native,
        native_path: "surface.code_bg",
    },
    // Lines
    WebTokenMapping {
        css_var: "--line",
        support: TokenSupport::Native,
        native_path: "border.line",
    },
    WebTokenMapping {
        css_var: "--line-strong",
        support: TokenSupport::Native,
        native_path: "border.line_strong",
    },
    WebTokenMapping {
        css_var: "--edge",
        support: TokenSupport::Native,
        native_path: "border.edge",
    },
    WebTokenMapping {
        css_var: "--hair",
        support: TokenSupport::Native,
        native_path: "border.hair",
    },
    WebTokenMapping {
        css_var: "--hair-2",
        support: TokenSupport::Native,
        native_path: "border.hair_2",
    },
    // Text
    WebTokenMapping {
        css_var: "--text",
        support: TokenSupport::Native,
        native_path: "ink.text",
    },
    WebTokenMapping {
        css_var: "--body",
        support: TokenSupport::Native,
        native_path: "ink.body",
    },
    WebTokenMapping {
        css_var: "--muted",
        support: TokenSupport::Native,
        native_path: "ink.muted",
    },
    WebTokenMapping {
        css_var: "--faint",
        support: TokenSupport::Native,
        native_path: "ink.faint",
    },
    // Accent and status
    WebTokenMapping {
        css_var: "--accent",
        support: TokenSupport::Native,
        native_path: "accent.accent",
    },
    WebTokenMapping {
        css_var: "--accent-ink",
        support: TokenSupport::Native,
        native_path: "accent.ink",
    },
    WebTokenMapping {
        css_var: "--accent-fill",
        support: TokenSupport::Native,
        native_path: "accent.fill",
    },
    WebTokenMapping {
        css_var: "--accent-soft",
        support: TokenSupport::Native,
        native_path: "accent.soft",
    },
    WebTokenMapping {
        css_var: "--accent-line",
        support: TokenSupport::Native,
        native_path: "accent.line",
    },
    WebTokenMapping {
        css_var: "--accent-2",
        support: TokenSupport::Native,
        native_path: "accent.spark",
    },
    WebTokenMapping {
        css_var: "--focus-ring",
        support: TokenSupport::Native,
        native_path: "accent.focus_ring",
    },
    WebTokenMapping {
        css_var: "--spark",
        support: TokenSupport::Native,
        native_path: "accent.spark",
    },
    WebTokenMapping {
        css_var: "--brand",
        support: TokenSupport::Native,
        native_path: "accent.brand",
    },
    WebTokenMapping {
        css_var: "--ok",
        support: TokenSupport::Native,
        native_path: "status.ok",
    },
    WebTokenMapping {
        css_var: "--ok-soft",
        support: TokenSupport::Native,
        native_path: "status.ok_soft",
    },
    WebTokenMapping {
        css_var: "--warn",
        support: TokenSupport::Native,
        native_path: "status.warn",
    },
    WebTokenMapping {
        css_var: "--warn-soft",
        support: TokenSupport::Native,
        native_path: "status.warn_soft",
    },
    WebTokenMapping {
        css_var: "--warn-line",
        support: TokenSupport::Native,
        native_path: "status.warn_line",
    },
    WebTokenMapping {
        css_var: "--err",
        support: TokenSupport::Native,
        native_path: "status.err",
    },
    WebTokenMapping {
        css_var: "--err-soft",
        support: TokenSupport::Native,
        native_path: "status.err_soft",
    },
    WebTokenMapping {
        css_var: "--err-line",
        support: TokenSupport::Native,
        native_path: "status.err_line",
    },
    // Syntax
    WebTokenMapping {
        css_var: "--hl-kw",
        support: TokenSupport::Native,
        native_path: "syntax.kw",
    },
    WebTokenMapping {
        css_var: "--hl-str",
        support: TokenSupport::Native,
        native_path: "syntax.str_",
    },
    WebTokenMapping {
        css_var: "--hl-num",
        support: TokenSupport::Native,
        native_path: "syntax.num",
    },
    WebTokenMapping {
        css_var: "--hl-fn",
        support: TokenSupport::Native,
        native_path: "syntax.fn_",
    },
    WebTokenMapping {
        css_var: "--hl-type",
        support: TokenSupport::Native,
        native_path: "syntax.ty",
    },
    WebTokenMapping {
        css_var: "--hl-op",
        support: TokenSupport::Native,
        native_path: "syntax.op",
    },
    WebTokenMapping {
        css_var: "--hl-tag",
        support: TokenSupport::Native,
        native_path: "syntax.tag",
    },
    // Typography
    WebTokenMapping {
        css_var: "--sans",
        support: TokenSupport::Derived,
        native_path: "typography.FontConfig.sans",
    },
    WebTokenMapping {
        css_var: "--mono",
        support: TokenSupport::Derived,
        native_path: "typography.FontConfig.mono",
    },
    WebTokenMapping {
        css_var: "--ligatures",
        support: TokenSupport::Derived,
        native_path: "typography.FontConfig.ligatures",
    },
    // Corners
    WebTokenMapping {
        css_var: "--r-mark",
        support: TokenSupport::Native,
        native_path: "radius.mark",
    },
    WebTokenMapping {
        css_var: "--r-tag",
        support: TokenSupport::Native,
        native_path: "radius.tag",
    },
    WebTokenMapping {
        css_var: "--r-seg",
        support: TokenSupport::Native,
        native_path: "radius.seg",
    },
    WebTokenMapping {
        css_var: "--r-row",
        support: TokenSupport::Native,
        native_path: "radius.row",
    },
    WebTokenMapping {
        css_var: "--r-control",
        support: TokenSupport::Native,
        native_path: "radius.control",
    },
    WebTokenMapping {
        css_var: "--r-card",
        support: TokenSupport::Native,
        native_path: "radius.card",
    },
    WebTokenMapping {
        css_var: "--r-window",
        support: TokenSupport::Native,
        native_path: "radius.window",
    },
    WebTokenMapping {
        css_var: "--r-sheet",
        support: TokenSupport::Native,
        native_path: "radius.sheet",
    },
    WebTokenMapping {
        css_var: "--r-float",
        support: TokenSupport::Native,
        native_path: "radius.float",
    },
    WebTokenMapping {
        css_var: "--r-pill",
        support: TokenSupport::Native,
        native_path: "radius.pill",
    },
    WebTokenMapping {
        css_var: "--radius",
        support: TokenSupport::Native,
        native_path: "radius.control",
    },
    // Space and layout
    WebTokenMapping {
        css_var: "--gap-out",
        support: TokenSupport::Native,
        native_path: "space.gap_out",
    },
    WebTokenMapping {
        css_var: "--gap-in",
        support: TokenSupport::Native,
        native_path: "space.gap_in",
    },
    WebTokenMapping {
        css_var: "--border",
        support: TokenSupport::Native,
        native_path: "space.border",
    },
    WebTokenMapping {
        css_var: "--space-x",
        support: TokenSupport::Native,
        native_path: "space.x",
    },
    WebTokenMapping {
        css_var: "--space-y",
        support: TokenSupport::Native,
        native_path: "space.y",
    },
    WebTokenMapping {
        css_var: "--leading",
        support: TokenSupport::Native,
        native_path: "space.leading",
    },
    WebTokenMapping {
        css_var: "--transcript-width",
        support: TokenSupport::Derived,
        native_path: "layout.ColumnMetrics.transcript",
    },
    WebTokenMapping {
        css_var: "--composer-width",
        support: TokenSupport::Derived,
        native_path: "layout.ColumnMetrics.composer",
    },
    WebTokenMapping {
        css_var: "--transcript-gutter",
        support: TokenSupport::Derived,
        native_path: "layout.ColumnMetrics.gutter",
    },
    WebTokenMapping {
        css_var: "--timeline-x",
        support: TokenSupport::Native,
        native_path: "space.timeline_x",
    },
    WebTokenMapping {
        css_var: "--step-mark-size",
        support: TokenSupport::Native,
        native_path: "space.step_mark_size",
    },
    WebTokenMapping {
        css_var: "--step-gap",
        support: TokenSupport::Native,
        native_path: "space.step_gap",
    },
    WebTokenMapping {
        css_var: "--wallpaper",
        support: TokenSupport::WebOnly,
        native_path: "desktop wallpaper texture",
    },
    // Windows
    WebTokenMapping {
        css_var: "--window-border",
        support: TokenSupport::Native,
        native_path: "border.window",
    },
    WebTokenMapping {
        css_var: "--window-border-active",
        support: TokenSupport::Native,
        native_path: "border.window_active",
    },
    WebTokenMapping {
        css_var: "--window-ring",
        support: TokenSupport::Native,
        native_path: "elevation.window_ring_color",
    },
    // Shadows
    WebTokenMapping {
        css_var: "--sh",
        support: TokenSupport::Native,
        native_path: "elevation.shadow_color",
    },
    WebTokenMapping {
        css_var: "--shadow",
        support: TokenSupport::Native,
        native_path: "elevation.lift",
    },
    WebTokenMapping {
        css_var: "--pop",
        support: TokenSupport::Native,
        native_path: "elevation.pop",
    },
    // Motion
    WebTokenMapping {
        css_var: "--ease-out",
        support: TokenSupport::Derived,
        native_path: "motion.EASE_OUT",
    },
    WebTokenMapping {
        css_var: "--ease-in-out",
        support: TokenSupport::Derived,
        native_path: "motion.EASE_IN_OUT",
    },
    WebTokenMapping {
        css_var: "--ease-almost",
        support: TokenSupport::Derived,
        native_path: "motion.EASE_ALMOST",
    },
    WebTokenMapping {
        css_var: "--t-in",
        support: TokenSupport::Derived,
        native_path: "motion.T_IN",
    },
    WebTokenMapping {
        css_var: "--t-out",
        support: TokenSupport::Derived,
        native_path: "motion.T_OUT",
    },
    WebTokenMapping {
        css_var: "--t-fade",
        support: TokenSupport::Derived,
        native_path: "motion.T_FADE",
    },
    WebTokenMapping {
        css_var: "--t-border",
        support: TokenSupport::Derived,
        native_path: "motion.T_BORDER",
    },
    WebTokenMapping {
        css_var: "--t-hover",
        support: TokenSupport::Derived,
        native_path: "motion.T_HOVER",
    },
    WebTokenMapping {
        css_var: "--ease-spring",
        support: TokenSupport::Derived,
        native_path: "motion.FLUID_SPRING",
    },
    WebTokenMapping {
        css_var: "--ease-glide",
        support: TokenSupport::Derived,
        native_path: "motion.EASE_GLIDE",
    },
    WebTokenMapping {
        css_var: "--ease-exit",
        support: TokenSupport::Derived,
        native_path: "motion.EASE_EXIT",
    },
    WebTokenMapping {
        css_var: "--t-spring",
        support: TokenSupport::Derived,
        native_path: "motion.T_SPRING",
    },
    WebTokenMapping {
        css_var: "--t-glide",
        support: TokenSupport::Derived,
        native_path: "motion.T_GLIDE",
    },
    WebTokenMapping {
        css_var: "--t-exit",
        support: TokenSupport::Derived,
        native_path: "motion.T_EXIT",
    },
    WebTokenMapping {
        css_var: "--stagger",
        support: TokenSupport::Derived,
        native_path: "motion.STAGGER",
    },
];

/// Returns the complete Theme API 1 token contract slice.
#[inline]
pub const fn token_contract_table() -> &'static [WebTokenMapping] {
    WEB_TOKENS
}

/// Validates a set of custom CSS token names against the Theme API 1 contract, partitioning them
/// into `(supported, web_only, unknown)` so Appearance UI can surface unsupported rules clearly.
pub fn validate_css_overrides<'a, I>(keys: I) -> (Vec<&'a str>, Vec<&'a str>, Vec<&'a str>)
where
    I: IntoIterator<Item = &'a str>,
{
    let mut supported = Vec::new();
    let mut web_only = Vec::new();
    let mut unknown = Vec::new();
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key) {
            continue;
        }
        match WEB_TOKENS.iter().find(|m| m.css_var == key) {
            Some(m) if m.support == TokenSupport::WebOnly => web_only.push(key),
            Some(_) => supported.push(key),
            None => unknown.push(key),
        }
    }
    (supported, web_only, unknown)
}
