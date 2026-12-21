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

/// Whether a recognized Theme API 1 token is directly writable via native theme overrides or
/// read-only/derived/web-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverrideAccess {
    /// Directly writable through [`super::PaletteSpec::apply_css_tokens`] (`--o-*` palette vars).
    WritablePalette,
    /// Directly writable through [`crate::typography::FontConfig::resolve`] (`--sans`, `--mono`, `--ligatures`).
    WritableTypography,
    /// Recognized Theme API 1 token computed from palette/look/density/motion/layout (not directly
    /// writable by `PaletteSpec::apply_css_tokens`).
    ReadOnlyDerived,
    /// Recognized Theme API 1 token with no native CSS equivalent (`--wallpaper`).
    WebOnly,
}

impl OverrideAccess {
    #[inline]
    pub const fn is_writable(self) -> bool {
        matches!(self, Self::WritablePalette | Self::WritableTypography)
    }
}

/// Mapping record for one canonical Theme API 1 CSS variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebTokenMapping {
    pub css_var: &'static str,
    pub support: TokenSupport,
    pub access: OverrideAccess,
    pub native_path: &'static str,
}

impl WebTokenMapping {
    #[inline]
    pub const fn is_writable(&self) -> bool {
        self.access.is_writable()
    }
}

/// Structured result of validating custom CSS override variable names against Theme API 1.
///
/// Clearly separates writable overrides (`writable_palette`, `writable_typography`) from
/// recognized-but-non-writable tokens (`read_only_recognized`, `web_only`) and genuinely
/// unrecognized CSS custom properties (`unknown`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CssOverrideReport<'a> {
    /// `--o-*` palette tokens directly applied by [`super::PaletteSpec::apply_css_tokens`].
    pub writable_palette: Vec<&'a str>,
    /// Typography tokens applied via [`crate::typography::FontConfig::resolve`] (`--sans`, `--mono`, `--ligatures`).
    pub writable_typography: Vec<&'a str>,
    /// Recognized Theme API 1 tokens that are derived/read-only and NOT directly writable as palette overrides.
    pub read_only_recognized: Vec<&'a str>,
    /// Recognized Theme API 1 web-only tokens (e.g. `--wallpaper`).
    pub web_only: Vec<&'a str>,
    /// Unrecognized CSS custom properties outside Theme API 1.
    pub unknown: Vec<&'a str>,
}

impl<'a> CssOverrideReport<'a> {
    /// All tokens that are directly writable via either palette or typography resolvers.
    pub fn writable(&self) -> Vec<&'a str> {
        self.writable_palette
            .iter()
            .chain(self.writable_typography.iter())
            .copied()
            .collect()
    }

    /// All recognized Theme API 1 tokens that are NOT directly writable (read-only derived + web-only).
    pub fn non_writable_recognized(&self) -> Vec<&'a str> {
        self.read_only_recognized
            .iter()
            .chain(self.web_only.iter())
            .copied()
            .collect()
    }
}

const fn pal(css_var: &'static str, native_path: &'static str) -> WebTokenMapping {
    WebTokenMapping {
        css_var,
        support: TokenSupport::Native,
        access: OverrideAccess::WritablePalette,
        native_path,
    }
}

const fn typo(css_var: &'static str, native_path: &'static str) -> WebTokenMapping {
    WebTokenMapping {
        css_var,
        support: TokenSupport::Derived,
        access: OverrideAccess::WritableTypography,
        native_path,
    }
}

const fn ro_native(css_var: &'static str, native_path: &'static str) -> WebTokenMapping {
    WebTokenMapping {
        css_var,
        support: TokenSupport::Native,
        access: OverrideAccess::ReadOnlyDerived,
        native_path,
    }
}

const fn ro_derived(css_var: &'static str, native_path: &'static str) -> WebTokenMapping {
    WebTokenMapping {
        css_var,
        support: TokenSupport::Derived,
        access: OverrideAccess::ReadOnlyDerived,
        native_path,
    }
}

