//! Transcript entrance and tool-body expansion motion.
//!
//! Uses Rune's renderer-owned one-shot [`Sequence`] tracks for transcript item entrances and
//! [`El::growth`] / [`El::fold_glide`] for smooth tool-body and activity-group height glides:
//!
//! - **Zero per-frame view rebuilds**: active entrance tracks step inside Rune's `Runtime::frame`
//!   paint/scene pass (O(items animating)), never rebuilding `render_transcript_pane` or relayouting
//!   the transcript. Once a finite [`Sequence`] completes, `LoopTrack::active` becomes `false` and
//!   Rune arms no further wake.
//! - **Pinned-scroll stability**: entrances animate visual `opacity` and `translate` (`prop::OFFSET`)
//!   without altering Taffy layout height, so `ScrollSpec { stick_bottom: true }` lands once on the
//!   true layout bottom with no jitter or bounce. Tool-body and activity-group height glides
//!   propagate through Rune's nested growth deficits to `stick_bottom`.
//! - **Smooth timeline & bounded history cost**: session open, session switch, initial server
//!   `View` hydration, paged-in earlier history, new arrivals, and streaming tool steps all enter
//!   smoothly with a crisp fade + rise and capped stagger. Bulk loads (session open/switch or
//!   paging 40 earlier rows) bound animated tracks to the visible window (`VISIBLE_ENTRANCE_WINDOW`)
//!   so long sessions never pay O(n) per-frame cost. Already-visible rows on reconnect/sync and
//!   streaming deltas keep their stable element key and identical [`Sequence`] spec, so Rune's
//!   `LoopTrack` never restarts or flickers.
//! - **Tool calls mode (`ToolCallsPref`)**: tracks live-run tool calls and pending `!` shells so
//!   `StayOpen` carries live height/content into the finished card with no collapse or fade blink,
//!   `FoldWhenFinished` smoothly glides the collapse even on unprompted server commits, and
//!   `OnlyWhenFinished` hides running tool/shell rows until completion and then reveals the folded
//!   step smoothly.
//! - **Motion preference**: follows `App::motion` (`Auto` -> OS reduced motion, `Full` -> always
//!   animate, `Reduced` -> final state immediately with no track and no wake).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ClientBlock, ClientEntry, ConversationId};
use pp_state::{
    ActivityItem, MotionPref, RoomState, ToolCallsPref, TranscriptPart, TranscriptSegment,
};
use rune::{Beat, Easing, El, GrowthSpec, Sequence, Spring, SpringPair, StreamEdge, Transition, edge};

use crate::app_state::DesktopState;

use super::inline_artifact;
use super::shell::PendingShellRow;

/// Smooth native ease-out curve (`cubic-bezier(0.16, 0.72, 0.30, 1.0)`): starts briskly and
/// decelerates gently across the full 220–260 ms entrance so both opacity and vertical rise
/// read clearly across 60 Hz and 120 Hz frames before settling cleanly with zero bounce.
pub(crate) const WEB_EASE_OUT: Easing = Easing::cubic(0.16, 0.72, 0.30, 1.0);

/// Duration of a standard transcript item entrance (seconds).
pub(crate) const ITEM_ENTER_SECS: f64 = 0.24;

/// Duration of a user prompt entrance (seconds).
pub(crate) const USER_ENTER_SECS: f64 = 0.26;

/// Duration of a compact tool/thinking step entrance (seconds).
pub(crate) const STEP_ENTER_SECS: f64 = 0.22;

/// Stagger step between simultaneous arrivals in one frame (seconds).
pub(crate) const STAGGER_SECS: f64 = 0.028;

/// Maximum stagger index so a burst or session open cascades briskly (`<= 140 ms` delay).
pub(crate) const MAX_STAGGER_INDEX: u8 = 5;

/// Maximum number of top-level rows animated in a single bulk open / switch / history page-in
/// batch, keeping per-frame work strictly O(visible) even on very long histories.
pub(crate) const VISIBLE_ENTRANCE_WINDOW: usize = 12;

/// Critically damped (bounce 0) spring for smooth tool-card and activity-group height glides.
pub(crate) const TOOL_BODY_SPRING: Spring = Spring::new(0.20, 0.0);

/// Web `--ease-glide` (`cubic-bezier(0.16, 1, 0.3, 1)`): slows smoothly to rest without overshoot.
pub(crate) const FLUID_EASE_GLIDE: Easing = Easing::cubic(0.16, 1.0, 0.3, 1.0);

/// Web Fluid spring (`web/style.css` `--ease-spring`, damping ratio ζ = 0.78 -> bounce = 0.22,
/// ~2 % overshoot) for floating surfaces, overlays, and Fluid UI entrances.
pub(crate) const FLUID_SPRING: Spring = Spring::new(0.36, 0.22);

