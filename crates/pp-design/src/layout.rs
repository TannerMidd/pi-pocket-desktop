//! Responsive column width formulas, text flow helpers, sidebar clamping, and dock height
//! budget (`web/dock.js` / P-045).

use rune::El;
use serde::{Deserialize, Serialize};

use crate::a11y::MIN_HIT_TARGET;
use crate::tokens::{SpacingScale, ThemeLook};
use crate::typography::conversation_text_size;

/// Sidebar width limits matching `web/theme.js:39,209`.
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 376.0;
pub const SIDEBAR_MIN_WIDTH: f32 = 264.0;
pub const SIDEBAR_MAX_WIDTH: f32 = 556.0;

/// Dock height budget policy constants matching `web/dock.js:24-28`.
///
/// The dock targets 45% of the room shared with the conversation. Below 30% remaining
/// conversation share, bars compact to single lines; at the 25% conversation floor,
/// the dock itself caps and scrolls.
pub const DOCK_SHARE: f32 = 0.45;
pub const DOCK_LEAST_CONVERSATION: f32 = 0.30;
pub const DOCK_CONVERSATION_FLOOR: f32 = 0.25;

/// Minimum room above the composer box required to float slash/mention suggestions out of flow
/// (`web/composer.js` 0.36.8 fix `#622`: prevents short-pane oscillation).
pub const COMPOSER_POPUP_FLOAT_MIN_HEIGHT: f32 = 112.0;

/// Placement decision for composer slash/mention suggestion menus (`web/composer.js` 0.36.8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComposerPopupPlacement {
    /// `true` when the popup floats above the composer box out of flow; `false` when inline.
    pub floating: bool,
    /// Available vertical room (`--options-room`) when floating (`None` when inline).
    pub max_height: Option<f32>,
}

/// Pure out-of-flow placement calculation for composer suggestion menus (`web/composer.js` `#622`).
///
/// `room_above_box` must be measured with the menu out of flow: `box.top - max(0, chat.top) - 16`.
#[inline]
pub fn fit_composer_popup(room_above_box: f32) -> ComposerPopupPlacement {
    if !room_above_box.is_finite() {
        return ComposerPopupPlacement {
            floating: false,
            max_height: None,
        };
    }
    let room = room_above_box.floor().max(0.0);
    if room >= COMPOSER_POPUP_FLOAT_MIN_HEIGHT {
        ComposerPopupPlacement {
            floating: true,
            max_height: Some(room),
        }
    } else {
        ComposerPopupPlacement {
            floating: false,
            max_height: None,
        }
    }
}

/// Conversation column width preference (`Appearance -> Width`, `web/theme.js:200-206`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColumnWidth {
    /// Theme-controlled comfortable measure (Pocket `clamp(720, 72%, 1000)`, Lantern `clamp(36*text+56, 64%, 1080)`).
    #[default]
    Comfortable,
    /// Wide column (`clamp(720, 92%, 1600)`).
    Wide,
    /// Full pane width (`100%`).
    Full,
}

impl ColumnWidth {
    pub const ALL: &'static [ColumnWidth] = &[
        ColumnWidth::Comfortable,
        ColumnWidth::Wide,
        ColumnWidth::Full,
    ];

    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Comfortable => "comfortable",
            Self::Wide => "wide",
            Self::Full => "full",
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Comfortable => "Comfortable",
            Self::Wide => "Wide",
            Self::Full => "Full",
        }
    }
}

/// Resolved transcript & composer column geometry for one pane width and reading text size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnMetrics {
    pub transcript: f32,
    pub composer: f32,
    pub gutter: f32,
}

