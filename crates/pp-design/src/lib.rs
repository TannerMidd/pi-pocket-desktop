//! `pp-design` — Lean, state-free native Rust design-system foundation for Pi Pocket Desktop.
//!
//! Compile-time isolated from `DesktopState`, `pp-protocol`, and `tokio`, with zero
//! `thread_local!` globals. Provides:
//! - Semantic tokens, OKLab/OKLCH derivation, and WCAG 2.1 AA contrast calibration ([`tokens`])
//! - Typography roles and bundled font contracts for Geist, JetBrains Mono, and NerdFontsSymbolsMono ([`typography`])
//! - Web-aligned curves, durations, reduced-motion policy, and retargetable springs ([`motion`])
//! - Responsive column metrics, density scaling, text flow, and dock height budgets ([`layout`])
//! - Semantic 24×24 Lucide vector icon registry ([`icons`])
//! - Accessibility invariants, focus rings, hit targets, and keyboard roving helpers ([`a11y`])
//! - Cohesive, state-free UI primitives generic over any Rune view state ([`primitives`])

#![forbid(unsafe_code)]

pub mod a11y;
pub mod icons;
pub mod layout;
pub mod motion;
pub mod primitives;
pub mod tokens;
pub mod typography;

pub use a11y::{
    FOCUS_RING_OFFSET, FOCUS_RING_WIDTH, MIN_HIT_TARGET, MOD_KEY, PRIMARY_CONTROL_HEIGHT,
    RovingAxis, RovingStep, TOUCH_HIT_TARGET, ensure_hit_target, focus_ring, focus_ring_inset,
    mod_chord, roving_key_step,
};
pub use icons::{IconId, IconSize};
pub use layout::{
    ColumnMetrics, ColumnWidth, DOCK_CONVERSATION_FLOOR, DOCK_LEAST_CONVERSATION, DOCK_SHARE,
    DockInput, DockLayout, TextFlow, clamp_sidebar_width, fit_dock,
};
pub use motion::{MotionLevel, MotionPolicy, MotionPref, RetargetableSpring};
pub use primitives::{
    Availability, Badge, BadgeTone, Button, ButtonVariant, Card, CardTone, Checkbox, ContextMenu,
    ControlSize, Ds, EmptyState, IconButton, ListRow, MenuItem, ModalShell, Popover, SearchField,
    SegmentItem, SegmentedControl, Switch, TagChip, TextArea, TextField, Toast, ToastTone, Toggle,
    Well, WorkspaceShell, sheet_header,
};
pub use tokens::{
    AccentHue, AccentTokens, BorderTokens, ChromeThemeKey, Density, DesignTokens, ElevationLevel,
    ElevationScale, InkTokens, MotionKey, PaletteSpec, RadiusScale, ReadingThemeKey, ResolvedTheme,
    SpacingScale, StatusTokens, SurfaceTokens, SyntaxTokens, THEME_API, ThemeLook, ThemeMode,
    ThemeSpec, TokenSupport, WCAG_AA_TEXT, WCAG_AA_UI, WEB_TOKENS, build_kit, resolve_theme,
    resolve_tokens, scroll_bar_style, tooltip_look,
};
pub use typography::{
    CODE_SCALE, CORE_FONT_ASSETS, CodeLigaturesPref, DEFAULT_FAMILIES, DEFAULT_MONO_STACK,
    DEFAULT_SANS_STACK, DEFAULT_TEXT_SIZE, FontAsset, FontConfig, MAX_TEXT_SIZE, MIN_TEXT_SIZE,
    MONO_PRIMARY, NERD_SYMBOLS_FAMILY, OPTIONAL_FONT_ASSETS, SANS_PRIMARY, TEXT_SIZE_STEP,
    TypeScale, all_font_bytes, conversation_text_size, core_font_bytes,
};