/// Fast critically damped exit spring matching web `--t-exit: 150ms`.
pub(crate) const FLUID_EXIT_SPRING: Spring = Spring::new(0.15, 0.0);

/// Fluid spring for tool-card and activity-group height glides (gentle overshoot, settles fast).
pub(crate) const FLUID_TOOL_BODY_SPRING: Spring = Spring::new(0.28, 0.16);

/// Stagger step between simultaneous arrivals in Fluid mode (`web/style.css` `--stagger: 24ms`).
pub(crate) const FLUID_STAGGER_SECS: f64 = 0.024;

/// Standard item entrance: opacity `0 -> 1` and `+14 pt -> 0` rise.
const ITEM_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 14.0),
    Beat::new(ITEM_ENTER_SECS)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .easing(WEB_EASE_OUT),
];

/// User prompt entrance: opacity `0 -> 1` and `+16 pt -> 0` tactile rise.
const USER_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 16.0),
    Beat::new(USER_ENTER_SECS)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .easing(WEB_EASE_OUT),
];

/// Compact step entrance: opacity `0 -> 1` and `+10 pt -> 0` rise.
const STEP_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 10.0),
    Beat::new(STEP_ENTER_SECS)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .easing(WEB_EASE_OUT),
];

/// Fluid item entrance (`web/style.css` `fluid-rise` / `--ease-spring` 2 % overshoot, finite).
const FLUID_ITEM_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 16.0).scale(0.985),
    Beat::new(0.24)
        .opacity(1.0)
        .translate(0.0, -1.2)
        .scale(1.003)
        .easing(FLUID_EASE_GLIDE),
    Beat::new(0.42)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .scale(1.0)
        .easing(WEB_EASE_OUT),
];

/// Fluid user prompt entrance (`web/style.css` `.user-row.sent > .prompt` `--t-spring`, finite).
const FLUID_USER_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 20.0).scale(0.98),
    Beat::new(0.26)
        .opacity(1.0)
        .translate(0.0, -1.6)
        .scale(1.005)
        .easing(FLUID_EASE_GLIDE),
    Beat::new(0.46)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .scale(1.0)
        .easing(WEB_EASE_OUT),
];

/// Fluid compact step entrance (gentle spring settle, finite).
const FLUID_STEP_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 12.0).scale(0.99),
    Beat::new(0.20)
        .opacity(1.0)
        .translate(0.0, -0.8)
        .scale(1.002)
        .easing(FLUID_EASE_GLIDE),
    Beat::new(0.36)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .scale(1.0)
        .easing(WEB_EASE_OUT),
];

thread_local! {
    /// Latest OS reduced-motion setting sampled in `ui::render_root`.
    static SYSTEM_REDUCED: Cell<bool> = const { Cell::new(false) };
    /// Latest Appearance motion preference sampled in `ui::render_root`.
    static CURRENT_MOTION: Cell<MotionPref> = const { Cell::new(MotionPref::Auto) };
}

/// Records the host OS reduced-motion preference for this frame (`ui::render_root`).
pub(crate) fn follow_system_reduced_motion(reduced: bool) {
    SYSTEM_REDUCED.set(reduced);
}

/// Records the Appearance motion preference for this frame (`ui::render_root`).
pub(crate) fn follow_motion_pref(motion: MotionPref) {
    CURRENT_MOTION.set(motion);
}

/// Effective reduced-motion state combining `App::motion` and OS reduced-motion:
/// - `Reduced`: always true (no animations, no wakes)
/// - `Full` / `Fluid`: always false (animate even if OS prefers reduced motion)
/// - `Auto`: follows OS reduced-motion
pub(crate) fn is_reduced(s: &DesktopState) -> bool {
    match s.app.motion {
        MotionPref::Reduced => true,
        MotionPref::Full | MotionPref::Fluid => false,
        MotionPref::Auto => SYSTEM_REDUCED.get(),
    }
}

/// Whether Fluid spring motion is active (`Appearance → Motion → Fluid`, never chosen by Auto).
pub(crate) fn is_fluid(s: &DesktopState) -> bool {
    s.app.motion == MotionPref::Fluid
}

/// Compact memo key for the effective motion level (`0 = reduced`, `1 = full`, `2 = fluid`).
pub(crate) fn motion_mode_key(s: &DesktopState) -> u8 {
    if is_reduced(s) {
        0
    } else if is_fluid(s) {
        2
    } else {
        1
    }
}

/// Tool-body and activity-group fold/expand spring for the active motion preference.
pub(crate) fn tool_body_spring_for(s: &DesktopState) -> Spring {
    if is_fluid(s) {
        FLUID_TOOL_BODY_SPRING
    } else {
        TOOL_BODY_SPRING
    }
}

/// Growth spec for tool cards and activity groups matching the active motion preference
/// (critically damped in Full/Auto, springy in Fluid).
pub(crate) fn tool_card_growth_for(s: &DesktopState) -> GrowthSpec {
    GrowthSpec {
        spring: tool_body_spring_for(s),
        edge: StreamEdge {
            clip: true,
            mask_max: 0.0,
            line_lag: false,
            ..edge::NO_MASK
        },
    }
}

