//! Transcript entrance and tool-body expansion motion.
//!
//! Uses Rune's renderer-owned one-shot [`Sequence`] tracks for new transcript item entrances and
//! [`El::growth`] / [`El::fold_glide`] for smooth tool-body height transitions:
//!
//! - **Zero per-frame view rebuilds**: active entrance tracks step inside Rune's `Runtime::frame`
//!   paint/scene pass (O(items animating)), never rebuilding `render_transcript_pane` or relayouting
//!   the transcript. Once a finite [`Sequence`] completes, `LoopTrack::active` becomes `false` and
//!   Rune arms no further wake.
//! - **Pinned-scroll stability**: entrances animate visual `opacity` and `translate` (`prop::OFFSET`)
//!   without altering Taffy layout height, so `ScrollSpec { stick_bottom: true }` lands once on the
//!   true layout bottom with no jitter or bounce. Tool-body height glides propagate through Rune's
//!   nested growth deficits to `stick_bottom`.
//! - **History and updates stay calm**: items present when a session opens, switches, reloads,
//!   reconnects (`full_view_rev` changes), or pages earlier history (`entry_id < baseline_max_entry_id`)
//!   never attach a [`Sequence`]. Streaming text deltas and status updates keep the same element key
//!   and identical [`Sequence`] spec, so Rune's `LoopTrack` never restarts.
//! - **Motion preference**: follows `App::motion` (`Auto` -> OS reduced motion, `Full` -> always
//!   animate, `Reduced` -> final state immediately with no track and no wake).
//!
//! Timings and curves mirror Pi Pocket Web (`web/style.css:291,296,327,618,2295`):
//! - `--ease-out`: `cubic-bezier(0.23, 1, 0.32, 1)` (`easeOutQuint`)
//! - `--t-fade`: `175ms` (standard item entrance: `180 ms`, compact step: `160 ms`, user prompt: `200 ms`)
//! - `--stagger`: `24ms` (bounded to at most 3 steps = `72 ms` for simultaneous arrivals)

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ClientBlock, ClientEntry, ConversationId};
use pp_state::{ActivityItem, MotionPref, RoomState, TranscriptPart, TranscriptSegment};
use rune::{Beat, Easing, El, GrowthSpec, Sequence, Spring, StreamEdge, Transition, edge};

use crate::app_state::DesktopState;

use super::inline_artifact;
use super::shell::PendingShellRow;

/// Crisp native ease-out curve (`cubic-bezier(0.16, 0.50, 0.40, 1.0)`): starts briskly and
/// decelerates smoothly across the full 180–200 ms entrance so both opacity and vertical rise
/// remain clearly visible through 60–90 ms before settling cleanly with zero bounce.
pub(crate) const WEB_EASE_OUT: Easing = Easing::cubic(0.16, 0.50, 0.40, 1.0);

/// Duration of a standard transcript item entrance (seconds; web `--t-fade` is `175ms`).
pub(crate) const ITEM_ENTER_SECS: f64 = 0.18;

/// Duration of a newly sent user prompt entrance (seconds; snappier native tuning of web `@keyframes sent`).
pub(crate) const USER_ENTER_SECS: f64 = 0.20;

/// Duration of a compact tool/thinking step entrance (seconds).
pub(crate) const STEP_ENTER_SECS: f64 = 0.18;

/// Stagger step between simultaneous arrivals in one frame (seconds; web `--stagger` is `24ms`).
pub(crate) const STAGGER_SECS: f64 = 0.024;

/// Maximum stagger index so a burst of arrivals stays brisk (`<= 72 ms` delay).
const MAX_STAGGER_INDEX: u8 = 3;

/// Critically damped (bounce 0) spring for smooth tool-card body height expansion (seconds).
pub(crate) const TOOL_BODY_SPRING: Spring = Spring::new(0.18, 0.0);

