//! Accessibility helpers: minimum hit targets (`>= 24pt`), focus rings, keyboard roving
//! navigation, live regions, accessible name normalization, and reduced-motion queries.

use std::rc::Rc;

use rune::{El, Key, KeyEvent, LiveRegion, Mods, Tx};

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