impl ColumnMetrics {
    /// Computes web-faithful transcript and composer widths inside `available_w` (after pane padding).
    ///
    /// Mirrors:
    /// - Pocket Comfortable (`web/themes/pocket/theme.css:110-111`):
    ///   `transcript = min(avail, clamp(720, 0.72 * avail, 1000))`, `composer = transcript`.
    /// - Lantern Comfortable (`web/themes/lantern/frame.css:42-43`):
    ///   `transcript = min(avail, clamp(36 * text + 56, 0.64 * avail, 1080))`,
    ///   `composer = max(0, transcript - 8)`.
    /// - Wide (`web/theme.js:201-204`):
    ///   `transcript = min(avail, clamp(720, 0.92 * avail, 1600))`,
    ///   `composer = min(avail, transcript + 48)`.
    /// - Full (`web/theme.js:205`):
    ///   `transcript = avail`, `composer = avail`.
    pub fn compute(look: ThemeLook, pref: ColumnWidth, available_w: f32, text_size: f32) -> Self {
        let avail = available_w.max(0.0);
        let text = conversation_text_size(text_size);
        let (transcript, composer) = match pref {
            ColumnWidth::Full => (avail, avail),
            ColumnWidth::Wide => {
                let raw = (0.92 * avail).clamp(720.0, 1600.0);
                let transcript = raw.min(avail);
                let composer = (raw + 48.0).min(avail);
                (transcript, composer)
            }
            ColumnWidth::Comfortable => match look {
                ThemeLook::Pocket => {
                    let t = (0.72 * avail).clamp(720.0, 1000.0).min(avail);
                    (t, t)
                }
                ThemeLook::Lantern => {
                    let min_measure = 36.0 * text + 56.0;
                    let low = min_measure.min(1080.0);
                    let t = (0.64 * avail).clamp(low, 1080.0).min(avail);
                    let c = (t - 8.0).max(0.0).min(avail);
                    (t, c)
                }
            },
        };
        Self {
            transcript: transcript.round(),
            composer: composer.round(),
            gutter: 0.0,
        }
    }
}

/// Clamps a persisted or dragged sidebar width to `[264, 556]` (`web/theme.js:209`).
#[inline]
pub fn clamp_sidebar_width(width: f32) -> f32 {
    if !width.is_finite() {
        return SIDEBAR_DEFAULT_WIDTH;
    }
    width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH).round()
}

/// Computes pixel line height for `font_size` under `space.leading`.
#[inline]
pub fn line_height_px(font_size: f32, space: SpacingScale) -> f32 {
    (font_size * space.leading).round()
}

/// Estimates ideal prose line measure in points for `chars_per_line` characters at `font_size`
/// (assuming ~0.5em average glyph advance for Geist/proportional sans, matching Lantern's `36 * text` ≈ 72ch).
#[inline]
pub fn ideal_measure_px(font_size: f32, chars_per_line: f32) -> f32 {
    (font_size * 0.5 * chars_per_line.max(1.0)).round()
}

/// Quantizes a layout width to 8pt buckets for text-wrap / markdown memo caching.
#[inline]
pub fn width_bucket_8pt(width: f32) -> u32 {
    ((width.max(0.0) / 8.0).floor() as u32) * 8
}

/// Ensures an interactive dimension meets the WCAG 2.2 AA minimum target floor (`>= 24pt`).
#[inline]
pub fn clamp_hit_target(size: f32) -> f32 {
    size.max(MIN_HIT_TARGET)
}

/// CSS-compatible flex text-wrapping helpers for Rune layouts.
///
/// Rune's default flex item has `flex-shrink: 0` and `min-width: auto`, so wrapped text inside a
/// `row()` can run past its parent unless `.shrink().min_w(0.0)` is applied.
pub trait TextFlow: Sized {
    /// Allows an element to shrink inside a row (`flex-shrink: 1; min-width: 0`).
    fn fluid(self) -> Self;

    /// Wraps text inside a row (`wrap + wrap_anywhere + shrink + min_w(0)`).
    fn flow(self) -> Self;
}

impl TextFlow for El {
    #[inline]
    fn fluid(self) -> Self {
        self.shrink().min_w(0.0)
    }

    #[inline]
    fn flow(self) -> Self {
        self.wrap().wrap_anywhere().fluid()
    }
}

// ---------------------------------------------------------------------------
// Dock height budget (`web/dock.js` / P-045)
// ---------------------------------------------------------------------------