/// Transition for modals/sheets based on the current frame's motion preference (`ui::render_root`):
/// - `Reduced` (or `Auto` with OS reduced motion): `Transition::none()` (instant, zero wakes)
/// - `Fluid`: spring float-in (`FLUID_SPRING`, ~2 % overshoot) and crisp exit (`FLUID_EXIT_SPRING`)
/// - `Full` / `Auto`: `None` (preserves Rune default modal behavior)
pub(crate) fn modal_transition() -> Option<Transition> {
    match CURRENT_MOTION.get() {
        MotionPref::Reduced => Some(Transition::none()),
        MotionPref::Auto if SYSTEM_REDUCED.get() => Some(Transition::none()),
        MotionPref::Fluid => Some(
            Transition::offset(0.0, 12.0)
                .combined(Transition::scale(0.97))
                .springs(SpringPair::new(FLUID_SPRING, FLUID_EXIT_SPRING)),
        ),
        MotionPref::Full | MotionPref::Auto => None,
    }
}

/// Transition for the floating PiP panel (`web/style.css` `.pip-panel` / `data-motion="fluid"`):
/// - `Reduced` (or `Auto` with OS reduced motion): `Transition::none()` (instant, zero wakes)
/// - `Fluid`: spring float-in from bottom-right with gentle overshoot (`FLUID_SPRING`)
/// - `Full` / `Auto`: crisp damped fade + rise (`Spring::new(0.24, 0.0)`)
pub(crate) fn floating_pip_transition(s: &DesktopState) -> Transition {
    if is_reduced(s) {
        Transition::none()
    } else if is_fluid(s) {
        Transition::offset(0.0, 12.0)
            .combined(Transition::scale(0.96))
            .springs(SpringPair::new(FLUID_SPRING, FLUID_EXIT_SPRING))
    } else {
        Transition::offset(0.0, 8.0)
            .combined(Transition::scale(0.96))
            .springs(SpringPair::new(Spring::new(0.24, 0.0), FLUID_EXIT_SPRING))
    }
}

/// Whether `item` is an actively running tool step that should be hidden under
/// [`ToolCallsPref::OnlyWhenFinished`] (approvals always remain visible so the user can respond).
pub(crate) fn is_hidden_running_tool(
    room: &RoomState,
    tool_calls: ToolCallsPref,
    item: &ActivityItem<'_>,
) -> bool {
    if tool_calls != ToolCallsPref::OnlyWhenFinished {
        return false;
    }
    let ActivityItem::Tool {
        call_id,
        result,
        live_slot,
        is_running,
        ..
    } = item
    else {
        return false;
    };
    if !*is_running || result.is_some() {
        return false;
    }
    let waiting_approval = (!call_id.is_empty()
        && room
            .approvals
            .iter()
            .any(|a| a.call_id.as_deref() == Some(*call_id)))
        || live_slot.is_some_and(|sl| sl.status.eq_ignore_ascii_case("waiting_approval"));
    !waiting_approval
}

/// Whether every item in an `ActivityGroup` is currently hidden under
/// [`ToolCallsPref::OnlyWhenFinished`].
pub(crate) fn activity_group_all_hidden(
    room: &RoomState,
    tool_calls: ToolCallsPref,
    items: &[ActivityItem<'_>],
) -> bool {
    tool_calls == ToolCallsPref::OnlyWhenFinished
        && !items.is_empty()
        && items
            .iter()
            .all(|item| is_hidden_running_tool(room, tool_calls, item))
}

/// Entrance profile for a transcript item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum EntranceKind {
    /// Assistant reply, activity group, approval, ask card, inline artifact, divider, surface, live text.
    Item,
    /// User message card.
    User,
    /// Nested tool step, thinking step, live tool call/slot, pending shell.
    Step,
}

/// Immutable arrival spec attached to an item key for the current pane visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Arrival {
    pub(crate) kind: EntranceKind,
    pub(crate) stagger: u8,
}