/// Standard item entrance: opacity `0 -> 1` and subtle `+10 pt -> 0` rise (`web/style.css:618` `rise-in`).
const ITEM_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 10.0),
    Beat::new(ITEM_ENTER_SECS)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .easing(WEB_EASE_OUT),
];

/// User prompt entrance: opacity `0 -> 1` and `+12 pt -> 0` tactile rise (`web/style.css:2295` `sent`).
const USER_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 12.0),
    Beat::new(USER_ENTER_SECS)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .easing(WEB_EASE_OUT),
];

/// Compact step entrance: opacity `0 -> 1` and `+8 pt -> 0` rise.
const STEP_ENTER_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 8.0),
    Beat::new(STEP_ENTER_SECS)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .easing(WEB_EASE_OUT),
];

thread_local! {
    /// Latest OS reduced-motion setting sampled in `ui::render_root`.
    static SYSTEM_REDUCED: Cell<bool> = const { Cell::new(false) };
}

/// Records the host OS reduced-motion preference for this frame (`ui::render_root`).
pub(crate) fn follow_system_reduced_motion(reduced: bool) {
    SYSTEM_REDUCED.set(reduced);
}

/// Effective reduced-motion state combining `App::motion` and OS reduced-motion:
/// - `Reduced`: always true (no animations, no wakes)
/// - `Full`: always false (animate even if OS prefers reduced motion)
/// - `Auto`: follows OS reduced-motion
pub(crate) fn is_reduced(s: &DesktopState) -> bool {
    match s.app.motion {
        MotionPref::Reduced => true,
        MotionPref::Full => false,
        MotionPref::Auto => SYSTEM_REDUCED.get(),
    }
}

/// Growth spec for tool cards whose body expands smoothly without overshooting or text line-lag.
pub(crate) const fn tool_card_growth() -> GrowthSpec {
    GrowthSpec {
        spring: TOOL_BODY_SPRING,
        edge: StreamEdge {
            clip: true,
            mask_max: 0.0,
            line_lag: false,
            ..edge::NO_MASK
        },
    }
}

/// Entrance profile for a newly arrived transcript item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum EntranceKind {
    /// Assistant reply, activity group, approval, ask card, inline artifact, divider, surface, live text.
    Item,
    /// User message card.
    User,
    /// Nested tool step, thinking step, live tool call/slot, pending shell.
    Step,
}

/// Immutable arrival spec attached to a live-arrived item key for the current pane visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Arrival {
    pub(crate) kind: EntranceKind,
    pub(crate) stagger: u8,
}

impl Arrival {
    /// Builds the Rune one-shot [`Sequence`] for this arrival.
    ///
    /// Uses `Hold` mode (the default) rather than `.release()` so staggered items hold opacity 0
    /// during their brief delay instead of flashing at opacity 1 before fading in; the final beat
    /// is identity `(opacity: 1.0, translate: [0, 0], scale: 1.0, rotate: 0.0)`.
    pub(crate) fn sequence(self) -> Sequence {
        let beats = match self.kind {
            EntranceKind::Item => ITEM_ENTER_BEATS,
            EntranceKind::User => USER_ENTER_BEATS,
            EntranceKind::Step => STEP_ENTER_BEATS,
        };
        let delay = f64::from(self.stagger.min(MAX_STAGGER_INDEX)) * STAGGER_SECS;
        if delay > 0.0 {
            Sequence::new(beats).delay(delay)
        } else {
            Sequence::new(beats)
        }
    }
}

/// Per-pane tracking of settled vs. live-arrived transcript items.
#[derive(Debug, Default)]
struct PaneMotion {
    conv_id: ConversationId,
    full_view_rev: u64,
    segments_seeded: bool,
    baseline_max_entry_id: u64,
    seen_segments: HashSet<String>,
    arrived_segments: HashMap<String, Arrival>,
    active_live: HashSet<String>,
    arrived_live: HashMap<String, Arrival>,
    had_live_text: bool,
    just_finished_live_text: bool,
    seen_live_calls: HashSet<String>,
    seen_pending_shells: HashSet<u64>,
    frame_batch: u8,
}

