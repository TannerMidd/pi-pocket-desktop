//! Accessibility helpers: minimum hit targets (`>= 24pt`), focus rings, keyboard roving
//! navigation, live regions, accessible name normalization, and reduced-motion queries.

use std::rc::Rc;

use rune::{El, FocusGroupAxis, Key, KeyEvent, LiveRegion, Mods, TextStyle, Tx};

use crate::motion::MotionPolicy;
use crate::tokens::DesignTokens;

/// WCAG 2.2 AA (2.5.8) minimum interactive pointer hit target in logical points.
pub const MIN_HIT_TARGET: f32 = 24.0;
/// Recommended minimum height for primary actions and single-line text fields.
pub const PRIMARY_CONTROL_HEIGHT: f32 = 32.0;
/// Touch-friendly target size for coarse pointers.
pub const TOUCH_HIT_TARGET: f32 = 40.0;

/// Mandatory keyboard focus ring stroke width (never zeroed by themes).
pub const FOCUS_RING_WIDTH: f32 = 2.0;
/// Default outward focus ring offset in logical points.
pub const FOCUS_RING_OFFSET: f32 = 2.0;

/// Platform-native primary modifier symbol (`"⌘"` on macOS, `"Ctrl "` elsewhere).
#[cfg(target_os = "macos")]
pub const MOD_KEY: &str = "⌘";
#[cfg(not(target_os = "macos"))]
pub const MOD_KEY: &str = "Ctrl ";

/// Formats a shortcut chord with the platform-native primary modifier (`⌘K` or `Ctrl K`).
#[inline]
pub fn mod_chord(key: &str) -> String {
    format!("{MOD_KEY}{key}")
}

/// Enforces the WCAG 2.2 AA minimum interactive target floor (`>= 24×24pt`) on `el`.
#[inline]
pub fn ensure_hit_target(el: El) -> El {
    el.min_w(MIN_HIT_TARGET).min_h(MIN_HIT_TARGET)
}

/// Enforces custom minimum dimensions that are always clamped to at least `24×24pt`.
#[inline]
pub fn ensure_hit_target_size(el: El, min_w: f32, min_h: f32) -> El {
    el.min_w(min_w.max(MIN_HIT_TARGET))
        .min_h(min_h.max(MIN_HIT_TARGET))
}

/// Ensures a text-input line style has at least a `24pt` line box (`MIN_HIT_TARGET`) so Rune's
/// `SmallTarget` accessibility audit passes on the editable line itself without changing font size
/// or outer shell padding (useful in compact search bars and single-line inputs).
#[inline]
pub fn editor_text_style(style: TextStyle) -> TextStyle {
    style.lh(style.line_px().max(MIN_HIT_TARGET))
}

/// Attaches the mandatory keyboard focus-visible outline (`2px` solid `t.accent.focus_ring`,
/// `+2px` outward offset).
#[inline]
pub fn focus_ring(el: El, t: &DesignTokens) -> El {
    el.focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, t.accent.focus_ring)
}

/// Attaches an inset keyboard focus-visible outline (`2px` solid `t.accent.focus_ring`, `-2px`
/// flush inside the control bounds) for rows inside clipped cards or scroll viewports.
#[inline]
pub fn focus_ring_inset(el: El, t: &DesignTokens) -> El {
    el.focus_ring(FOCUS_RING_WIDTH, -FOCUS_RING_WIDTH, t.accent.focus_ring)
}

/// Attaches a keyboard focus-visible outline on a visual wrapper that tracks keyboard focus on
/// the descendant element keyed `target_key` (e.g. a field frame wrapping a `TextField` editor).
///
/// Pair with [`El::no_focus_ring`] on `target_key` so only the wrapper draws the single
/// design-system ring, and sibling actions inside the wrapper (such as a clear button) keep
/// their own independent rings.
#[inline]
pub fn focus_ring_for(el: El, target_key: impl Into<String>, t: &DesignTokens) -> El {
    el.focus_ring_for(
        target_key,
        FOCUS_RING_WIDTH,
        FOCUS_RING_OFFSET,
        t.accent.focus_ring,
    )
}