impl Arrival {
    /// Builds the Rune one-shot [`Sequence`] for this arrival, using the Fluid spring-overshoot
    /// profile when `fluid` is true.
    ///
    /// Uses `Hold` mode (the default) rather than `.release()` so staggered items hold opacity 0
    /// during their brief delay instead of flashing at opacity 1 before fading in; the final beat
    /// is identity `(opacity: 1.0, translate: [0, 0], scale: 1.0, rotate: 0.0)`.
    pub(crate) fn sequence_for(self, fluid: bool) -> Sequence {
        let beats = match (fluid, self.kind) {
            (false, EntranceKind::Item) => ITEM_ENTER_BEATS,
            (false, EntranceKind::User) => USER_ENTER_BEATS,
            (false, EntranceKind::Step) => STEP_ENTER_BEATS,
            (true, EntranceKind::Item) => FLUID_ITEM_ENTER_BEATS,
            (true, EntranceKind::User) => FLUID_USER_ENTER_BEATS,
            (true, EntranceKind::Step) => FLUID_STEP_ENTER_BEATS,
        };
        let stagger_step = if fluid {
            FLUID_STAGGER_SECS
        } else {
            STAGGER_SECS
        };
        let delay = f64::from(self.stagger.min(MAX_STAGGER_INDEX)) * stagger_step;
        if delay > 0.0 {
            Sequence::new(beats).delay(delay)
        } else {
            Sequence::new(beats)
        }
    }
}

/// Per-pane tracking of seen, entering, live-run, and collapsing transcript items.
#[derive(Debug, Default)]
struct PaneMotion {
    conv_id: ConversationId,
    seen_segments: HashSet<String>,
    arrived_segments: HashMap<String, Arrival>,
    active_live: HashSet<String>,
    arrived_live: HashMap<String, Arrival>,
    had_live_text: bool,
    just_finished_live_text: bool,
    seen_live_calls: HashSet<String>,
    /// Call IDs and fallback step keys that ran live in this pane visit (used by `StayOpen`).
    ran_live_calls: HashSet<String>,
    seen_pending_shells: HashSet<u64>,
    /// Pending shell `task_id`s that ran live in this pane visit (used by `StayOpen`).
    ran_pending_shells: HashSet<u64>,
    live_batch: u8,
}

impl PaneMotion {
    fn reset_for(&mut self, conv_id: ConversationId) {
        self.conv_id = conv_id;
        self.seen_segments.clear();
        self.arrived_segments.clear();
        self.active_live.clear();
        self.arrived_live.clear();
        self.had_live_text = false;
        self.just_finished_live_text = false;
        self.seen_live_calls.clear();
        self.ran_live_calls.clear();
        self.seen_pending_shells.clear();
        self.ran_pending_shells.clear();
        self.live_batch = 0;
    }

    fn next_live_stagger(&mut self) -> u8 {
        let idx = self.live_batch.min(MAX_STAGGER_INDEX);
        self.live_batch = self.live_batch.saturating_add(1);
        idx
    }
}

/// Computes the half-open slice `start..end` of up to `VISIBLE_ENTRANCE_WINDOW` indices to animate
/// during a bulk open, session switch, or history page-in.
fn visible_window_range(
    len: usize,
    is_initial_open: bool,
    scroll_ratio: Option<f32>,
) -> std::ops::Range<usize> {
    if len <= VISIBLE_ENTRANCE_WINDOW {
        return 0..len;
    }
    if is_initial_open && let Some(ratio) = scroll_ratio {
        let clamped = ratio.clamp(0.0, 1.0);
        let center = (clamped * (len.saturating_sub(1)) as f32).round() as usize;
        let half = VISIBLE_ENTRANCE_WINDOW / 2;
        let start = center
            .saturating_sub(half)
            .min(len - VISIBLE_ENTRANCE_WINDOW);
        return start..(start + VISIBLE_ENTRANCE_WINDOW);
    }
    (len - VISIBLE_ENTRANCE_WINDOW)..len
}

/// Per-window transcript motion tracker stored behind a `Box` on [`DesktopState`].
#[derive(Debug, Default)]
pub(crate) struct TranscriptMotionState {
    panes: RefCell<HashMap<String, PaneMotion>>,
}

impl TranscriptMotionState {
    /// Clears all tracked panes (called on disconnect / server switch / scene reset).
    pub(crate) fn clear(&self) {
        self.panes.borrow_mut().clear();
    }

    /// Drops tracking for an unmounted pane so returning later starts fresh and animates cleanly.
    pub(crate) fn on_pane_unmount(&self, pane_key: &str) {
        self.panes.borrow_mut().remove(pane_key);
    }