impl PaneMotion {
    fn reset_for(&mut self, conv_id: ConversationId, full_view_rev: u64) {
        self.conv_id = conv_id;
        self.full_view_rev = full_view_rev;
        self.segments_seeded = false;
        self.baseline_max_entry_id = 0;
        self.seen_segments.clear();
        self.arrived_segments.clear();
        self.active_live.clear();
        self.arrived_live.clear();
        self.had_live_text = false;
        self.just_finished_live_text = false;
        self.seen_live_calls.clear();
        self.seen_pending_shells.clear();
        self.frame_batch = 0;
    }

    fn next_stagger(&mut self) -> u8 {
        let idx = self.frame_batch.min(MAX_STAGGER_INDEX);
        self.frame_batch = self.frame_batch.saturating_add(1);
        idx
    }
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

    /// Drops tracking for an unmounted pane so returning later starts fresh with no replay.
    pub(crate) fn on_pane_unmount(&self, pane_key: &str) {
        self.panes.borrow_mut().remove(pane_key);
    }

    /// Synchronizes pane baseline and live/outer item arrivals at the start of `render_transcript_pane`.
    pub(crate) fn begin_pane_frame(
        &self,
        room: &RoomState,
        pane_key: &str,
        pending_shells: &[PendingShellRow],
        has_run_failure: bool,
    ) {
        let conv_id = room.header.id;
        let full_view_rev = room.full_view_rev;
        let mut panes = self.panes.borrow_mut();
        let mut fresh_pane = false;
        let slot = panes.entry(pane_key.to_string()).or_insert_with(|| {
            fresh_pane = true;
            PaneMotion {
                conv_id,
                full_view_rev,
                ..PaneMotion::default()
            }
        });
        if !fresh_pane && (slot.conv_id != conv_id || slot.full_view_rev != full_view_rev) {
            slot.reset_for(conv_id, full_view_rev);
            fresh_pane = true;
        }
        slot.frame_batch = 0;

        // Collect all live/outer item keys currently present on this frame.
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
                    let in_slots = room.live.tools.iter().any(|sl| sl.call_id == *id);
                    if !in_slots {
                        if !id.is_empty() {
                            slot.seen_live_calls.insert(id.clone());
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
            let sid = if tool_slot.call_id.is_empty() {
                format!("slot-{idx}")
            } else {
                slot.seen_live_calls.insert(tool_slot.call_id.clone());
                tool_slot.call_id.clone()
            };
            current_live.push((format!("live-slot:{sid}"), EntranceKind::Step));
        }

        for ps in pending_shells {
            slot.seen_pending_shells.insert(ps.task_id);
            current_live.push((format!("pend-shell:{}", ps.task_id), EntranceKind::Step));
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

        if fresh_pane {
            // An opened empty session renders `render_empty_state` instead of `sync_segments`;
            // mark segments seeded at baseline 0 so the very first incoming message animates in
            // (a later full View with loaded history bumps `full_view_rev` and re-seeds calmly).
            if room.order.is_empty() && room.history_entries.is_empty() {
                slot.segments_seeded = true;
                slot.baseline_max_entry_id = 0;
            }
            slot.had_live_text = has_live_text;
            slot.just_finished_live_text = false;
            for (k, _) in current_live {
                slot.active_live.insert(k);
            }
            return;
        }

        // Detect live streaming text -> finalized Assistant entry hand-off so the finalized
        // reply does not blink back to opacity 0 right after streaming finishes.
        if slot.had_live_text && !has_live_text {
            slot.just_finished_live_text = true;
        } else if has_live_text {
            slot.just_finished_live_text = false;
        }
        slot.had_live_text = has_live_text;

        let mut next_active: HashSet<String> = HashSet::with_capacity(current_live.len());
        for (key, kind) in current_live {
            if !slot.active_live.contains(&key) {
                let stagger = slot.next_stagger();
                slot.arrived_live
                    .insert(key.clone(), Arrival { kind, stagger });
            }
            next_active.insert(key);
        }
        // Drop finished/removed transient live keys so the next turn's live block animates fresh.
        slot.arrived_live.retain(|k, _| next_active.contains(k));
        slot.active_live = next_active;
    }

    /// Synchronizes segment, activity-group, tool-step, and inline-card arrivals inside
    /// `render_transcript_segments_col` (called only when the memoized segment column rebuilds).
    pub(crate) fn sync_segments(
        &self,
        room: &RoomState,
        pane_key: &str,
        parts: &[TranscriptPart<'_>],
        skip_count: usize,
    ) {
        let conv_id = room.header.id;
        let full_view_rev = room.full_view_rev;
        let mut panes = self.panes.borrow_mut();
        let slot = panes
            .entry(pane_key.to_string())
            .or_insert_with(|| PaneMotion {
                conv_id,
                full_view_rev,
                ..PaneMotion::default()
            });
        if slot.conv_id != conv_id || slot.full_view_rev != full_view_rev {
            slot.reset_for(conv_id, full_view_rev);
        }

        let seeding = !slot.segments_seeded;
        if seeding {
            slot.segments_seeded = true;
            slot.baseline_max_entry_id = room.order.iter().copied().max().unwrap_or(0);
        }

        let baseline = slot.baseline_max_entry_id;

        for part in parts.iter().skip(skip_count) {
            match part {
                TranscriptPart::Segment(TranscriptSegment::Entry(entry)) => {
                    let eid = entry.id();
                    let key = entry_item_key(eid);
                    if !slot.seen_segments.insert(key.clone()) {
                        continue;
                    }
                    if seeding || eid < baseline {
                        continue;
                    }
                    // Suppress fade-from-0 when a pending `!` shell turns into its finished entry.
                    let handed_off_shell = matches!(
                        entry,
                        ClientEntry::Shell {
                            task_id: Some(tid),
                            ..
                        } if slot.seen_pending_shells.remove(tid)
                    );
                    if handed_off_shell {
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
                    let stagger = slot.next_stagger();
                    slot.arrived_segments.insert(key, Arrival { kind, stagger });
                }
                TranscriptPart::Reply { entry, blocks } => {
                    let eid = entry.id();
                    let key = reply_item_key(eid, blocks.start);
                    if !slot.seen_segments.insert(key.clone()) {
                        continue;
                    }
                    if seeding || eid < baseline {
                        continue;
                    }
                    if slot.just_finished_live_text {
                        slot.just_finished_live_text = false;
                        continue;
                    }
                    let stagger = slot.next_stagger();
                    slot.arrived_segments.insert(
                        key,
                        Arrival {
                            kind: EntranceKind::Item,
                            stagger,
                        },
                    );
                }
                TranscriptPart::Segment(TranscriptSegment::ActivityGroup { id, items, .. }) => {
                    let grp_key = group_item_key(id);
                    let group_entry_id = activity_group_max_entry_id(items);
                    let group_is_new = slot.seen_segments.insert(grp_key.clone());

                    let mut group_animated = false;
                    if group_is_new && !seeding && group_entry_id >= baseline {
                        // If every tool call in this brand-new group was already rendered as a
                        // live tool slot/call, skip re-fading the group container.
                        let all_from_live = !items.is_empty()
                            && items.iter().all(|item| match item {
                                ActivityItem::Tool { call_id, .. } => {
                                    !call_id.is_empty() && slot.seen_live_calls.contains(*call_id)
                                }
                                _ => false,
                            });
                        if !all_from_live {
                            let stagger = slot.next_stagger();
                            slot.arrived_segments.insert(
                                grp_key,
                                Arrival {
                                    kind: EntranceKind::Item,
                                    stagger,
                                },
                            );
                            group_animated = true;
                        }
                    }

                    // Track individual steps and inline cards inside the group. When the enclosing
                    // group container is already animating in this frame, mark its initial steps
                    // seen without nesting a second opacity/offset ramp inside it.
                    for (item_idx, item) in items.iter().enumerate() {
                        let (step_key, item_eid, live_call_id) = match item {
                            ActivityItem::Thinking {
                                entry_id,
                                block_index,
                                ..
                            } => (thinking_step_key(*entry_id, *block_index), *entry_id, None),
                            ActivityItem::Tool {
                                entry_id, call_id, ..
                            } => (
                                tool_step_key(*entry_id, item_idx, call_id),
                                *entry_id,
                                (!call_id.is_empty()).then_some(*call_id),
                            ),
                            ActivityItem::OrphanToolResult { entry } => {
                                (orphan_tool_key(entry.id()), entry.id(), None)
                            }
                        };

                        if slot.seen_segments.insert(step_key.clone())
                            && !seeding
                            && !group_animated
                            && item_eid >= baseline
                        {
                            let handed_off =
                                live_call_id.is_some_and(|cid| slot.seen_live_calls.remove(cid));
                            if !handed_off {
                                let stagger = slot.next_stagger();
                                slot.arrived_segments.insert(
                                    step_key,
                                    Arrival {
                                        kind: EntranceKind::Step,
                                        stagger,
                                    },
                                );
                            }
                        } else if let Some(cid) = live_call_id {
                            slot.seen_live_calls.remove(cid);
                        }

                        if let Some(art) = inline_artifact::published(item) {
                            let art_key = inline_artifact_key(&art.call_id);
                            if slot.seen_segments.insert(art_key.clone())
                                && !seeding
                                && !group_animated
                                && item_eid >= baseline
                            {
                                let stagger = slot.next_stagger();
                                slot.arrived_segments.insert(
                                    art_key,
                                    Arrival {
                                        kind: EntranceKind::Item,
                                        stagger,
                                    },
                                );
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
                                && !seeding
                                && !group_animated
                                && item_eid >= baseline
                            {
                                let stagger = slot.next_stagger();
                                slot.arrived_segments.insert(
                                    surf_key,
                                    Arrival {
                                        kind: EntranceKind::Item,
                                        stagger,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
        // Never carry a live-text handoff suppression past the frame whose segments were synced.
        slot.just_finished_live_text = false;
    }

    /// Looks up the arrival spec for a segment/step/inline-card item key, if it arrived live.
    pub(crate) fn segment_arrival(&self, pane_key: &str, item_key: &str) -> Option<Arrival> {
        self.panes
            .borrow()
            .get(pane_key)
            .and_then(|slot| slot.arrived_segments.get(item_key).copied())
    }

    /// Looks up the arrival spec for a live/outer item key, if it arrived live.
    pub(crate) fn live_arrival(&self, pane_key: &str, item_key: &str) -> Option<Arrival> {
        self.panes
            .borrow()
            .get(pane_key)
            .and_then(|slot| slot.arrived_live.get(item_key).copied())
    }
}

fn activity_group_max_entry_id(items: &[ActivityItem<'_>]) -> u64 {
    items
        .iter()
        .map(|item| match item {
            ActivityItem::Thinking { entry_id, .. } => *entry_id,
            ActivityItem::Tool {
                entry_id, result, ..
            } => result.map_or(*entry_id, |r| (*entry_id).max(r.id())),
            ActivityItem::OrphanToolResult { entry } => entry.id(),
        })
        .max()
        .unwrap_or(0)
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
/// settled items land immediately with zero wakes — while later nested entrances and tool-body
/// growth inside the already-mounted element continue to animate normally.
pub(crate) fn apply_entrance(el: El, s: &DesktopState, arrival: Option<Arrival>) -> El {
    let el = el.transition(Transition::none()).mount_whole();
    if is_reduced(s) {
        return el;
    }
    match arrival {
        Some(arr) => el.sequence(arr.sequence()),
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