/// Inset variant of [`focus_ring_for`] (`-2px` flush on the wrapper border, matching web CSS
/// `input:focus-visible { outline-offset: -2px }`).
#[inline]
pub fn focus_ring_for_inset(el: El, target_key: impl Into<String>, t: &DesignTokens) -> El {
    el.focus_ring_for(
        target_key,
        FOCUS_RING_WIDTH,
        -FOCUS_RING_WIDTH,
        t.accent.focus_ring,
    )
}

/// Attaches a keyboard-only `:focus-visible` within ring to a composite container.
#[inline]
pub fn focus_visible_within_ring(el: El, t: &DesignTokens) -> El {
    el.focus_visible_within_ring(FOCUS_RING_WIDTH, -FOCUS_RING_WIDTH, t.accent.focus_ring)
}

/// Marks `el` as an ARIA live region with `politeness`.
#[inline]
pub fn live_region(el: El, politeness: LiveRegion) -> El {
    el.live_region(politeness)
}

/// Marks `el` as a polite status region (`role="status"`, `aria-live="polite"`).
#[inline]
pub fn status_region(el: El) -> El {
    el.role("status").live_region(LiveRegion::Polite)
}

/// Marks `el` as an assertive alert region (`role="alert"`, `aria-live="assertive"`).
#[inline]
pub fn alert_region(el: El) -> El {
    el.role("alert").live_region(LiveRegion::Assertive)
}

/// Trims an accessible name, returning `None` if blank.
#[inline]
pub fn normalize_accessible_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Resolves an accessible name, falling back to `fallback` whenever `explicit` is absent or blank.
#[inline]
pub fn resolve_accessible_name(explicit: Option<&str>, fallback: &str) -> String {
    explicit
        .and_then(normalize_accessible_name)
        .or_else(|| normalize_accessible_name(fallback))
        .unwrap_or_default()
}

/// Joins an optional help description and optional validation error message into a single
/// screen-reader `aria-description` string.
pub fn join_description(help: Option<&str>, error: Option<&str>) -> Option<String> {
    match (
        help.and_then(normalize_accessible_name),
        error.and_then(normalize_accessible_name),
    ) {
        (Some(h), Some(e)) => Some(format!("{e}. {h}")),
        (None, Some(e)) => Some(e),
        (Some(h), None) => Some(h),
        (None, None) => None,
    }
}

/// Returns `true` when reduced motion is active for `policy`.
#[inline]
pub const fn reduced_motion_active(policy: MotionPolicy) -> bool {
    policy.is_reduced()
}

/// Axis along which arrow keys move focus inside a composite control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RovingAxis {
    Horizontal,
    Vertical,
    Both,
}

impl RovingAxis {
    #[inline]
    pub const fn to_rune(self) -> FocusGroupAxis {
        match self {
            Self::Horizontal => FocusGroupAxis::Horizontal,
            Self::Vertical => FocusGroupAxis::Vertical,
            Self::Both => FocusGroupAxis::Both,
        }
    }
}

/// Configuration for a WAI-ARIA roving focus group backed by Rune's native [`El::focus_group`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FocusGroupConfig {
    pub axis: RovingAxis,
    pub wrap: bool,
    /// When `true`, arrow/Home/End roving also activates (`on_press`) the focused item (radios/tabs).
    /// When `false`, roving moves focus only; Enter/Space activates (menus/listboxes).
    pub follows_selection: bool,
}

impl FocusGroupConfig {
    /// Horizontal wrapping radio/segmented group where selection follows focus.
    #[inline]
    pub const fn radio_group() -> Self {
        Self {
            axis: RovingAxis::Horizontal,
            wrap: true,
            follows_selection: true,
        }
    }

    /// Vertical wrapping menu group with manual Enter/Space activation.
    #[inline]
    pub const fn menu() -> Self {
        Self {
            axis: RovingAxis::Vertical,
            wrap: true,
            follows_selection: false,
        }
    }

    /// Vertical list/listbox group with configurable wraparound and manual activation.
    #[inline]
    pub const fn list(wrap: bool) -> Self {
        Self {
            axis: RovingAxis::Vertical,
            wrap,
            follows_selection: false,
        }
    }