    /// Synchronizes pane session identity and live/outer item arrivals at the start of
    /// `render_transcript_pane`.
    pub(crate) fn begin_pane_frame(
        &self,
        room: &RoomState,
        pane_key: &str,
        pending_shells: &[PendingShellRow],
        has_run_failure: bool,
        tool_calls: ToolCallsPref,
    ) {
        let conv_id = room.header.id;
        let hide_running_tools = tool_calls == ToolCallsPref::OnlyWhenFinished;
        let mut panes = self.panes.borrow_mut();
        let mut fresh_pane = false;
        let slot = panes.entry(pane_key.to_string()).or_insert_with(|| {
            fresh_pane = true;
            PaneMotion {
                conv_id,
                ..PaneMotion::default()
            }
        });
        if !fresh_pane && slot.conv_id != conv_id {
            slot.reset_for(conv_id);
            fresh_pane = true;
        }
        // On a fresh session open with committed segments above, offset live tail items slightly so
        // they cascade right behind the bottom rows instead of ahead of them.
        slot.live_batch =
            if fresh_pane && (!room.order.is_empty() || !room.history_entries.is_empty()) {
                2
            } else {
                0
            };

        // Collect all live/outer item keys currently visible on this frame.
        let mut current_live: Vec<(String, EntranceKind)> = Vec::new();
        let mut has_live_text = false;
        let mut paired_calls: HashSet<&str> = HashSet::new();
        for entry in room.entries.values() {
            if let ClientEntry::Assistant { blocks, .. } = entry {
                for b in blocks {
                    if let ClientBlock::ToolCall { id, .. } = b
                        && !id.is_empty()
                    {
                        paired_calls.insert(id.as_str());
                    }
                }
            }
        }

        for (idx, block) in room.live_blocks.iter().enumerate() {
            match block {
                ClientBlock::Thinking { .. } => {
                    current_live.push((format!("live-thought:{idx}"), EntranceKind::Step));
                }
                ClientBlock::Text { text } if !text.trim().is_empty() => {
                    has_live_text = true;
                    current_live.push((format!("live-text:{idx}"), EntranceKind::Item));
                }
                ClientBlock::ToolCall { id, .. } => {
                    if hide_running_tools {
                        continue;
                    }
                    let in_slots = room.live.tools.iter().any(|sl| sl.call_id == *id);
                    if !in_slots {
                        if !id.is_empty() {
                            slot.seen_live_calls.insert(id.clone());
                            slot.ran_live_calls.insert(id.clone());
                        }
                        let key = if id.is_empty() {
                            format!("live-tc:{idx}")
                        } else {
                            format!("live-tc:{id}")
                        };
                        current_live.push((key, EntranceKind::Step));
                    }
                }
                ClientBlock::Text { .. } | ClientBlock::Unknown => {}
            }
        }

        for (idx, tool_slot) in room.live.tools.iter().enumerate() {
            if !tool_slot.call_id.is_empty() && paired_calls.contains(tool_slot.call_id.as_str()) {
                continue;
            }
            let is_shell = tool_slot.task_id.is_some()
                && (tool_slot.name.eq_ignore_ascii_case("pocket.shell")
                    || tool_slot.name.eq_ignore_ascii_case("shell"));
            if is_shell {
                continue;
            }
            if hide_running_tools && !tool_slot.status.eq_ignore_ascii_case("waiting_approval") {
                continue;
            }
            let sid = if tool_slot.call_id.is_empty() {
                format!("slot-{idx}")
            } else {
                slot.seen_live_calls.insert(tool_slot.call_id.clone());
                slot.ran_live_calls.insert(tool_slot.call_id.clone());
                tool_slot.call_id.clone()
            };
            current_live.push((format!("live-slot:{sid}"), EntranceKind::Step));
        }

        if !hide_running_tools {
            for ps in pending_shells {
                slot.seen_pending_shells.insert(ps.task_id);
                slot.ran_pending_shells.insert(ps.task_id);
                current_live.push((format!("pend-shell:{}", ps.task_id), EntranceKind::Step));
            }
        }

        for (sid, sv) in &room.surfaces {
            if sv.call_id.is_empty() {
                current_live.push((format!("surface:{sid}"), EntranceKind::Item));
            }
        }

        for appr in &room.approvals {
            current_live.push((format!("appr:{}", appr.id), EntranceKind::Item));
        }

        if has_run_failure {
            current_live.push(("run-failure".to_string(), EntranceKind::Item));
        }

        if room.live.busy || !room.live.compactions.is_empty() {
            current_live.push(("live-tail".to_string(), EntranceKind::Step));
        }

        if fresh_pane {
            slot.had_live_text = has_live_text;
            slot.just_finished_live_text = false;
        } else {
            // Detect live streaming text -> finalized Assistant entry hand-off so the finalized
            // reply does not blink back to opacity 0 right after streaming finishes.
            if slot.had_live_text && !has_live_text {
                slot.just_finished_live_text = true;
            } else if has_live_text {
                slot.just_finished_live_text = false;
            }
            slot.had_live_text = has_live_text;
        }

        let mut next_active: HashSet<String> = HashSet::with_capacity(current_live.len());
        let live_window = visible_window_range(current_live.len(), fresh_pane, None);
        for (idx, (key, kind)) in current_live.into_iter().enumerate() {
            if !slot.active_live.contains(&key) && live_window.contains(&idx) {
                let stagger = slot.next_live_stagger();
                slot.arrived_live
                    .insert(key.clone(), Arrival { kind, stagger });
            }
            next_active.insert(key);
        }
        // Drop finished/removed transient live keys so the next turn's live block animates fresh.
        slot.arrived_live.retain(|k, _| next_active.contains(k));
        slot.active_live = next_active;
    }

