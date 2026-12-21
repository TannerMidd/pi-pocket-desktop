//! `pp-design` — Lean, state-free native Rust design-system foundation for Pi Pocket Desktop.
//!
//! Compile-time isolated from `DesktopState`, `pp-protocol`, and `tokio`, with zero
//! `thread_local!` globals. Provides:
//! - Semantic tokens, OKLab/OKLCH derivation, and WCAG 2.1 AA contrast calibration ([`tokens`])
//! - Typography roles and bundled OFL-1.1 font contracts for Geist and JetBrains Mono ([`typography`])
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
    FOCUS_RING_OFFSET, FOCUS_RING_WIDTH, FocusGroupConfig, MIN_HIT_TARGET, MOD_KEY,
    PRIMARY_CONTROL_HEIGHT, RovingAxis, RovingStep, TOUCH_HIT_TARGET, apply_focus_group,
    editor_text_style, ensure_hit_target, focus_ring, focus_ring_for, focus_ring_for_inset,
    focus_ring_inset, focus_visible_within_ring, mod_chord, roving_key_step,
};
pub use icons::{IconId, IconSize};
pub use layout::{
    COMPOSER_POPUP_FLOAT_MIN_HEIGHT, ColumnMetrics, ColumnWidth, ComposerPopupPlacement,
    DOCK_CONVERSATION_FLOOR, DOCK_LEAST_CONVERSATION, DOCK_SHARE, DockInput, DockLayout, TextFlow,
    clamp_sidebar_width, fit_composer_popup, fit_dock,
};
pub use motion::{MotionLevel, MotionPolicy, MotionPref, RetargetableSpring};
pub use primitives::{
    Availability, Badge, BadgeTone, Banner, BannerTone, Button, ButtonVariant, Card, CardTone,
    Checkbox, ContextMenu, ControlSize, DIFF_SPLIT_MIN_WIDTH, DiffFileStatus, DiffFrame, DiffHunk,
    DiffLayoutMode, DiffLine, DiffLineKind, Ds, EmptyState, GroupedListIndex, IconButton, Keycap,
    ListRow, MenuItem, MetricTile, MetricTone, ModalShell, Popover, ProgressBar, ProgressTone,
    ResolvedDiffLayout, SearchField, SectionCard, SegmentItem, SegmentedControl, StatusDot,
    StickyGroupHeader, Switch, Table, TableAlign, TableColumn, TableRow, TagChip, TextArea,
    TextField, Toast, ToastTone, Toggle, VirtualEntry, VirtualList, Well, WorkspaceShell,
    sheet_footer, sheet_header, sheet_header_with_actions,
};
pub use tokens::{
    AccentHue, AccentTokens, BorderTokens, ChromeThemeKey, CssOverrideReport, Density,
    DesignTokens, ElevationLevel, ElevationScale, InkTokens, MotionKey, OverrideAccess,
    PaletteSpec, RadiusScale, ReadingThemeKey, ResolvedTheme, SpacingScale, StatusTokens,
    SurfaceTokens, SyntaxTokens, THEME_API, ThemeLook, ThemeMode, ThemeSpec, TokenSupport,
    WCAG_AA_TEXT, WCAG_AA_UI, WEB_TOKENS, build_kit, classify_css_override, resolve_theme,
    resolve_tokens, scroll_bar_style, scroll_bar_style_on, scroll_bar_thumb,
    scroll_bar_thumb_for_blend, scroll_bar_thumb_on, tooltip_look, validate_css_overrides,
};
pub use typography::{
    CODE_SCALE, CORE_FONT_ASSETS, CodeLigaturesPref, DEFAULT_FAMILIES, DEFAULT_MONO_STACK,
    DEFAULT_SANS_STACK, DEFAULT_TEXT_SIZE, FontAsset, FontConfig, MAX_TEXT_SIZE, MIN_TEXT_SIZE,
    MONO_PRIMARY, OPTIONAL_FONT_ASSETS, POCKET_CODE_SCALE, SANS_PRIMARY, TEXT_SIZE_STEP, TypeScale,
    all_font_bytes, conversation_text_size, core_font_bytes,
};