    /// Horizontal toolbar/button group with manual Enter/Space activation.
    #[inline]
    pub const fn toolbar(wrap: bool) -> Self {
        Self {
            axis: RovingAxis::Horizontal,
            wrap,
            follows_selection: false,
        }
    }
}

/// Configures `el` as a native Rune roving focus group (single Tab stop, arrow/Home/End
/// navigation, disabled-item skipping, explicit axis/wraparound, and auto vs manual activation).
#[inline]
pub fn apply_focus_group(el: El, config: FocusGroupConfig) -> El {
    let grouped = el
        .focus_group()
        .focus_group_axis(config.axis.to_rune())
        .focus_group_wrap(config.wrap);
    if config.follows_selection {
        grouped.focus_follows()
    } else {
        grouped.no_focus_follows()
    }
}

/// Outcome of processing one keyboard event in a roving-focus composite control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RovingStep {
    Move(usize),
    Activate(usize),
    Escape,
    Ignored,
}

/// Pure roving-focus keyboard resolver supporting Left/Right/Up/Down, Home/End, wrapping,
/// disabled-item skipping, and Enter/Space activation.
pub fn roving_key_step(
    ev: &KeyEvent,
    current: usize,
    enabled: &[bool],
    axis: RovingAxis,
    wrap: bool,
    space_activates: bool,
) -> RovingStep {
    if ev.mods != Mods::NONE || enabled.is_empty() {
        return RovingStep::Ignored;
    }

    if ev.key == Key::Escape {
        return RovingStep::Escape;
    }

    let is_space = matches!(&ev.key, Key::Text(s) if s == " ");
    if ev.key == Key::Enter || (space_activates && is_space) {
        if enabled.get(current).copied().unwrap_or(false) {
            return RovingStep::Activate(current);
        }
        return RovingStep::Ignored;
    }

    let len = enabled.len();
    let find_first = || enabled.iter().position(|&ok| ok);
    let find_last = || enabled.iter().rposition(|&ok| ok);

    let step = |delta: isize| -> Option<usize> {
        let mut idx = current as isize;
        for _ in 0..len {
            idx += delta;
            if idx < 0 {
                if wrap {
                    idx = (len as isize) - 1;
                } else {
                    return None;
                }
            } else if idx >= len as isize {
                if wrap {
                    idx = 0;
                } else {
                    return None;
                }
            }
            let u = idx as usize;
            if enabled[u] {
                return Some(u);
            }
        }
        None
    };

    let target = match ev.key {
        Key::Home => find_first(),
        Key::End => find_last(),
        Key::Right if matches!(axis, RovingAxis::Horizontal | RovingAxis::Both) => step(1),
        Key::Left if matches!(axis, RovingAxis::Horizontal | RovingAxis::Both) => step(-1),
        Key::Down if matches!(axis, RovingAxis::Vertical | RovingAxis::Both) => step(1),
        Key::Up if matches!(axis, RovingAxis::Vertical | RovingAxis::Both) => step(-1),
        _ => return RovingStep::Ignored,
    };

    match target {
        Some(next) if next != current => RovingStep::Move(next),
        _ => RovingStep::Ignored,
    }
}

/// Attaches keyboard roving focus movement across `keys` (skipping indices where `enabled[i]` is
/// `false`), optionally scrolling the target key into view inside `scroll_key`.
pub fn attach_roving_keys<S: 'static>(
    el: El,
    index: usize,
    keys: Rc<[String]>,
    enabled: Rc<[bool]>,
    axis: RovingAxis,
    wrap: bool,
    scroll_key: Option<Rc<str>>,
) -> El {
    el.on_key(move |_: &mut S, ev: &KeyEvent, tx: &mut Tx| {
        if let RovingStep::Move(next) = roving_key_step(ev, index, &enabled, axis, wrap, false)
            && let Some(key) = keys.get(next)
        {
            tx.focus(key.clone(), true);
            if let Some(scroll) = scroll_key.as_deref() {
                tx.scroll_into_view_in(scroll, key.clone());
            }
            return true;
        }
        false
    })
}