    /// Synchronizes segment, history-row, activity-group, tool-step, and inline-card arrivals
    /// inside `render_transcript_segments_col` (called only when the memoized segment column
    /// rebuilds).
    ///
    /// `scroll_ratio` is `Some(0.0..=1.0)` when opening/switching to a session with a saved
    /// scrolled-up reading place, or `None` when opening at the bottom (default).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_segments(
        &self,
        room: &RoomState,
        pane_key: &str,
        history_rows: &[&ClientEntry],
        parts: &[TranscriptPart<'_>],
        skip_count: usize,
        scroll_ratio: Option<f32>,
        tool_calls: ToolCallsPref,
    ) {
        let conv_id = room.header.id;
        let mut panes = self.panes.borrow_mut();
        let slot = panes
            .entry(pane_key.to_string())
            .or_insert_with(|| PaneMotion {
                conv_id,
                ..PaneMotion::default()
            });
        if slot.conv_id != conv_id {
            slot.reset_for(conv_id);
        }

        let is_initial_open = slot.seen_segments.is_empty();
        let suppress_live_handoff_fade = tool_calls == ToolCallsPref::StayOpen;

        // Pass 1: collect newly unseen top-level rows (pre-compaction history rows + active parts)
        // in visual top-to-bottom order so bulk opens/switches/page-ins only animate the visible
        // window (<= VISIBLE_ENTRANCE_WINDOW) instead of creating O(n) tracks.
        let mut candidate_rows: Vec<(String, EntranceKind)> = Vec::new();
        let mut candidate_group_keys: HashSet<String> = HashSet::new();

        for hist_entry in history_rows {
            let key = entry_item_key(hist_entry.id());
            if !slot.seen_segments.insert(key.clone()) {
                continue;
            }
            let kind = match hist_entry {
                ClientEntry::User { .. } => EntranceKind::User,
                ClientEntry::ToolResult { .. } => EntranceKind::Step,
                _ => EntranceKind::Item,
            };
            candidate_rows.push((key, kind));
        }

        for part in parts.iter().skip(skip_count) {
            match part {
                TranscriptPart::Segment(TranscriptSegment::Entry(entry)) => {
                    let key = entry_item_key(entry.id());
                    if !slot.seen_segments.insert(key.clone()) {
                        continue;
                    }
                    // Suppress fade-from-0 when a pending `!` shell turns into its finished entry
                    // (in `OnlyWhenFinished` pending shells were never shown, so finished shells
                    // enter smoothly).
                    let handed_off_shell = matches!(
                        entry,
                        ClientEntry::Shell {
                            task_id: Some(tid),
                            ..
                        } if slot.seen_pending_shells.remove(tid)
                    );
                    if handed_off_shell && tool_calls != ToolCallsPref::OnlyWhenFinished {
                        continue;
                    }
                    // Suppress fade-from-0 when streaming live text hands off to a finalized reply.
                    if matches!(entry, ClientEntry::Assistant { .. })
                        && slot.just_finished_live_text
                    {
                        slot.just_finished_live_text = false;
                        continue;
                    }
                    let kind = match entry {
                        ClientEntry::User { .. } => EntranceKind::User,
                        ClientEntry::ToolResult { .. } => EntranceKind::Step,
                        _ => EntranceKind::Item,
                    };
                    candidate_rows.push((key, kind));
                }
                TranscriptPart::Reply { entry, blocks } => {
                    let key = reply_item_key(entry.id(), blocks.start);
                    if !slot.seen_segments.insert(key.clone()) {
                        continue;
                    }
                    if slot.just_finished_live_text {
                        slot.just_finished_live_text = false;
                        continue;
                    }
                    candidate_rows.push((key, EntranceKind::Item));
                }
                TranscriptPart::Segment(TranscriptSegment::ActivityGroup { id, items, .. }) => {
                    if activity_group_all_hidden(room, tool_calls, items) {
                        continue;
                    }
                    let grp_key = group_item_key(id);
                    if slot.seen_segments.insert(grp_key.clone()) {
                        // In `StayOpen`, when every tool call in a brand-new group was already
                        // rendered as a live tool slot/call, carry it straight into the open card
                        // with zero fade-from-0 blink.
                        let all_from_live = suppress_live_handoff_fade
                            && !items.is_empty()
                            && items.iter().all(|item| match item {
                                ActivityItem::Tool { call_id, .. } => {
                                    !call_id.is_empty() && slot.seen_live_calls.contains(*call_id)
                                }
                                _ => false,
                            });
                        if !all_from_live {
                            candidate_group_keys.insert(grp_key.clone());
                            candidate_rows.push((grp_key, EntranceKind::Item));
                        }
                    }
                }
            }
        }

        let row_window = visible_window_range(candidate_rows.len(), is_initial_open, scroll_ratio);
        let mut animated_groups: HashSet<String> = HashSet::new();
        let mut batch: u8 = 0;
        for (idx, (key, kind)) in candidate_rows.into_iter().enumerate() {
            if !row_window.contains(&idx) {
                continue;
            }
            if candidate_group_keys.contains(&key) {
                animated_groups.insert(key.clone());
            }
            let stagger = batch.min(MAX_STAGGER_INDEX);
            batch = batch.saturating_add(1);
            slot.arrived_segments.insert(key, Arrival { kind, stagger });
        }

        // Pass 2: track individual steps and inline cards inside ActivityGroups. When the enclosing
        // group container is already animating in this frame, mark its initial steps seen without
        // nesting a second opacity/offset ramp inside it.
        let mut step_candidates: Vec<(String, EntranceKind)> = Vec::new();
        for part in parts.iter().skip(skip_count) {
            let TranscriptPart::Segment(TranscriptSegment::ActivityGroup { id, items, .. }) = part
            else {
                continue;
            };
            if activity_group_all_hidden(room, tool_calls, items) {
                continue;
            }
            let grp_key = group_item_key(id);
            let group_animated = animated_groups.contains(&grp_key);
            let group_was_bulk_skipped = candidate_group_keys.contains(&grp_key) && !group_animated;

            for (item_idx, item) in items.iter().enumerate() {
                if is_hidden_running_tool(room, tool_calls, item) {
                    continue;
                }
                let (step_key, live_call_id) = match item {
                    ActivityItem::Thinking {
                        entry_id,
                        block_index,
                        ..
                    } => (thinking_step_key(*entry_id, *block_index), None),
                    ActivityItem::Tool {
                        entry_id,
                        call_id,
                        is_running,
                        ..
                    } => {
                        let sk = tool_step_key(*entry_id, item_idx, call_id);
                        if *is_running && tool_calls != ToolCallsPref::OnlyWhenFinished {
                            slot.ran_live_calls.insert(sk.clone());
                            if !call_id.is_empty() {
                                slot.ran_live_calls.insert((*call_id).to_string());
                            }
                        }
                        (sk, (!call_id.is_empty()).then_some(*call_id))
                    }
                    ActivityItem::OrphanToolResult { entry } => (orphan_tool_key(entry.id()), None),
                };

                if slot.seen_segments.insert(step_key.clone())
                    && !group_animated
                    && !group_was_bulk_skipped
                {
                    let handed_off =
                        live_call_id.is_some_and(|cid| slot.seen_live_calls.remove(cid));
                    if !(handed_off && suppress_live_handoff_fade) {
                        step_candidates.push((step_key, EntranceKind::Step));
                    }
                } else if let Some(cid) = live_call_id {
                    slot.seen_live_calls.remove(cid);
                }

                if let Some(art) = inline_artifact::published(item) {
                    let art_key = inline_artifact_key(&art.call_id);
                    if slot.seen_segments.insert(art_key.clone())
                        && !group_animated
                        && !group_was_bulk_skipped
                    {
                        step_candidates.push((art_key, EntranceKind::Item));
                    }
                } else if let ActivityItem::Tool {
                    call_id,
                    name,
                    is_error,
                    ..
                } = item
                    && *name == "ui"
                    && !*is_error
                    && let Some(surface) = room
                        .surfaces
                        .values()
                        .find(|sv| !sv.call_id.is_empty() && sv.call_id == *call_id)
                {
                    let surf_key = inline_surface_key(&surface.id);
                    if slot.seen_segments.insert(surf_key.clone())
                        && !group_animated
                        && !group_was_bulk_skipped
                    {
                        step_candidates.push((surf_key, EntranceKind::Item));
                    }
                }
            }
        }

        let step_window = visible_window_range(step_candidates.len(), false, None);
        for (idx, (key, kind)) in step_candidates.into_iter().enumerate() {
            if !step_window.contains(&idx) {
                continue;
            }
            let stagger = batch.min(MAX_STAGGER_INDEX);
            batch = batch.saturating_add(1);
            slot.arrived_segments.insert(key, Arrival { kind, stagger });
        }

        // Never carry a live-text handoff suppression past the frame whose segments were synced.
        slot.just_finished_live_text = false;
    }

