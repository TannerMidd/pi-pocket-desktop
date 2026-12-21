//! Lean, cohesive, state-free UI primitives generic over any Rune view state `S: 'static`.
//!
//! Every primitive takes a cheap `Copy` [`Ds<'a>`] context, enforces WCAG 2.2 AA minimum hit
//! targets (`>= 24pt`), honors global [`crate::tokens::SpacingScale`] density and
//! [`crate::motion::MotionPolicy`], and delegates WAI-ARIA roles and keyboard activation to
//! `rune_kit::headless`.

pub mod button;
pub mod data;
pub mod input;
pub mod list;
pub mod overlay;
pub mod surface;

use rune_kit::Kit;

use crate::tokens::{DesignTokens, ResolvedTheme};
use crate::typography::TypeScale;

pub use button::{
    Button, ButtonVariant, Checkbox, IconButton, SegmentItem, SegmentedControl, Switch, Toggle,
};
pub use data::{
    DIFF_SPLIT_MIN_WIDTH, DiffFileStatus, DiffFrame, DiffHunk, DiffLayoutMode, DiffLine,
    DiffLineKind, MetricTile, MetricTone, ProgressBar, ProgressTone, ResolvedDiffLayout, Table,
    TableAlign, TableColumn, TableRow,
};
pub use input::{Keycap, SearchField, TextArea, TextField};
pub use list::{GroupedListIndex, ListRow, StickyGroupHeader, VirtualEntry, VirtualList};
pub use overlay::{
    ContextMenu, MenuItem, ModalShell, Popover, Toast, ToastTone, WorkspaceShell, sheet_footer,
    sheet_header, sheet_header_with_actions,
};
pub use surface::{
    Badge, BadgeTone, Banner, BannerTone, Card, CardTone, EmptyState, SectionCard, StatusDot,
    TagChip, Well,
};

/// Cheap `Copy` design-system handle threaded down into primitives (zero `thread_local!` state).
#[derive(Clone, Copy)]
pub struct Ds<'a> {
    pub kit: &'a Kit,
    pub tokens: &'a DesignTokens,
    pub ty: TypeScale,
}

impl<'a> Ds<'a> {
    /// Creates a [`Ds`] handle from an explicit [`Kit`] and [`DesignTokens`].
    #[inline]
    pub const fn new(kit: &'a Kit, tokens: &'a DesignTokens) -> Self {
        Self {
            kit,
            tokens,
            ty: TypeScale::chrome(),
        }
    }

    /// Creates a [`Ds`] handle directly from a [`ResolvedTheme`].
    #[inline]
    pub const fn from_resolved(resolved: &'a ResolvedTheme) -> Self {
        Self::new(&resolved.kit, &resolved.tokens)
    }
}

/// Shared size tier across interactive controls (`Sm`, `Md`, `Lg`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlSize {
    /// Compact control (`>= 24pt` height floor).
    Sm,
    /// Standard desktop control (`32pt` base height).
    #[default]
    Md,
    /// Prominent action / dialog CTA (`38pt` base height).
    Lg,
}

impl ControlSize {
    #[inline]
    pub const fn min_height(self) -> f32 {
        match self {
            Self::Sm => 24.0,
            Self::Md => 32.0,
            Self::Lg => 38.0,
        }
    }

    #[inline]
    pub const fn pad_x(self) -> f32 {
        match self {
            Self::Sm => 10.0,
            Self::Md => 14.0,
            Self::Lg => 18.0,
        }
    }

    #[inline]
    pub const fn pad_y(self) -> f32 {
        match self {
            Self::Sm => 4.0,
            Self::Md => 6.0,
            Self::Lg => 9.0,
        }
    }

    #[inline]
    pub const fn icon_pt(self) -> f32 {
        match self {
            Self::Sm => 13.0,
            Self::Md => 15.0,
            Self::Lg => 16.0,
        }
    }
}

/// Availability and pending state for interactive actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Availability<'a> {
    /// Interactive and ready.
    #[default]
    Enabled,
    /// Hard-disabled (`disabled`, dimmed, removed from tab order).
    Disabled,
    /// Unavailable with an explicit reason (focusable `aria-disabled` + tooltip reason, e.g. viewer role).
    Blocked(&'a str),
    /// Request in flight (`aria-busy`, non-interactive guard preventing duplicate activation).
    Busy,
}

impl<'a> Availability<'a> {
    #[inline]
    pub const fn is_interactive(self) -> bool {
        matches!(self, Self::Enabled)
    }

    #[inline]
    pub const fn is_dimmed(self) -> bool {
        matches!(self, Self::Disabled | Self::Blocked(_))
    }

    #[inline]
    pub const fn is_busy(self) -> bool {
        matches!(self, Self::Busy)
    }
}