/// Measured geometry inputs for [`fit_dock`]. All measurements are in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockInput {
    /// Height of the pane available to conversation + composer + dock, excluding pane padding and
    /// sibling chrome such as topbar/tabstrip/peek strip (`room` in `web/dock.js:78-84`).
    pub pane_height: f32,
    /// Full client height of the pane container before subtracting topbar/peek strip/padding
    /// (`pane.clientHeight` in `web/dock.js:91`, used for the `pane.clientHeight / 5` peek reserve).
    /// When `None`, falls back to `viewport_height`, then `pane_height`.
    pub pane_client_height: Option<f32>,
    /// Full window/viewport height (`window.innerHeight` in `web/dock.js:183,190,236`), used for
    /// the `0.40` / `0.14` / `0.28` list and queue height caps.
    /// When `None`, falls back to `pane_client_height`, then `pane_height`.
    pub viewport_height: Option<f32>,
    /// Height of the composer editor and its chrome (excluding the dock above it).
    pub composer_chrome_height: f32,
    /// Root font size (`rem`, typically `14.0`–`16.0`).
    pub rem: f32,
    /// Full natural height of non-scrolling fixed bars (plan, goal, trust, typing, team header).
    pub fixed_bars_full: f32,
    /// Compact one-line height of those bars when conversation space drops below 30%.
    pub fixed_bars_compact: f32,
    /// Total natural height of all queued messages (`0.0` if no queue).
    pub queue_total: f32,
    /// Height of one queued row (`0.0` if no queue).
    pub queue_row: f32,
    /// Vertical gap between queued rows.
    pub queue_gap: f32,
    /// Bottom margin below the queue container.
    pub queue_margin: f32,
    /// Total natural height of the unfolded subagents/team list (`0.0` when folded/absent).
    pub list_total: f32,
    /// Height of one whole row in the unfolded subagents/team list (`0.0` when absent).
    pub list_min_row: f32,
    /// Minimum height required to keep a pending approval visible (`0.0` if none).
    pub approval_min_height: f32,
    /// Total natural height of conversation content (use `f32::INFINITY` when conversation fills pane).
    pub conversation_content_height: f32,
    /// Reach from top of queue to bottom of an expanded queued message (`web/dock.js:246-254`, `0.0` if none open).
    pub opened_queue_reach: f32,
    /// Reach inside the unfolded team list to keep a waiting approval's Allow/Deny buttons visible
    /// under `short_dock` (`web/dock.js:211-220`, `0.0` if none).
    pub waiting_approval_reach: f32,
    /// Whether a narrow-viewport peek strip sits inside the pane (`web/dock.js:90-97`).
    pub has_peek_strip: bool,
    /// Whether the active input pointer is coarse/touch (`web/dock.js:93`).
    pub coarse_pointer: bool,
    /// Current editor height inside `composer_chrome_height` for computing `--peek-limit` (`web/dock.js:87-97`).
    pub editor_height: f32,
}

impl Default for DockInput {
    fn default() -> Self {
        Self {
            pane_height: 800.0,
            pane_client_height: None,
            viewport_height: None,
            composer_chrome_height: 112.0,
            rem: 14.0,
            fixed_bars_full: 0.0,
            fixed_bars_compact: 0.0,
            queue_total: 0.0,
            queue_row: 36.0,
            queue_gap: 4.0,
            queue_margin: 6.0,
            list_total: 0.0,
            list_min_row: 40.0,
            approval_min_height: 0.0,
            conversation_content_height: f32::INFINITY,
            opened_queue_reach: 0.0,
            waiting_approval_reach: 0.0,
            has_peek_strip: false,
            coarse_pointer: false,
            editor_height: 44.0,
        }
    }
}

/// Deterministic layout decisions produced by [`fit_dock`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockLayout {
    /// Shared room available to conversation + dock (`pane_height - composer_chrome_height`).
    pub shared_room: f32,
    /// Whether plan/goal/trust bars collapse to compact single-line mode (`< 30%` conversation left).
    pub compact_bars: bool,
    /// Whether the pane is too short for conversation floor + fixed bars + 1 control row (outer scroll).
    pub short_dock: bool,
    /// Whether the dock container itself is capped and scrolls (`< 25%` conversation floor).
    pub dock_capped: bool,
    /// Maximum height for the dock container when `dock_capped` is true (`None` = natural).
    pub dock_max_height: Option<f32>,
    /// Allocated height for the queued-messages list (`0.0` when folded or empty).
    pub queue_height: f32,
    /// Whether the queue scrolls instead of showing all rows.
    pub queue_scrolls: bool,
    /// Whether the queue folded away into its waiting-count badge.
    pub queue_folded: bool,
    /// Whether the waiting-count badge should be shown.
    pub show_queue_count: bool,
    /// Allocated height for the unfolded subagents/team list (`0.0` when absent).
    pub list_height: f32,
    /// Reserved minimum conversation height guaranteed above the dock (unless `short_dock`).
    pub conversation_floor: f32,
    /// Optional editor max-height (`--peek-limit`) when a peek strip shares a fine-pointer pane (`web/dock.js:89-98`).
    pub peek_editor_limit: Option<f32>,
}