    /// Whether a tool step ran live during this pane visit and should stay expanded on finish
    /// under [`ToolCallsPref::StayOpen`].
    pub(crate) fn should_stay_open_call(
        &self,
        pane_key: &str,
        call_id: &str,
        step_key: &str,
    ) -> bool {
        self.panes.borrow().get(pane_key).is_some_and(|slot| {
            (!call_id.is_empty() && slot.ran_live_calls.contains(call_id))
                || slot.ran_live_calls.contains(step_key)
        })
    }

    /// Whether a `!` shell entry ran as a pending shell row during this pane visit and should stay
    /// expanded on finish under [`ToolCallsPref::StayOpen`].
    pub(crate) fn should_stay_open_shell(&self, pane_key: &str, task_id: u64) -> bool {
        self.panes
            .borrow()
            .get(pane_key)
            .is_some_and(|slot| slot.ran_pending_shells.contains(&task_id))
    }

    /// Counts actively running tool calls in `room` (both unpaired `live.tools` slots and
    /// committed `ToolCall` blocks whose `ToolResult` has not arrived yet while the room is busy).
    pub(crate) fn active_running_tool_count(room: &RoomState) -> usize {
        let mut finished_call_ids: HashSet<&str> = HashSet::new();
        for entry in room.entries.values() {
            if let ClientEntry::ToolResult { call_id, .. } = entry
                && !call_id.is_empty()
            {
                finished_call_ids.insert(call_id.as_str());
            }
        }
        let mut running = 0usize;
        if room.live.busy {
            for entry in room.entries.values() {
                if let ClientEntry::Assistant { blocks, .. } = entry {
                    for b in blocks {
                        if let ClientBlock::ToolCall { id, .. } = b
                            && (id.is_empty() || !finished_call_ids.contains(id.as_str()))
                        {
                            running += 1;
                        }
                    }
                }
            }
        }
        for slot in &room.live.tools {
            let done = matches!(
                slot.status.trim().to_ascii_lowercase().as_str(),
                "done" | "ok" | "completed" | "error" | "failed" | "stopped"
            );
            if !done {
                running += 1;
            }
        }
        running
    }