const fn web_only(css_var: &'static str, native_path: &'static str) -> WebTokenMapping {
    WebTokenMapping {
        css_var,
        support: TokenSupport::WebOnly,
        access: OverrideAccess::WebOnly,
        native_path,
    }
}

/// All 108 canonical Theme API 1 CSS tokens from `web/theme-surface.js` (0.36.7 / 0.36.10).
pub const WEB_TOKENS: &[WebTokenMapping] = &[
    // Palette (--o-*) — directly writable via PaletteSpec::apply_css_tokens
    pal("--o-bg", "PaletteSpec.bg"),
    pal("--o-bg-dark", "PaletteSpec.bg_dark"),
    pal("--o-bg-darker", "PaletteSpec.bg_darker"),
    pal("--o-bg-light", "PaletteSpec.bg_light"),
    pal("--o-fg", "PaletteSpec.fg"),
    pal("--o-fg-dim", "PaletteSpec.fg_dim"),
    pal("--o-fg-light", "PaletteSpec.fg_light"),
    pal("--o-fg-bright", "PaletteSpec.fg_bright"),
    pal("--o-accent", "PaletteSpec.accent"),
    pal("--o-selection", "PaletteSpec.selection"),
    pal("--o-red", "PaletteSpec.red"),
    pal("--o-yellow", "PaletteSpec.yellow"),
    pal("--o-orange", "PaletteSpec.brand"),
    pal("--o-green", "PaletteSpec.green"),
    pal("--o-cyan", "PaletteSpec.cyan"),
    pal("--o-blue", "PaletteSpec.blue"),
    pal("--o-magenta", "PaletteSpec.magenta"),
    // Surfaces (derived/read-only semantic tokens)
    ro_native("--desk", "surface.desk"),
    ro_native("--bg", "surface.pane"),
    ro_native("--panel", "surface.panel"),
    ro_native("--card", "surface.card"),
    ro_native("--card-2", "surface.card_2"),
    ro_native("--raised", "surface.raised"),
    ro_native("--hover", "surface.hover"),
    ro_native("--pressed", "surface.pressed"),
    ro_native("--scrim", "surface.scrim"),
    ro_native("--code-bg", "surface.code_bg"),
    // Lines
    ro_native("--line", "border.line"),
    ro_native("--line-strong", "border.line_strong"),
    ro_native("--edge", "border.edge"),
    ro_native("--hair", "border.hair"),
    ro_native("--hair-2", "border.hair_2"),
    // Text
    ro_native("--text", "ink.text"),
    ro_native("--body", "ink.body"),
    ro_native("--muted", "ink.muted"),
    ro_native("--faint", "ink.faint"),
    // Accent and status
    ro_native("--accent", "accent.accent"),
    ro_native("--accent-ink", "accent.ink"),
    ro_native("--accent-fill", "accent.fill"),
    ro_native("--accent-soft", "accent.soft"),
    ro_native("--accent-line", "accent.line"),
    ro_native("--accent-2", "accent.spark"),
    ro_native("--focus-ring", "accent.focus_ring"),
    ro_native("--spark", "accent.spark"),
    ro_native("--brand", "accent.brand"),
    ro_native("--ok", "status.ok"),
    ro_native("--ok-soft", "status.ok_soft"),
    ro_native("--warn", "status.warn"),
    ro_native("--warn-soft", "status.warn_soft"),
    ro_native("--warn-line", "status.warn_line"),
    ro_native("--err", "status.err"),
    ro_native("--err-soft", "status.err_soft"),
    ro_native("--err-line", "status.err_line"),
    // Syntax
    ro_native("--hl-kw", "syntax.kw"),
    ro_native("--hl-str", "syntax.str_"),
    ro_native("--hl-num", "syntax.num"),
    ro_native("--hl-fn", "syntax.fn_"),
    ro_native("--hl-type", "syntax.ty"),
    ro_native("--hl-op", "syntax.op"),
    ro_native("--hl-tag", "syntax.tag"),
    // Typography — writable via FontConfig::resolve
    typo("--sans", "typography.FontConfig.sans"),
    typo("--mono", "typography.FontConfig.mono"),
    typo("--ligatures", "typography.FontConfig.ligatures"),
    // Corners
    ro_native("--r-mark", "radius.mark"),
    ro_native("--r-tag", "radius.tag"),
    ro_native("--r-seg", "radius.seg"),
    ro_native("--r-row", "radius.row"),
    ro_native("--r-control", "radius.control"),
    ro_native("--r-card", "radius.card"),
    ro_native("--r-window", "radius.window"),
    ro_native("--r-sheet", "radius.sheet"),
    ro_native("--r-float", "radius.float"),
    ro_native("--r-pill", "radius.pill"),
    ro_native("--radius", "radius.control"),
    // Space and layout
    ro_native("--gap-out", "space.gap_out"),
    ro_native("--gap-in", "space.gap_in"),
    ro_native("--border", "space.border"),
    ro_native("--space-x", "space.x"),
    ro_native("--space-y", "space.y"),
    ro_native("--leading", "space.leading"),
    ro_derived("--transcript-width", "layout.ColumnMetrics.transcript"),
    ro_derived("--composer-width", "layout.ColumnMetrics.composer"),
    ro_derived("--transcript-gutter", "layout.ColumnMetrics.gutter"),
    ro_native("--timeline-x", "space.timeline_x"),
    ro_native("--step-mark-size", "space.step_mark_size"),
    ro_native("--step-gap", "space.step_gap"),
    web_only("--wallpaper", "desktop wallpaper texture"),
    // Windows
    ro_native("--window-border", "border.window"),
    ro_native("--window-border-active", "border.window_active"),
    ro_native("--window-ring", "elevation.window_ring_color"),
    // Shadows
    ro_native("--sh", "elevation.shadow_color"),
    ro_native("--shadow", "elevation.lift"),
    ro_native("--pop", "elevation.pop"),
    // Motion
    ro_derived("--ease-out", "motion.EASE_OUT"),
    ro_derived("--ease-in-out", "motion.EASE_IN_OUT"),
    ro_derived("--ease-almost", "motion.EASE_ALMOST"),
    ro_derived("--t-in", "motion.T_IN"),
    ro_derived("--t-out", "motion.T_OUT"),
    ro_derived("--t-fade", "motion.T_FADE"),
    ro_derived("--t-border", "motion.T_BORDER"),
    ro_derived("--t-hover", "motion.T_HOVER"),
    ro_derived("--ease-spring", "motion.FLUID_SPRING"),
    ro_derived("--ease-glide", "motion.EASE_GLIDE"),
    ro_derived("--ease-exit", "motion.EASE_EXIT"),
    ro_derived("--t-spring", "motion.T_SPRING"),
    ro_derived("--t-glide", "motion.T_GLIDE"),
    ro_derived("--t-exit", "motion.T_EXIT"),
    ro_derived("--stagger", "motion.STAGGER"),
];

/// Returns the complete Theme API 1 token contract slice.
#[inline]
pub const fn token_contract_table() -> &'static [WebTokenMapping] {
    WEB_TOKENS
}

/// Looks up one Theme API 1 CSS variable by exact name, returning its support & override access.
#[inline]
pub fn classify_css_override(key: &str) -> Option<&'static WebTokenMapping> {
    WEB_TOKENS.iter().find(|m| m.css_var == key)
}

/// Validates a set of custom CSS token names against the Theme API 1 contract, distinguishing
/// writable palette/typography overrides from recognized-but-read-only tokens, web-only tokens,
/// and genuinely unknown variable names.
pub fn validate_css_overrides<'a, I>(keys: I) -> CssOverrideReport<'a>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut report = CssOverrideReport::default();
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key) {
            continue;
        }
        match classify_css_override(key) {
            Some(m) => match m.access {
                OverrideAccess::WritablePalette => report.writable_palette.push(key),
                OverrideAccess::WritableTypography => report.writable_typography.push(key),
                OverrideAccess::ReadOnlyDerived => report.read_only_recognized.push(key),
                OverrideAccess::WebOnly => report.web_only.push(key),
            },
            None => report.unknown.push(key),
        }
    }
    report
}