/// Matches `web/dock.js:46`: `const clamp = (value, low, high) => Math.max(low, Math.min(high, value))`.
///
/// Crucially, when `low > high` (e.g. a row minimum exceeds a percentage ceiling on a very short
/// pane), `low` wins instead of panicking or cutting a whole row short.
#[inline]
fn web_clamp(value: f32, low: f32, high: f32) -> f32 {
    value.min(high).max(low)
}

/// Pure port of `web/dock.js::fitDock`: allocates vertical space between the conversation,
/// fixed bars, message queue, and subagents/team list without DOM measurement loops.
pub fn fit_dock(input: &DockInput) -> DockLayout {
    let rem = input.rem.max(10.0);
    let pane_room = input.pane_height.max(0.0);
    let pane_client_height = input
        .pane_client_height
        .or(input.viewport_height)
        .unwrap_or(pane_room)
        .max(0.0);
    let viewport_height = input
        .viewport_height
        .or(input.pane_client_height)
        .unwrap_or(pane_room)
        .max(0.0);
    let has_queue = input.queue_total > 0.5 && input.queue_row > 0.5;
    let has_list = input.list_total > 0.5 && input.list_min_row > 0.5;
    let count_h = if has_queue { 1.5 * rem } else { 0.0 };
    let queue_margin = if has_queue {
        input.queue_margin.max(0.0)
    } else {
        0.0
    };
    // Exact `web/dock.js:118-133`: measured row height as-is (a small button's tap area reaches
    // past its row and does not count).
    let list_least = if has_list {
        input.list_total.min(input.list_min_row + 1.0)
    } else {
        0.0
    };
    let queue_row = if has_queue { input.queue_row } else { 0.0 };

    let least = if has_list {
        list_least + count_h
    } else if has_queue {
        let extra = if input.queue_total > queue_row + 1.0 {
            count_h
        } else {
            0.0
        };
        queue_row + queue_margin + extra
    } else {
        0.0
    };

    let fixed_full = input.fixed_bars_full.max(0.0);
    let answer = input.approval_min_height.max(0.0);
    let minimum_room = (if answer > 0.0 { answer } else { 6.0 * rem }) + least.min(4.0 * rem);

    // Exact `web/dock.js:90-98,165-170`: `--peek-limit` is computed inside `shared(dock, minimumRoom + fixed)`
    // BEFORE bar compaction using uncompacted `fixed_full` and `pane.clientHeight / 5`.
    let peek_editor_limit = if input.has_peek_strip && !input.coarse_pointer {
        let reserve = (minimum_room + fixed_full).max(pane_client_height / 5.0);
        let non_editor_chrome = (input.composer_chrome_height - input.editor_height).max(0.0);
        Some((pane_room - non_editor_chrome - reserve).max(0.0).floor())
    } else {
        None
    };

    let together = (pane_room - input.composer_chrome_height).max(0.0);

    let mut fixed = fixed_full;
    let mut compact_bars = false;
    if together - fixed - least < together * DOCK_LEAST_CONVERSATION {
        compact_bars = true;
        fixed = input.fixed_bars_compact.max(0.0).min(fixed);
    }

    let short_dock = together < minimum_room + fixed;

    // Exact `web/dock.js:178`: `room` remains signed so heavy fixed bars drive step-down & folding.
    let room = together * DOCK_SHARE - fixed;
    let mut queue_height = if has_queue {
        input.queue_total.min(queue_row)
    } else {
        0.0
    };
    let mut queue_folded = false;
    let mut list_height = 0.0;

    if has_list {
        // Exact `web/dock.js:183`: cap against viewport height (`innerHeight * 0.4`), not pane room.
        let list_most = input.list_total.min(viewport_height * 0.40).min(22.0 * rem);
        let taken = |size: f32| -> f32 {
            if !has_queue {
                return 0.0;
            }
            size + queue_margin
                + if size < input.queue_total - 1.0 {
                    count_h
                } else {
                    0.0
                }
        };
        list_height = list_most.min(room);

        if has_queue {
            // Exact `web/dock.js:190`: cap against viewport height (`innerHeight * 0.14`).
            let queue_most = input.queue_total.min(viewport_height * 0.14).min(6.0 * rem);
            let two_rows = input
                .queue_total
                .min(2.0 * queue_row + input.queue_gap.max(0.0));
            // Exact `web/dock.js:190-207`: two-row minimum wins over `queue_most` via `web_clamp`
            // before stepping down to 1 row (`queue_row`) and finally folding away.
            queue_height = web_clamp(room - list_most - queue_margin, two_rows, queue_most);
            list_height = list_most.min(room - taken(queue_height));

            if list_height < list_least {
                queue_height = input.queue_total.min(queue_row);
                list_height = list_most.min(room - taken(queue_height));
            }
            if list_height < list_least {
                queue_folded = true;
                queue_height = 0.0;
                list_height = list_most.min(room - count_h);
            }
        }

        // Exact `web/dock.js:210-220`: under `short_dock`, keep at least `min(list_least, 4*rem)`
        // AND any waiting approval's Allow/Deny controls (`waiting_approval_reach`) whole.
        let minimum = if short_dock {
            list_least.min(4.0 * rem)
        } else {
            list_least
        };
        let answering = if short_dock {
            input.waiting_approval_reach.max(0.0)
        } else {
            0.0
        };
        list_height = list_height.max(minimum).max(answering);
    } else if has_queue {
        let conv_h = input.conversation_content_height.max(6.0 * rem);
        let spare = if conv_h.is_finite() {
            (together - fixed - conv_h - queue_margin).max(0.0)
        } else {
            0.0
        };
        // Exact `web/dock.js:235-238`: cap against viewport height (`innerHeight * 0.28`).
        let most = input
            .queue_total
            .min(viewport_height * 0.28)
            .min(12.0 * rem)
            .max(input.queue_total.min(spare));
        // Exact `web/dock.js:237-255`: single-row `queue_row` floor wins over `most` via `web_clamp`.
        queue_height = web_clamp(room.max(spare) - queue_margin, queue_row, most);
        if queue_height < input.queue_total - 1.0 {
            queue_height = web_clamp(room.max(spare) - queue_margin - count_h, queue_row, most);
        }
        if input.opened_queue_reach > 0.0 {
            let limit = together - fixed - queue_margin - count_h - 3.0 * rem;
            queue_height =
                queue_height.max(input.opened_queue_reach.min(input.queue_total).min(limit));
        }
    }

    let show_queue_count = has_queue && (queue_folded || queue_height < input.queue_total - 1.0);
    let queue_scrolls = has_queue && !queue_folded && queue_height < input.queue_total - 1.0;

    let effective_queue_block = if has_queue {
        (if queue_folded {
            0.0
        } else {
            queue_height.ceil()
        }) + (if queue_folded { 0.0 } else { queue_margin })
            + (if show_queue_count { count_h } else { 0.0 })
    } else {
        0.0
    };
    let total_dock_height = fixed + effective_queue_block + list_height.ceil();

    let conversation_floor = if answer > 0.0 {
        answer
    } else {
        (together * DOCK_CONVERSATION_FLOOR).min(5.0 * rem)
    };

    let (dock_capped, dock_max_height) =
        if !short_dock && together - total_dock_height < conversation_floor {
            (true, Some((together - conversation_floor).max(0.0).floor()))
        } else {
            (false, None)
        };

    DockLayout {
        shared_room: together,
        compact_bars,
        short_dock,
        dock_capped,
        dock_max_height,
        queue_height: if queue_folded {
            0.0
        } else {
            queue_height.ceil()
        },
        queue_scrolls,
        queue_folded,
        show_queue_count,
        list_height: list_height.ceil(),
        conversation_floor,
        peek_editor_limit,
    }
}