    /// Looks up the arrival spec for a segment/step/inline-card item key, if it is animated.
    pub(crate) fn segment_arrival(&self, pane_key: &str, item_key: &str) -> Option<Arrival> {
        self.panes
            .borrow()
            .get(pane_key)
            .and_then(|slot| slot.arrived_segments.get(item_key).copied())
    }

    /// Looks up the arrival spec for a live/outer item key, if it is animated.
    pub(crate) fn live_arrival(&self, pane_key: &str, item_key: &str) -> Option<Arrival> {
        self.panes
            .borrow()
            .get(pane_key)
            .and_then(|slot| slot.arrived_live.get(item_key).copied())
    }
}

pub(crate) fn entry_item_key(eid: u64) -> String {
    format!("entry:{eid}")
}

pub(crate) fn reply_item_key(eid: u64, block_start: usize) -> String {
    format!("reply:{eid}:{block_start}")
}

pub(crate) fn group_item_key(group_id: &str) -> String {
    format!("grp:{group_id}")
}

pub(crate) fn thinking_step_key(entry_id: u64, block_index: usize) -> String {
    format!("thought:{entry_id}:{block_index}")
}

pub(crate) fn tool_step_key(entry_id: u64, item_idx: usize, call_id: &str) -> String {
    if call_id.is_empty() {
        format!("tool:{entry_id}:{item_idx}")
    } else {
        format!("tool:{call_id}")
    }
}

pub(crate) fn orphan_tool_key(entry_id: u64) -> String {
    format!("orphan-tool:{entry_id}")
}

pub(crate) fn inline_artifact_key(call_id: &str) -> String {
    format!("iart:{call_id}")
}

pub(crate) fn inline_surface_key(surface_id: &str) -> String {
    format!("isurf:{surface_id}")
}

/// Attaches the entrance [`Sequence`] to `el` when `arrival` is `Some` and motion is enabled.
///
/// Always disables Rune's implicit default 300 ms `Transition::opacity()` (and 180 ms
/// `REDUCED_FADE`) on the element and its mounting subtree via `Transition::none()` +
/// `mount_whole()`, so our [`Sequence`] never doubles with an implicit fade and Reduced motion /
/// offscreen items land immediately with zero wakes — while later nested entrances and tool-body
/// growth inside the already-mounted element continue to animate normally.
pub(crate) fn apply_entrance(el: El, s: &DesktopState, arrival: Option<Arrival>) -> El {
    let el = el.transition(Transition::none()).mount_whole();
    if is_reduced(s) {
        return el;
    }
    match arrival {
        Some(arr) => el.sequence(arr.sequence_for(is_fluid(s))),
        None => el,
    }
}

/// Convenience helper for segment/step/inline-card items.
pub(crate) fn with_segment_entrance(
    el: El,
    s: &DesktopState,
    pane_key: &str,
    item_key: &str,
) -> El {
    let arrival = (!is_reduced(s))
        .then(|| s.transcript_motion.segment_arrival(pane_key, item_key))
        .flatten();
    apply_entrance(el, s, arrival)
}

/// Convenience helper for live/outer items (live blocks, live tool slots, pending shells,
/// approvals, ask cards, unanchored surfaces, run failure).
pub(crate) fn with_live_entrance(el: El, s: &DesktopState, pane_key: &str, item_key: &str) -> El {
    let arrival = (!is_reduced(s))
        .then(|| s.transcript_motion.live_arrival(pane_key, item_key))
        .flatten();
    apply_entrance(el, s, arrival)
}
