mod activity;
mod agent_cards;
mod approvals;
mod ask;
mod assistant;
mod dividers;
mod entry;
mod inline_artifact;
mod live;
pub(crate) mod motion;
#[cfg(test)]
mod motion_tests;
mod shell;
#[cfg(test)]
mod t51_tests;
mod tools;
mod user;
mod util;
mod wells;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use pp_protocol::types::{ApprovalRequest, ClientBlock, ClientEntry, ConversationId};
use pp_state::{
    ActivityItem, ColumnWidth, Density, EARLIER_CONTEXT_ROWS, RoomState, TranscriptPart,
    TranscriptSegment, build_transcript_parts, earlier_anchor, folder_color_hex, loaded_from,
};
use rune::{Cursor, El, IntersectionSpec, ScrollSpec, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32, mix};
use crate::ui::icons;
use crate::worker::BackendCommand;

use self::activity::render_activity_group;
use self::approvals::render_approval_card;
use self::assistant::render_assistant_entry;
use self::dividers::render_static_divider;
use self::entry::render_entry;
use self::live::render_live_section;
pub(crate) use self::tools::{extract_tool_subject, friendly_tool_label};
use self::user::parse_attached_image_lines;
use self::util::folder_basename;

/// Where a transcript pane's view is: far from its bottom, whether its approvals are in view,
/// and whether new rows came while the person read higher up. `DesktopState::pane_scroll` keeps
/// one for each pane key (X-99).
#[derive(Debug, Clone, Default)]
pub(crate) struct PaneScrollState {
    pub(crate) conv_id: ConversationId,
    pub(crate) far_from_bottom: bool,
    pub(crate) approvals_in_view: Option<bool>,
    pub(crate) seen_last_entry_id: Option<u64>,
    pub(crate) seen_order_len: usize,
    pub(crate) new_while_away: bool,
}

/// How long a started `!` command's row may wait for its entry: past the server's limit for a
/// command, something went wrong (web `PENDING_MS`, 11 minutes).
pub(crate) const PENDING_SHELL_SECS: f64 = 11.0 * 60.0;

/// A `!` command this window started that has no entry yet (X-119, web `pendingShells`).
/// `server` is the normalized address of the server it ran on; `at_secs` is the frame clock.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StartedShell {
    pub(crate) conv_id: ConversationId,
    pub(crate) task_id: u64,
    pub(crate) command: String,
    pub(crate) server: String,
    pub(crate) at_secs: f64,
}

impl StartedShell {
    pub(crate) fn is_fresh(&self, now_secs: f64) -> bool {
        now_secs - self.at_secs < PENDING_SHELL_SECS
    }
}

/// The frame clock's whole second while the room runs a turn, else `None` (X-127). Memo keys of
/// rows that show a live time take it, so they draw again each second of a turn only.
pub(crate) fn live_memo_second(s: &DesktopState, room: &RoomState) -> Option<i64> {
    (room.is_busy() && s.now_secs.is_finite()).then(|| s.now_secs.floor() as i64)
}

/// A session's saved reading place in `primary-scroll` when the reader left it above its bottom
/// (X-145, web `transcriptPlace`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SavedScrollPlace {
    pub(crate) offset_y: f64,
    pub(crate) scroll_ratio: f32,
    pub(crate) far_from_bottom: bool,
    pub(crate) transcript_limit: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct PrimaryScrollSample {
    conv_id: Option<ConversationId>,
    offset_y: f32,
    max_y: f32,
    viewport_h: f32,
    valid: bool,
}

/// Per-window scroll-place memory for `primary-scroll` (X-145, T-53).
///
/// Tracks which session `primary-scroll` last showed, remembers the reading offset when the person
/// leaves a session scrolled above its bottom, and restores that place (or opens at the bottom for
/// an unseen / at-bottom session) on return.
#[derive(Debug, Default)]
pub(crate) struct TranscriptScrollPlaces {
    active_session: Option<ConversationId>,
    pending_restore: Option<ConversationId>,
    saved: HashMap<ConversationId, SavedScrollPlace>,
    live_sample: Rc<Cell<PrimaryScrollSample>>,
    drawn_conv: Rc<Cell<Option<ConversationId>>>,
    drawn_limit: Cell<usize>,
}

impl TranscriptScrollPlaces {
    pub(crate) fn clear(&mut self) {
        self.active_session = None;
        self.pending_restore = None;
        self.saved.clear();
        self.live_sample.set(PrimaryScrollSample::default());
        self.drawn_conv.set(None);
        self.drawn_limit.set(0);
    }

    pub(crate) fn note_drawn(&self, conv_id: ConversationId, transcript_limit: usize) {
        self.drawn_conv.set(Some(conv_id));
        self.drawn_limit.set(transcript_limit);
    }

    pub(crate) fn saved_far_from_bottom(&self, conv_id: ConversationId) -> bool {
        self.saved
            .get(&conv_id)
            .is_some_and(|place| place.far_from_bottom)
    }

    pub(crate) fn saved_scroll_ratio(&self, conv_id: ConversationId) -> Option<f32> {
        self.saved
            .get(&conv_id)
            .filter(|place| place.far_from_bottom)
            .map(|place| place.scroll_ratio)
    }

    pub(crate) fn clear_saved_for(&mut self, conv_id: Option<ConversationId>) {
        if let Some(cid) = conv_id {
            self.saved.remove(&cid);
        }
        self.live_sample.set(PrimaryScrollSample::default());
    }

    fn save_current_if_for(
        &mut self,
        prev_id: ConversationId,
        primary_pane: Option<&PaneScrollState>,
    ) {
        let sample = self.live_sample.get();
        if !sample.valid || sample.conv_id != Some(prev_id) {
            return;
        }
        let max_y = sample.max_y.max(0.0);
        let offset_y = sample.offset_y.clamp(0.0, max_y);
        let dist_from_bottom = (max_y - offset_y).max(0.0);
        // Content fits in the viewport, or the reader was at the bottom -> open at bottom next time.
        if max_y <= 1.0 || dist_from_bottom <= 2.0 {
            self.saved.remove(&prev_id);
        } else {
            let far_from_bottom = primary_pane
                .filter(|pane| pane.conv_id == prev_id)
                .map(|pane| pane.far_from_bottom)
                .unwrap_or_else(|| dist_from_bottom > sample.viewport_h.max(0.0));
            self.saved.insert(
                prev_id,
                SavedScrollPlace {
                    offset_y: f64::from(offset_y),
                    scroll_ratio: if max_y > 0.0 {
                        (offset_y / max_y).clamp(0.0, 1.0)
                    } else {
                        1.0
                    },
                    far_from_bottom,
                    transcript_limit: self.drawn_limit.get(),
                },
            );
        }
    }

    fn on_primary_unmount(
        &mut self,
        active_session: Option<ConversationId>,
        primary_pane: Option<&PaneScrollState>,
    ) {
        if let Some(cid) = active_session {
            self.save_current_if_for(cid, primary_pane);
            self.live_sample.set(PrimaryScrollSample::default());
            self.drawn_conv.set(None);
            self.pending_restore = Some(cid);
        } else {
            self.live_sample.set(PrimaryScrollSample::default());
            self.drawn_conv.set(None);
        }
    }
}

/// Saves the outgoing session's reading place and restores the incoming session's place (or opens
/// at its bottom when unseen or left at the bottom, X-145, T-53). Never takes keyboard focus.
pub(crate) fn primary_session_switched(s: &mut DesktopState, tx: &mut Tx) -> bool {
    let now = s.app.active_session;
    let prev = s.transcript_places.active_session;
    if prev != now {
        if let Some(prev_id) = prev {
            let primary_pane = s.pane_scroll.get_mut().get("primary").cloned();
            s.transcript_places
                .save_current_if_for(prev_id, primary_pane.as_ref());
        }
        s.transcript_places.active_session = now;
        s.transcript_places
            .live_sample
            .set(PrimaryScrollSample::default());
        s.transcript_places.drawn_conv.set(None);
        s.transcript_places.pending_restore = now;
    }

    let Some(target) = s.transcript_places.pending_restore else {
        return false;
    };
    if s.app.active_session != Some(target) {
        s.transcript_places.pending_restore = None;
        return false;
    }
    let room_ready = s.workspace_board.is_none()
        && s.app
            .rooms
            .get(&target)
            .is_some_and(|room| room.missing.is_none());
    if !room_ready {
        return false;
    }

    s.transcript_places.pending_restore = None;

    if s.scroll_to_entry_id.is_some() {
        return false;
    }

    if let Some(place) = s.transcript_places.saved.get(&target).copied() {
        if place.transcript_limit > s.transcript_limit {
            s.transcript_limit = place.transcript_limit;
        }
        tx.release_stick_bottom("primary-scroll");
        tx.scroll_to_instant_f64("primary-scroll", 0.0, place.offset_y);
    } else {
        tx.scroll_to_bottom_instant("primary-scroll");
    }
    true
}

#[derive(Clone, Copy)]
pub(crate) struct TranscriptMetrics {
    pub(crate) turn_gap: f32,
    pub(crate) block_gap: f32,
    pub(crate) pad_x: f32,
    pub(crate) pad_y: f32,
    pub(crate) card_pad: f32,
}

impl TranscriptMetrics {
    fn from_density(density: Density) -> Self {
        match density {
            Density::Comfortable => Self {
                turn_gap: 18.0,
                block_gap: 10.0,
                pad_x: 24.0,
                pad_y: 20.0,
                card_pad: 14.0,
            },
            Density::Compact => Self {
                turn_gap: 13.0,
                block_gap: 7.0,
                pad_x: 20.0,
                pad_y: 14.0,
                card_pad: 11.0,
            },
            Density::Tight => Self {
                turn_gap: 9.0,
                block_gap: 5.0,
                pad_x: 16.0,
                pad_y: 10.0,
                card_pad: 9.0,
            },
        }
    }
}

/// Renders the scrollable conversation transcript, collapsible activity timelines,
/// GPU-accelerated Markdown, ANSI terminal output, live streaming state, rich agent/task
/// cards, inline images, AskCard forms, and Lancet Guard approval cards.
pub fn render_transcript_pane(s: &DesktopState, room: &RoomState, pane_key: &str, k: &Kit) -> El {
    let t = *k.ext::<PocketTokens>();
    let metrics = TranscriptMetrics::from_density(s.app.density);
    let conv_id = room.header.id;

    if let Some(missing) = room.missing.as_deref() {
        return render_missing_state(missing, conv_id, pane_key, k, &t);
    }

    if pane_key == "primary" && s.session_hold.holding == Some(conv_id) {
        return render_holding_updates_state(conv_id, pane_key, k, &t);
    }

    if pane_key == "primary" {
        s.transcript_places.note_drawn(conv_id, s.transcript_limit);
    }

    let mut outer_content = col()
        .key(format!("{pane_key}-col"))
        .w_full()
        .min_w(0.0)
        .px(metrics.pad_x)
        .pt(metrics.pad_y.max(16.0))
        .pb(metrics.pad_y)
        .transition(rune::Transition::none());

    outer_content = match s.app.column_width {
        ColumnWidth::Comfortable => outer_content.max_w(860.0),
        ColumnWidth::Wide => outer_content.max_w(1200.0),
        ColumnWidth::Full => outer_content,
    };

    // Scope session rows under a `conv_id`-keyed container so switching sessions unmounts the
    // outgoing transcript cleanly with zero colliding layout reflow springs and mounts the
    // incoming session cleanly while its visible rows play their entrance `Sequence`s.
    let mut content = col()
        .key(format!("{pane_key}-conv-{conv_id}"))
        .w_full()
        .min_w(0.0)
        .gap(metrics.turn_gap)
        .transition(rune::Transition::none())
        .mount_whole();

    if let Some(fork) = &room.header.forked_from {
        content = content.child(render_fork_banner(s, fork.id, pane_key, k, &t));
    }

    if let Some(reason) = room
        .workspace_unavailable
        .as_deref()
        .filter(|r| !r.trim().is_empty())
    {
        content = content.child(render_workspace_warning(reason, pane_key, k, &t));
    }

    let pending_shells = shell::pending_shells_for_room(s, room);
    let run_failure = active_run_failure(s, room);
    s.transcript_motion.begin_pane_frame(
        room,
        pane_key,
        &pending_shells,
        run_failure.is_some(),
        s.app.tool_calls,
    );
    let pending_shells_el =
        shell::render_pending_shells_rows(s, room, &pending_shells, pane_key, k, &t);
    let has_live = !room.live_blocks.is_empty()
        || !room.live.tools.is_empty()
        || room.live.busy
        || !room.live.compactions.is_empty()
        || room.live.limit.is_some()
        || pending_shells_el.is_some();

    if room.order.is_empty() && room.history_entries.is_empty() && !has_live {
        content = content.child(render_empty_state(room, pane_key, k, &t));
    } else {
        let theme_key = s.theme_memo_key();
        let has_ask_someone = has_ask_someone_extension(s);
        let has_inline_surfaces = room.surfaces.values().any(|sv| !sv.call_id.is_empty());

        let segments_el = if has_inline_surfaces {
            render_transcript_segments_col(
                s,
                room,
                pane_key,
                metrics,
                theme_key,
                has_ask_someone,
                k,
                &t,
            )
        } else {
            let pins_sig: (usize, u64) = (
                room.pins.len(),
                room.pins
                    .iter()
                    .filter_map(|p| p.entry_id)
                    .fold(0u64, |acc, id| acc ^ id.wrapping_mul(0x9e3779b97f4a7c15)),
            );
            let reactions_sig: (usize, usize) = (
                room.reactions.len(),
                room.reactions
                    .values()
                    .map(|m| m.values().map(Vec::len).sum::<usize>())
                    .sum(),
            );
            let artifacts_sig = artifacts_state_sig(room);
            let extras_sig = step_extras_sig(s, room);
            let pres_sig = presentation_mode_sig(s);
            let outside_sig = (
                linked_sessions_sig(s, room),
                pres_sig,
                (s.image_fetch_failed.len(), s.reply_images.rev),
                room.authors.len(),
                users_sig(s),
                room.files.len(),
                room.prompts.len(),
                live_memo_second(s, room),
                extras_sig,
            );
            let is_collab = s.is_collab_mode();
            let segments_ver = (
                (
                    conv_id,
                    room.full_view_rev,
                    room.entries_rev,
                    room.order.len(),
                    room.order.first().copied(),
                    room.order.last().copied(),
                    room.history_entries.len(),
                    room.history_has_more,
                    room.history_next_before,
                ),
                (
                    pins_sig,
                    reactions_sig,
                    room.subagents.len(),
                    room.is_busy(),
                    s.transcript_limit,
                    s.highlighted_entry_id,
                    s.app.expanded_tools.len(),
                    s.app.expanded_groups.len(),
                ),
                (
                    s.app.expanded_thoughts.len(),
                    s.decoded_images.len(),
                    s.image_requests_inflight.len(),
                    (has_ask_someone, &s.app.reply_layout),
                    is_collab,
                    s.app.user.id.as_str(),
                    s.app.user.name.as_str(),
                    s.app.server_meta.reactions.len(),
                    artifacts_sig,
                    theme_key,
                    motion::motion_mode_key(s),
                    s.app.tool_calls,
                ),
                outside_sig,
            );
            rune::memo(format!("{pane_key}-segments-col"), segments_ver, || {
                render_transcript_segments_col(
                    s,
                    room,
                    pane_key,
                    metrics,
                    theme_key,
                    has_ask_someone,
                    k,
                    &t,
                )
            })
        };
        content = content.child(segments_el);

        // The order of the web (`transcript.js` after `Items`): the answer being written, pending
        // `!` rows, approvals, the run failure, the turn-exit dot or "Stopped.", the live line.
        if has_live && let Some(stream) = render_live_section(s, room, pane_key, metrics, k, &t) {
            content = content.child(stream);
        }

        if let Some(pending_shells) = pending_shells_el {
            content = content.child(pending_shells);
        }
    }

    // Only render unanchored surfaces (empty `call_id`, e.g. demo scenes) at the bottom;
    // real `ui` tool-call surfaces render inline at their creating tool call and disappear
    // once that turn is compacted away (matching Pi Pocket Web's `InlineRow` / `surfaceOfCall`).
    if !room.surfaces.is_empty() {
        let mut unanchored_surfaces: Vec<&String> = room
            .surfaces
            .iter()
            .filter(|(_, sv)| sv.call_id.is_empty())
            .map(|(sid, _)| sid)
            .collect();
        if !unanchored_surfaces.is_empty() {
            unanchored_surfaces.sort();
            let mut surfaces_col = col()
                .key(format!("{pane_key}-surfaces"))
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .transition(rune::Transition::none());
            for sid in unanchored_surfaces {
                if let Some(surface) = room.surfaces.get(sid) {
                    let card = crate::ui::surfaces::render_surface_card(
                        s, conv_id, surface, pane_key, k,
                    );
                    surfaces_col = surfaces_col.child(motion::with_live_entrance(
                        card,
                        s,
                        pane_key,
                        &format!("surface:{sid}"),
                    ));
                }
            }
            content = content.child(surfaces_col);
        }
    }

    let last_entry_id = room.order.last().copied();
    let order_len = room.order.len();
    let (far_from_bottom, approvals_in_view, new_while_away) = {
        let mut map = s.pane_scroll.borrow_mut();
        let saved_far = pane_key == "primary" && s.transcript_places.saved_far_from_bottom(conv_id);
        let slot = map
            .entry(pane_key.to_string())
            .or_insert_with(|| PaneScrollState {
                conv_id,
                far_from_bottom: saved_far,
                approvals_in_view: None,
                seen_last_entry_id: last_entry_id,
                seen_order_len: order_len,
                new_while_away: false,
            });
        if slot.conv_id != conv_id {
            slot.conv_id = conv_id;
            slot.far_from_bottom = saved_far;
            slot.approvals_in_view = None;
            slot.seen_last_entry_id = last_entry_id;
            slot.seen_order_len = order_len;
            slot.new_while_away = false;
        } else {
            if room.approvals.is_empty() {
                slot.approvals_in_view = None;
            }
            if last_entry_id != slot.seen_last_entry_id {
                let grew = match (last_entry_id, slot.seen_last_entry_id) {
                    (Some(now), Some(prev)) => now > prev || order_len > slot.seen_order_len,
                    (Some(_), None) => true,
                    (None, _) => false,
                };
                slot.seen_last_entry_id = last_entry_id;
                slot.seen_order_len = order_len;
                if grew && slot.far_from_bottom {
                    slot.new_while_away = true;
                }
            } else {
                slot.seen_order_len = order_len;
            }
            if !slot.far_from_bottom {
                slot.new_while_away = false;
            }
        }
        (
            slot.far_from_bottom,
            slot.approvals_in_view,
            slot.new_while_away,
        )
    };

    if !room.approvals.is_empty() {
        let pane_for_appr = pane_key.to_string();
        let mut approvals_col = col()
            .key(format!("{pane_key}-approvals"))
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .transition(rune::Transition::none())
            .on_intersection(
                IntersectionSpec::new().root(format!("{pane_key}-scroll")),
                move |st: &mut DesktopState, ie, tx| {
                    let in_view = ie.is_intersecting;
                    let changed = {
                        let slot = st
                            .pane_scroll
                            .get_mut()
                            .entry(pane_for_appr.clone())
                            .or_default();
                        let was_out = !slot.approvals_in_view.unwrap_or(!slot.far_from_bottom);
                        slot.approvals_in_view = Some(in_view);
                        let now_out = !in_view;
                        was_out != now_out
                    };
                    if !changed {
                        tx.live_only();
                    }
                },
            );
        for approval in &room.approvals {
            let card = render_approval_card(s, approval, pane_key, k, &t);
            approvals_col = approvals_col.child(motion::with_live_entrance(
                card,
                s,
                pane_key,
                &format!("appr:{}", approval.id),
            ));
        }
        content = content.child(approvals_col);
    }

    if let Some(failure) = run_failure {
        let box_el = render_run_failure_box(failure, pane_key, k, &t);
        content = content.child(motion::with_live_entrance(
            box_el,
            s,
            pane_key,
            "run-failure",
        ));
    }

    // "Stopped." with Continue (P-082) or the turn-exit dot (P-083). While busy it only notes the
    // newest message, so the hand-off can start when `busy` drops.
    if let Some(footer) = live::render_post_turn_footer(s, room, pane_key, k, &t) {
        content = content.child(footer);
    }

    if let Some(line) = live::render_live_tail(s, room, pane_key, k, &t) {
        content = content.child(motion::with_live_entrance(line, s, pane_key, "live-tail"));
    }

    // Gentle bottom breathing room above the composer.
    content = content.child(
        el().key(format!("{pane_key}-bottom-pad"))
            .h(14.0)
            .transition(rune::Transition::none()),
    );
    let content = outer_content.child(content);

    let has_approvals = !room.approvals.is_empty();
    let approval_out_of_view = has_approvals && !approvals_in_view.unwrap_or(!far_from_bottom);
    let show_jump_pill = approval_out_of_view || (!has_approvals && far_from_bottom);

    let pane_for_far = pane_key.to_string();
    let pane_for_unmount = pane_key.to_string();
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| rune_kit::FocusRingMetrics::kit(k));
    // SM-03: Rune's focus scroll-into-view uses only the viewport's scroll_margin and does not
    // expand the revealed rect by the focused control's outer focus ring. Reserve ring width +
    // outward offset (+ 2 pt breathing room) so Tab-scrolled transcript controls never clip their
    // focus ring at the scroll viewport edge.
    // SN-04: While the floating Jump pill shows at the bottom-right, also clear the pill height,
    // its bottom inset, and a small gap so Tab-revealed controls and their focus rings stop above
    // the pill (Rune's `El::scroll_margin` is symmetric, so top headroom stays >= `ring_headroom`).
    let ring_headroom = (fr.width + fr.offset.max(0.0) + 2.0).max(4.0);
    let scroll_margin = if show_jump_pill {
        ring_headroom + jump_pill_clearance(k)
    } else {
        ring_headroom
    };
    let mut scroll_col = col()
        .key(format!("{pane_key}-scroll"))
        .label("Transcript")
        .focusable(true)
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_margin(scroll_margin)
        .on_far_from_bottom_if(0.0, None, move |st: &mut DesktopState, far| {
            let slot = st
                .pane_scroll
                .get_mut()
                .entry(pane_for_far.clone())
                .or_default();
            let changed = slot.far_from_bottom != far || (!far && slot.new_while_away);
            slot.far_from_bottom = far;
            if !far {
                slot.new_while_away = false;
            }
            changed
        })
        .on_unmount(move |st: &mut DesktopState, tx: &mut Tx| {
            let removed = st.pane_scroll.get_mut().remove(&pane_for_unmount);
            st.transcript_motion.on_pane_unmount(&pane_for_unmount);
            if pane_for_unmount == "primary" {
                st.transcript_places
                    .on_primary_unmount(st.app.active_session, removed.as_ref());
            }
            tx.live_only();
        })
        .child(content);
    if pane_key == "primary" {
        let sample = Rc::clone(&s.transcript_places.live_sample);
        let drawn = Rc::clone(&s.transcript_places.drawn_conv);
        scroll_col = scroll_col.chain_scroll_offset(move |pos: rune::ScrollPos| {
            let cid = drawn.get();
            sample.set(PrimaryScrollSample {
                conv_id: cid,
                offset_y: pos.offset[1],
                max_y: pos.max[1],
                viewport_h: pos.viewport[1],
                valid: cid.is_some(),
            });
        });
    }
    let viewport = k
        .focus_ring(scroll_col, fr.width, -fr.width)
        .pocket_scroll_bar(k);

    let mut root = col()
        .key(format!("{pane_key}-root"))
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .w_full()
        .fill(t.pane)
        .child(el().key(format!("{pane_key}-top-gap")).h(6.0))
        .child(viewport);

    if show_jump_pill {
        let approval_label = approval_out_of_view.then(|| pending_approval_label(&room.approvals));
        root = root.child(render_jump_pill(
            pane_key,
            approval_label,
            new_while_away,
            room.live.busy,
            k,
            &t,
        ));
    }

    root
}

#[allow(clippy::too_many_arguments)]
fn render_transcript_segments_col(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    metrics: TranscriptMetrics,
    theme_key: (
        crate::theme_kit::PocketPaletteSpec,
        u32,
        u8,
        u8,
        u8,
        bool,
        u64,
    ),
    has_ask_someone: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    // History, ordinary entries and split assistant runs each have their own memo.
    let mut reply_hasher = std::collections::hash_map::DefaultHasher::new();
    (has_ask_someone, &s.app.reply_layout).hash(&mut reply_hasher);
    let reply_key = reply_hasher.finish();
    let mut seg_col = col()
        .key(format!("{pane_key}-segments-col"))
        .w_full()
        .min_w(0.0)
        .transition(rune::Transition::none());
    let mut has_visible_child = false;
    let push_seg = |seg_col: El,
                    has_visible: &mut bool,
                    gap_key: String,
                    is_hidden_anchor: bool,
                    child: El|
     -> El {
        if is_hidden_anchor {
            return seg_col.child(child);
        }
        let seg_col = if *has_visible {
            seg_col.child(
                el().key(gap_key)
                    .h(metrics.turn_gap)
                    .a11y_hidden()
                    .transition(rune::Transition::none()),
            )
        } else {
            seg_col
        };
        *has_visible = true;
        seg_col.child(child)
    };

    let parts = loaded_parts(room);
    let total_segments = parts.len();
    let skip_count = total_segments.saturating_sub(s.transcript_limit);
    // History rows the active context has draw once, from the context (web `transcript.js:72-74`).
    let history_rows: Vec<&ClientEntry> = room
        .history_entries
        .iter()
        .filter(|entry| !room.entries.contains_key(&entry.id()))
        .collect();
    let scroll_ratio = (pane_key == "primary")
        .then(|| s.transcript_places.saved_scroll_ratio(conv_id))
        .flatten();
    s.transcript_motion.sync_segments(
        room,
        pane_key,
        &history_rows,
        &parts,
        skip_count,
        scroll_ratio,
        s.app.tool_calls,
    );
    let motion_mode = motion::motion_mode_key(s);
    let context_anchor = earlier_anchor(room);
    let first_id = room.order.first().copied();
    let first_is_boundary = first_id
        .and_then(|id| room.entries.get(&id))
        .is_some_and(|e| {
            matches!(
                e,
                ClientEntry::Compaction { .. } | ClientEntry::Reset { .. }
            )
        });
    let history_before = if room.history_entries.is_empty() {
        first_id
    } else {
        room.history_next_before
            .or_else(|| room.history_entries.iter().map(ClientEntry::id).min())
    };
    let can_load_history = if room.history_entries.is_empty() {
        first_is_boundary
    } else {
        room.history_has_more
    };
    let can_show_earlier = skip_count > 0 || context_anchor.is_some() || can_load_history;

    if can_show_earlier {
        let label = if skip_count > 0 {
            format!("Show earlier turns ({skip_count} hidden)")
        } else if context_anchor.is_some() {
            "Show earlier".to_string()
        } else {
            "Show earlier history".to_string()
        };
        seg_col = push_seg(
            seg_col,
            &mut has_visible_child,
            format!("{pane_key}-gap-show-earlier"),
            false,
            row()
                .key(format!("{pane_key}-show-earlier"))
                .w_full()
                .justify_center()
                .transition(rune::Transition::none())
                .child(
                    el().key(format!("{pane_key}-show-earlier-btn"))
                        .px(12.0)
                        .py(5.0)
                        .radius(t.r_pill)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut DesktopState| {
                            if skip_count > 0 {
                                st.transcript_limit = st.transcript_limit.saturating_add(40);
                            } else if let Some(before) = context_anchor {
                                // The rows that load show at once, as the web shows them.
                                st.transcript_limit =
                                    st.transcript_limit.max(total_segments).saturating_add(40);
                                st.send_command(BackendCommand::LoadEarlierContext {
                                    id: conv_id,
                                    before,
                                    rows: Some(EARLIER_CONTEXT_ROWS),
                                });
                            } else {
                                st.send_command(BackendCommand::LoadEarlierHistory {
                                    id: conv_id,
                                    before: history_before,
                                    around: None,
                                    until: None,
                                });
                            }
                        })
                        .child(text(label).font(k.ty.small_medium).color(t.muted)),
                ),
        );
    }

    let linked_sig = linked_sessions_sig(s, room);
    let pres_sig = presentation_mode_sig(s);
    let is_collab = s.is_collab_mode();

    // Render pre-compaction history entries above a clear divider when loaded
    if !history_rows.is_empty() {
        for hist_entry in history_rows {
            let eid = hist_entry.id();
            let entry_rev = room.entry_revs.get(&eid).copied().unwrap_or(0);
            let is_highlighted = s.highlighted_entry_id == Some(eid);
            let is_hidden_anchor = is_hidden_presented_anchor(s, conv_id, hist_entry);
            let img_sig = entry_image_state_sig(s, conv_id, hist_entry);
            let user_sig = matches!(hist_entry, ClientEntry::User { .. })
                .then(|| user_entry_sig(s, room, eid, linked_sig, pres_sig));
            let arrival = s
                .transcript_motion
                .segment_arrival(pane_key, &motion::entry_item_key(eid));
            let memo_ver = (
                (
                    conv_id,
                    eid,
                    entry_rev,
                    is_highlighted,
                    s.app.expanded_tools.len(),
                    s.app.expanded_thoughts.len(),
                ),
                (
                    img_sig,
                    user_sig,
                    pres_sig,
                    reply_key,
                    is_collab,
                    theme_key,
                    arrival,
                    motion_mode,
                ),
            );
            seg_col = push_seg(
                seg_col,
                &mut has_visible_child,
                format!("{pane_key}-gap-hist-{eid}"),
                is_hidden_anchor,
                rune::memo(format!("{pane_key}-memo-hist-{eid}"), memo_ver, || {
                    let rendered = render_entry(
                        s,
                        room,
                        hist_entry,
                        false,
                        false,
                        has_ask_someone,
                        pane_key,
                        metrics,
                        k,
                        t,
                    )
                    .unwrap_or_else(|| el().key(format!("{pane_key}-hist-empty-{eid}")));
                    let wrapped = wrap_highlight_if_needed(
                        rendered,
                        is_highlighted,
                        format!("{pane_key}-hist-hl-{eid}"),
                        t,
                    );
                    let row_el = motion::apply_entrance(
                        col()
                            .key(format!("{pane_key}-entry-{eid}"))
                            .w_full()
                            .min_w(0.0)
                            .child(wrapped),
                        s,
                        arrival,
                    );
                    col()
                        .w_full()
                        .min_w(0.0)
                        .transition(rune::Transition::none())
                        .child(row_el)
                }),
            );
        }
        seg_col = push_seg(
            seg_col,
            &mut has_visible_child,
            format!("{pane_key}-gap-hist-divider"),
            false,
            render_static_divider(
                format!("{pane_key}-hist-divider"),
                &icons::COMPACT,
                "Earlier history (before compaction)",
                t.spark,
                k,
                t,
            ),
        );
    }

    let latest_assistant_id = room
        .order
        .iter()
        .rev()
        .find_map(|id| match room.entries.get(id) {
            Some(ClientEntry::Assistant { id, .. }) => Some(*id),
            _ => None,
        });
    let room_busy = room.is_busy();
    let live_second = live_memo_second(s, room);
    let artifacts_sig = artifacts_state_sig(room);
    let extras_sig = step_extras_sig(s, room);

    let mut first_reply_idx: HashMap<u64, usize> = HashMap::new();
    let mut last_reply_idx: HashMap<u64, usize> = HashMap::new();
    for (idx, part) in parts.iter().enumerate() {
        if let TranscriptPart::Reply { entry, .. } = part {
            let eid = entry.id();
            first_reply_idx.entry(eid).or_insert(idx);
            last_reply_idx.insert(eid, idx);
        }
    }

    for (seg_idx, part) in parts.iter().enumerate().skip(skip_count) {
        match part {
            TranscriptPart::Segment(TranscriptSegment::Entry(entry)) => {
                let eid = entry.id();
                let entry_rev = room.entry_revs.get(&eid).copied().unwrap_or(0);
                let is_pinned = room.is_pinned_entry(eid);
                let react_count: usize = room
                    .reactions
                    .get(&eid.to_string())
                    .map(|m| m.values().map(Vec::len).sum())
                    .unwrap_or(0);
                let expanded_count = s.app.expanded_tools.len();
                let is_highlighted = s.highlighted_entry_id == Some(eid);
                let is_latest = latest_assistant_id == Some(eid);
                let latest_busy = is_latest && room_busy;
                let img_sig = entry_image_state_sig(s, conv_id, entry);
                let subagents_len = room.subagents.len();
                let is_hidden_anchor = is_hidden_presented_anchor(s, conv_id, entry);
                // What a person's row draws from outside the entry: linked session titles,
                // author resolution (`authors` + `users`), session files (`@path`), skills,
                // and presented-input modes (B2-18b, X-174).
                let user_sig = matches!(entry, ClientEntry::User { .. })
                    .then(|| user_entry_sig(s, room, eid, linked_sig, pres_sig));
                let arrival = s
                    .transcript_motion
                    .segment_arrival(pane_key, &motion::entry_item_key(eid));
                let stay_open_shell = matches!(
                    entry,
                    ClientEntry::Shell {
                        task_id: Some(tid),
                        ..
                    } if s.app.tool_calls == pp_state::ToolCallsPref::StayOpen
                        && s.transcript_motion.should_stay_open_shell(pane_key, *tid)
                );
                let memo_ver = (
                    (
                        conv_id,
                        entry_rev,
                        is_pinned,
                        react_count,
                        expanded_count,
                        is_highlighted,
                        is_latest,
                    ),
                    (
                        latest_busy,
                        img_sig,
                        reply_key,
                        is_collab,
                        subagents_len,
                        user_sig,
                        theme_key,
                        arrival,
                        motion_mode,
                        s.app.tool_calls,
                        stay_open_shell,
                    ),
                );
                seg_col = push_seg(
                    seg_col,
                    &mut has_visible_child,
                    format!("{pane_key}-gap-entry-{eid}"),
                    is_hidden_anchor,
                    rune::memo(format!("{pane_key}-memo-entry-{eid}"), memo_ver, || {
                        let rendered = render_entry(
                            s,
                            room,
                            entry,
                            is_latest,
                            room_busy,
                            has_ask_someone,
                            pane_key,
                            metrics,
                            k,
                            t,
                        )
                        .unwrap_or_else(|| el().key(format!("{pane_key}-empty-{eid}")));
                        let wrapped = wrap_highlight_if_needed(
                            rendered,
                            is_highlighted,
                            format!("{pane_key}-hl-{eid}"),
                            t,
                        );
                        let row_el = motion::apply_entrance(
                            col()
                                .key(format!("{pane_key}-entry-{eid}"))
                                .w_full()
                                .min_w(0.0)
                                .child(wrapped),
                            s,
                            arrival,
                        );
                        col()
                            .w_full()
                            .min_w(0.0)
                            .transition(rune::Transition::none())
                            .child(row_el)
                    }),
                );
            }
            TranscriptPart::Reply {
                entry,
                blocks: range,
            } => {
                let ClientEntry::Assistant {
                    id,
                    blocks,
                    stop_reason,
                    error,
                    model,
                    at,
                    ..
                } = entry
                else {
                    continue;
                };
                let eid = *id;
                let entry_rev = room.entry_revs.get(&eid).copied().unwrap_or(0);
                let is_pinned = room.is_pinned_entry(eid);
                let react_count: usize = room
                    .reactions
                    .get(&eid.to_string())
                    .map(|m| m.values().map(Vec::len).sum())
                    .unwrap_or(0);
                let expanded_count = s.app.expanded_tools.len();
                let is_highlighted = s.highlighted_entry_id == Some(eid);
                let is_first_run = first_reply_idx.get(&eid) == Some(&seg_idx);
                let is_last_run = last_reply_idx.get(&eid) == Some(&seg_idx);
                let is_latest = latest_assistant_id == Some(eid) && is_last_run;
                let latest_busy = is_latest && room_busy;
                let subagents_len = room.subagents.len();
                let (memo_key, entry_key, hl_key, empty_key, run_pane_key) = if is_first_run {
                    (
                        format!("{pane_key}-memo-entry-{eid}"),
                        format!("{pane_key}-entry-{eid}"),
                        format!("{pane_key}-hl-{eid}"),
                        format!("{pane_key}-empty-{eid}"),
                        pane_key.to_string(),
                    )
                } else {
                    let tag = range.start;
                    (
                        format!("{pane_key}-memo-entry-{eid}-r{tag}"),
                        format!("{pane_key}-entry-{eid}-r{tag}"),
                        format!("{pane_key}-hl-{eid}-r{tag}"),
                        format!("{pane_key}-empty-{eid}-r{tag}"),
                        format!("{pane_key}-r{tag}"),
                    )
                };
                let arrival = s
                    .transcript_motion
                    .segment_arrival(pane_key, &motion::reply_item_key(eid, range.start));
                let memo_ver = (
                    (
                        conv_id,
                        entry_rev,
                        range.start,
                        range.end,
                        is_first_run,
                        is_last_run,
                        is_pinned,
                        react_count,
                    ),
                    (
                        expanded_count,
                        is_highlighted,
                        is_latest,
                        latest_busy,
                        reply_key,
                        is_collab,
                        subagents_len,
                        (theme_key, entry_image_state_sig(s, conv_id, entry)),
                        arrival,
                        motion_mode,
                    ),
                );
                let slice = blocks.get(range.clone()).unwrap_or(&[]);
                let run_stop_reason = if is_last_run {
                    stop_reason.as_deref()
                } else {
                    None
                };
                let run_error = if is_last_run { error.as_deref() } else { None };
                seg_col = push_seg(
                    seg_col,
                    &mut has_visible_child,
                    format!("{pane_key}-gap-reply-{eid}-r{}", range.start),
                    false,
                    rune::memo(memo_key, memo_ver, || {
                        let rendered = render_assistant_entry(
                            s,
                            room,
                            entry,
                            eid,
                            slice,
                            run_stop_reason,
                            run_error,
                            model.as_deref(),
                            *at,
                            is_latest,
                            is_last_run,
                            room_busy,
                            has_ask_someone,
                            &run_pane_key,
                            metrics,
                            k,
                            t,
                        )
                        .unwrap_or_else(|| el().key(empty_key));
                        let wrapped = wrap_highlight_if_needed(rendered, is_highlighted, hl_key, t);
                        let row_el = motion::apply_entrance(
                            col().key(entry_key).w_full().min_w(0.0).child(wrapped),
                            s,
                            arrival,
                        );
                        col()
                            .w_full()
                            .min_w(0.0)
                            .transition(rune::Transition::none())
                            .child(row_el)
                    }),
                );
            }
            TranscriptPart::Segment(TranscriptSegment::ActivityGroup {
                id,
                items,
                total_tools,
                has_error,
                has_running,
            }) => {
                if motion::activity_group_all_hidden(room, s.app.tool_calls, items) {
                    continue;
                }
                let toggle_key = format!("{conv_id}:{id}");
                let group_open = s.app.expanded_groups.contains(&toggle_key);
                let has_inline_surface = !room.surfaces.is_empty()
                    && items.iter().any(|item| {
                        matches!(
                            item,
                            ActivityItem::Tool {
                                call_id,
                                name,
                                is_error,
                                ..
                            } if *name == "ui"
                                && !*is_error
                                && room
                                    .surfaces
                                    .values()
                                    .any(|sv| !sv.call_id.is_empty() && sv.call_id == *call_id)
                        )
                    });
                let group_arrival = s
                    .transcript_motion
                    .segment_arrival(pane_key, &motion::group_item_key(id));
                if has_inline_surface {
                    seg_col = push_seg(
                        seg_col,
                        &mut has_visible_child,
                        format!("{pane_key}-gap-grp-{id}"),
                        false,
                        motion::apply_entrance(
                            render_activity_group(
                                s,
                                room,
                                id,
                                seg_idx,
                                items,
                                *total_tools,
                                *has_error,
                                *has_running,
                                pane_key,
                                metrics,
                                k,
                                t,
                            ),
                            s,
                            group_arrival,
                        ),
                    );
                } else {
                    let img_sig = activity_group_image_sig(s, conv_id, items);
                    // A live group's time ticks each second of the turn (P-089, X-127).
                    let group_second =
                        live_second.filter(|_| activity_group_is_live(items, *has_running));
                    let stay_open_group = s.app.tool_calls == pp_state::ToolCallsPref::StayOpen
                        && items.iter().enumerate().any(|(idx, item)| match item {
                            ActivityItem::Tool {
                                entry_id, call_id, ..
                            } => {
                                let sk = motion::tool_step_key(*entry_id, idx, call_id);
                                s.transcript_motion
                                    .should_stay_open_call(pane_key, call_id, &sk)
                            }
                            _ => false,
                        });
                    let visible_item_count = items
                        .iter()
                        .filter(|item| {
                            !motion::is_hidden_running_tool(room, s.app.tool_calls, item)
                        })
                        .count();
                    let memo_ver = (
                        (
                            conv_id,
                            room.entries_rev,
                            group_open,
                            s.app.expanded_tools.len(),
                            s.app.expanded_thoughts.len(),
                            *total_tools,
                            *has_error,
                            *has_running,
                        ),
                        (
                            room.subagents.len(),
                            img_sig,
                            artifacts_sig,
                            extras_sig,
                            theme_key,
                            group_second,
                            group_arrival,
                            motion_mode,
                            s.app.tool_calls,
                            stay_open_group,
                            visible_item_count,
                        ),
                    );
                    seg_col = push_seg(
                        seg_col,
                        &mut has_visible_child,
                        format!("{pane_key}-gap-grp-{id}"),
                        false,
                        rune::memo(format!("{pane_key}-seg-grp-{id}"), memo_ver, || {
                            motion::apply_entrance(
                                render_activity_group(
                                    s,
                                    room,
                                    id,
                                    seg_idx,
                                    items,
                                    *total_tools,
                                    *has_error,
                                    *has_running,
                                    pane_key,
                                    metrics,
                                    k,
                                    t,
                                ),
                                s,
                                group_arrival,
                            )
                        }),
                    );
                }
            }
        }
    }

    seg_col
}

/// Whether an activity group shows a live time: a tool runs, or a thought is still being written
/// (the rule of `render_activity_group`).
pub(crate) fn activity_group_is_live(items: &[ActivityItem<'_>], has_running: bool) -> bool {
    has_running
        || items
            .iter()
            .any(|item| matches!(item, ActivityItem::Thinking { partial: true, .. }))
}

fn item_entry_id(item: &ActivityItem<'_>) -> u64 {
    match item {
        ActivityItem::Thinking { entry_id, .. } | ActivityItem::Tool { entry_id, .. } => *entry_id,
        ActivityItem::OrphanToolResult { entry } => entry.id(),
    }
}

/// The transcript parts of the loaded tail `order[loaded_from..]` only, matching `loaded_segments`
/// while preserving block order (`TranscriptPart::Reply` runs interleaved with activity groups).
pub(crate) fn loaded_parts(room: &RoomState) -> Vec<TranscriptPart<'_>> {
    let parts = build_transcript_parts(room);
    let start = loaded_from(room);
    let stray: HashSet<u64> = room.order[..start]
        .iter()
        .copied()
        .filter(|id| room.entries.contains_key(id))
        .collect();
    if stray.is_empty() {
        return parts;
    }
    parts
        .into_iter()
        .filter_map(|part| match part {
            TranscriptPart::Reply { entry, blocks } => {
                (!stray.contains(&entry.id())).then_some(TranscriptPart::Reply { entry, blocks })
            }
            TranscriptPart::Segment(TranscriptSegment::Entry(entry)) => (!stray
                .contains(&entry.id()))
            .then_some(TranscriptPart::Segment(TranscriptSegment::Entry(entry))),
            TranscriptPart::Segment(TranscriptSegment::ActivityGroup { id, items, .. }) => {
                let first_before = items.first().map(item_entry_id);
                let items: Vec<ActivityItem<'_>> = items
                    .into_iter()
                    .filter(|item| !stray.contains(&item_entry_id(item)))
                    .collect();
                let first_after = items.first().map(item_entry_id)?;
                let id = if first_before == Some(first_after) {
                    id
                } else {
                    format!("group-{first_after}")
                };
                let mut total_tools = 0;
                let mut has_error = false;
                let mut has_running = false;
                for item in &items {
                    match item {
                        ActivityItem::Tool {
                            is_error,
                            is_running,
                            ..
                        } => {
                            total_tools += 1;
                            has_error |= *is_error;
                            has_running |= *is_running;
                        }
                        ActivityItem::OrphanToolResult { entry } => {
                            total_tools += 1;
                            has_error |=
                                matches!(entry, ClientEntry::ToolResult { is_error: true, .. });
                        }
                        ActivityItem::Thinking { .. } => {}
                    }
                }
                Some(TranscriptPart::Segment(TranscriptSegment::ActivityGroup {
                    id,
                    items,
                    total_tools,
                    has_error,
                    has_running,
                }))
            }
        })
        .collect()
}

/// Digest of the server's users list so late-arriving `users` events re-render memoized user
/// author labels (P-062).
fn users_sig(s: &DesktopState) -> (usize, u64) {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for u in &s.app.users {
        u.id.hash(&mut h);
        u.name.hash(&mut h);
    }
    (s.app.users.len(), h.finish())
}

/// Order-independent digest of per-kind presented-input modes (`s.presentation_mode`, X-174).
fn presentation_mode_sig(s: &DesktopState) -> (usize, u64) {
    let mut acc = 0u64;
    for (kind, mode) in &s.presentation_mode {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        kind.hash(&mut h);
        mode.hash(&mut h);
        acc = acc.wrapping_add(h.finish());
    }
    (s.presentation_mode.len(), acc)
}

/// Whether `entry` currently draws as a zero-height hidden presented-input anchor (X-174,
/// matching `presentation_draw` in `user/mod.rs` and `.presented-hidden` in `web/style.css`).
fn is_hidden_presented_anchor(
    s: &DesktopState,
    conv_id: ConversationId,
    entry: &ClientEntry,
) -> bool {
    let ClientEntry::User {
        id,
        presentation: Some(pres),
        ..
    } = entry
    else {
        return false;
    };
    if s.presentation_mode
        .get(&pres.entry_kind)
        .map(String::as_str)
        != Some("hidden")
    {
        return false;
    }
    let expand_key = format!("presented:{conv_id}:{id}");
    !s.app.expanded_tools.contains(&expand_key) && s.highlighted_entry_id != Some(*id)
}

/// Digest of external state read by a user row: linked session titles, author resolution
/// (`room.authors` + `s.app.users`), session files (`@file` mentions), room skills, and
/// presented-input mode overrides (B2-18b, X-174).
fn user_entry_sig(
    s: &DesktopState,
    room: &RoomState,
    eid: u64,
    linked_sig: (usize, u64),
    pres_sig: (usize, u64),
) -> ((usize, u64), u64, usize, usize) {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let author_id = room.authors.get(&eid.to_string()).map(String::as_str);
    author_id.hash(&mut h);
    if let Some(aid) = author_id {
        s.app
            .users
            .iter()
            .find(|u| u.id == aid)
            .map(|u| u.name.as_str())
            .hash(&mut h);
    }
    s.app.users.len().hash(&mut h);
    s.app.user.id.hash(&mut h);
    s.app.user.name.hash(&mut h);
    pres_sig.hash(&mut h);
    (linked_sig, h.finish(), room.files.len(), room.prompts.len())
}

/// The linked sessions a row can name: each linked address, its session, and that session's title
/// and visibility in the sessions list (P-071 cards resolve them when they draw).
fn linked_sessions_sig(s: &DesktopState, room: &RoomState) -> (usize, u64) {
    let mut acc = 0u64;
    for (address, peer_id) in &room.linked_peers {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        address.hash(&mut h);
        peer_id.hash(&mut h);
        s.app
            .session_by_id(*peer_id)
            .map(|peer| peer.title.as_deref())
            .hash(&mut h);
        acc ^= h.finish();
    }
    (room.linked_peers.len(), acc)
}

/// Notes the active room's busy-to-idle hand-off before the view runs, so `tick_live_line` can
/// wake the end of the turn-exit dot (P-083). Called from `poll`.
pub(crate) fn observe_turn_exit(s: &DesktopState) {
    if let Some(room) = s.app.active_room() {
        live::turn_exit_dot_active(s, room);
    }
}

fn artifacts_state_sig(room: &RoomState) -> (usize, usize, u64) {
    let mut art_acc = 0u64;
    for art in &room.artifacts {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        art.id.hash(&mut h);
        art.title.hash(&mut h);
        art.r#type.hash(&mut h);
        art.current.hash(&mut h);
        art.versions.hash(&mut h);
        art.updated_at.hash(&mut h);
        art_acc = art_acc.wrapping_add(h.finish());
    }
    let mut ended_acc = 0u64;
    for (id, version) in &room.artifacts_ended {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut h);
        version.hash(&mut h);
        ended_acc ^= h.finish();
    }
    (
        room.artifacts.len(),
        room.artifacts_ended.len(),
        art_acc ^ ended_acc.rotate_left(17),
    )
}

fn step_extras_sig(s: &DesktopState, room: &RoomState) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (s.app.inspector == pp_state::InspectorTab::Browser).hash(&mut h);
    room.browser.as_ref().map(|b| b.available).hash(&mut h);
    s.app.user.role.hash(&mut h);
    s.app.folded_lessons.hash(&mut h);
    s.app.server_meta.extensions.len().hash(&mut h);
    s.artifact_contents.len().hash(&mut h);
    s.svg_rasters_drawn_count().hash(&mut h);
    if let Some(mem) = &room.memory {
        true.hash(&mut h);
        mem.owner.hash(&mut h);
        mem.pending_all.hash(&mut h);
        mem.lessons.len().hash(&mut h);
        for lesson in &mem.lessons {
            lesson.id.hash(&mut h);
            lesson.text.hash(&mut h);
            lesson.scope.hash(&mut h);
            lesson.project_name.hash(&mut h);
            lesson.pending.hash(&mut h);
            if let Some(prop) = &lesson.proposal {
                true.hash(&mut h);
                prop.text.hash(&mut h);
                prop.forget.hash(&mut h);
            } else {
                false.hash(&mut h);
            }
        }
    } else {
        false.hash(&mut h);
    }
    h.finish()
}

fn pending_approval_label(approvals: &[ApprovalRequest]) -> &'static str {
    let questions = approvals
        .iter()
        .filter(|a| a.parsed_form().is_some())
        .count();
    if questions > 0 && questions != approvals.len() {
        "Decisions pending"
    } else if questions > 0 {
        if questions == 1 {
            "Question pending"
        } else {
            "Questions pending"
        }
    } else if approvals.len() == 1 {
        "Approval pending"
    } else {
        "Approvals pending"
    }
}

const JUMP_PILL_BOTTOM_INSET: f32 = 12.0;
const JUMP_PILL_MIN_H: f32 = 28.0;
const JUMP_PILL_PY: f32 = 5.0;
const JUMP_PILL_BORDER: f32 = 1.0;
const JUMP_PILL_CLEARANCE_GAP: f32 = 6.0;

fn jump_pill_clearance(k: &Kit) -> f32 {
    let pill_h = JUMP_PILL_MIN_H
        .max(k.ty.small_medium.line_px().max(13.0) + 2.0 * (JUMP_PILL_PY + JUMP_PILL_BORDER));
    JUMP_PILL_BOTTOM_INSET + pill_h + JUMP_PILL_CLEARANCE_GAP
}

fn render_jump_pill(
    pane_key: &str,
    approval_label: Option<&'static str>,
    new_while_away: bool,
    room_busy: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let scroll_key = format!("{pane_key}-scroll");
    let pane_for_press = pane_key.to_string();
    let is_approval = approval_label.is_some();
    let label = approval_label.unwrap_or("Jump to bottom");

    let (fill, hover_fill, border, fg, icon_color) = if is_approval {
        (
            mix(t.pane, t.warn, 0.14),
            mix(t.pane, t.warn, 0.22),
            t.warn,
            t.warn,
            t.warn,
        )
    } else {
        (
            t.card_raised,
            k.c.hover,
            if new_while_away {
                t.brand
            } else {
                t.hair_strong
            },
            t.text,
            t.muted,
        )
    };

    let mut pill = row()
        .key(format!("{pane_key}-jump-pill"))
        .role("button")
        .focusable(true)
        .hit()
        .pin(None, None, Some(18.0), Some(JUMP_PILL_BOTTOM_INSET))
        .min_h(JUMP_PILL_MIN_H)
        .px(12.0)
        .py(JUMP_PILL_PY)
        .items_center()
        .gap(6.0)
        .radius(t.r_pill)
        .fill(fill)
        .hover_fill(hover_fill)
        .press_fill(k.c.pressed)
        .border(JUMP_PILL_BORDER, border)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            if let Some(slot) = st.pane_scroll.get_mut().get_mut(&pane_for_press) {
                slot.far_from_bottom = false;
                slot.new_while_away = false;
                slot.approvals_in_view = Some(true);
            }
            if pane_for_press == "primary" {
                st.transcript_places.clear_saved_for(st.app.active_session);
            }
            tx.scroll_to_bottom(scroll_key.clone());
        });

    if is_approval {
        pill = pill.child(icons::svg(&icons::SHIELD, 13.0, icon_color));
    } else if new_while_away || room_busy {
        pill = pill.child(
            el().key(format!("{pane_key}-jump-dot"))
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(t.brand),
        );
    }

    pill.child(
        text(label)
            .key(format!("{pane_key}-jump-pill-label"))
            .font(k.ty.small_medium)
            .color(fg),
    )
    .child(icons::svg(&icons::CHEVRON_DOWN, 13.0, icon_color))
}

fn active_run_failure<'a>(s: &'a DesktopState, room: &RoomState) -> Option<&'a str> {
    if room.live.busy {
        return None;
    }
    let last_turn_errored = room
        .order
        .iter()
        .rev()
        .filter_map(|id| room.entries.get(id))
        .find(|entry| {
            matches!(
                entry,
                ClientEntry::Assistant { .. } | ClientEntry::User { .. }
            )
        })
        .is_some_and(|entry| match entry {
            ClientEntry::Assistant {
                stop_reason, error, ..
            } => {
                stop_reason.as_deref() == Some("error")
                    || error.as_deref().is_some_and(|e| !e.trim().is_empty())
            }
            _ => false,
        });
    if last_turn_errored {
        return None;
    }
    let session = s.app.session_by_id(room.header.id)?;
    if session.failed != Some(true) {
        return None;
    }
    session
        .failure
        .as_deref()
        .map(str::trim)
        .filter(|msg| !msg.is_empty())
}

fn render_run_failure_box(failure: &str, pane_key: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key(format!("{pane_key}-run-failure"))
        .role("alert")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(t.err_soft)
        .border(1.0, t.err)
        .child(
            row()
                .key(format!("{pane_key}-run-failure-hdr"))
                .w_full()
                .min_w(0.0)
                .items_center()
                .gap(6.0)
                .child(icons::svg(&icons::ALERT, 14.5, t.err))
                .child(text("Run failed").font(k.ty.ui_medium).color(t.err).flow()),
        )
        .child(
            text(failure)
                .key(format!("{pane_key}-run-failure-msg"))
                .font(k.ty.ui)
                .color(t.text)
                .flow()
                .selectable(true)
                .selection_color(k.selection()),
        )
}

fn wrap_highlight_if_needed(inner: El, highlighted: bool, key: String, t: &PocketTokens) -> El {
    if !highlighted {
        return inner;
    }
    col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(8.0)
        .radius(t.r_card)
        .fill(t.brand.alpha(0.14))
        .border(1.5, t.brand.alpha(0.65))
        .child(inner)
}

pub(crate) fn has_ask_someone_extension(s: &DesktopState) -> bool {
    s.app.server_meta.extensions.iter().any(|e| {
        let base = e.strip_suffix(".ts").unwrap_or(e);
        base.eq_ignore_ascii_case("ask-someone") || base.eq_ignore_ascii_case("pocket-ask-someone")
    })
}

fn entry_image_state_sig(s: &DesktopState, conv_id: ConversationId, entry: &ClientEntry) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut key_state = |key: &str| {
        s.decoded_images.contains_key(key).hash(&mut hasher);
        s.image_requests_inflight.contains(key).hash(&mut hasher);
        s.image_fetch_failed.contains(key).hash(&mut hasher);
    };
    match entry {
        ClientEntry::User {
            id, text, images, ..
        } => {
            for idx in 0..(*images as usize) {
                key_state(&format!("entry:{conv_id}:{id}:{idx}"));
            }
            // A row with an attachment list shows its pictures by path, also when `images > 0`.
            for (path, _) in parse_attached_image_lines(text) {
                key_state(&format!("file:{conv_id}:{path}"));
            }
        }
        ClientEntry::ToolResult { id, images, .. } => {
            for idx in 0..(images.unwrap_or(0) as usize) {
                key_state(&format!("entry:{conv_id}:{id}:{idx}"));
            }
        }
        ClientEntry::Assistant { blocks, .. }
            if blocks
                .iter()
                .any(|block| matches!(block, ClientBlock::Text { text } if text.contains("!["))) =>
        {
            s.reply_images.rev.hash(&mut hasher);
        }
        _ => {}
    }
    hasher.finish()
}

fn activity_group_image_sig(
    s: &DesktopState,
    conv_id: ConversationId,
    items: &[ActivityItem<'_>],
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for item in items {
        let result_entry = match item {
            ActivityItem::Tool {
                name,
                result,
                live_slot,
                ..
            } => {
                if name.eq_ignore_ascii_case("artifact")
                    || name.eq_ignore_ascii_case("artifact_inline")
                {
                    let details = result
                        .and_then(|r| match r {
                            ClientEntry::ToolResult { details, .. } => details.as_ref(),
                            _ => None,
                        })
                        .or_else(|| live_slot.and_then(|slot| slot.details.as_ref()));
                    if let Some(id) = details
                        .and_then(|d| d.get("id"))
                        .and_then(serde_json::Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        let ver = details
                            .and_then(|d| d.get("version"))
                            .and_then(|v| {
                                v.as_u64()
                                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                            })
                            .unwrap_or(1)
                            .max(1);
                        let img_key = format!("artifact:{conv_id}:{id}:{ver}");
                        s.decoded_images.contains_key(&img_key).hash(&mut hasher);
                        s.svg_raster_drawn(&img_key).hash(&mut hasher);
                        s.image_fetch_failed.contains(&img_key).hash(&mut hasher);
                    }
                }
                *result
            }
            ActivityItem::OrphanToolResult { entry } => Some(*entry),
            ActivityItem::Thinking { .. } => None,
        };
        if let Some(entry) = result_entry {
            entry_image_state_sig(s, conv_id, entry).hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn render_fork_banner(
    s: &DesktopState,
    fork_id: ConversationId,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if let Some(source) = s.app.session_by_id(fork_id) {
        let title = source
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or("New session");
        let label = format!("Forked from {title}");
        row()
            .key(format!("{pane_key}-fork-banner"))
            .role("button")
            .focusable(true)
            .w_fit()
            .max_w_full()
            .min_w(0.0)
            .items_center()
            .gap(7.0)
            .px(11.0)
            .py(5.0)
            .radius(t.r_pill)
            .fill(t.card)
            .hover_fill(k.c.hover)
            .border(1.0, t.hair)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut DesktopState| {
                s.select_session(fork_id);
            })
            .child(icons::svg(&icons::FORK, 13.0, t.link))
            .child(
                text(label)
                    .key(format!("{pane_key}-fork-banner-label"))
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .flow(),
            )
    } else {
        row()
            .key(format!("{pane_key}-fork-banner"))
            .w_fit()
            .max_w_full()
            .min_w(0.0)
            .items_center()
            .gap(7.0)
            .px(4.0)
            .py(3.0)
            .child(icons::svg(&icons::FORK, 13.0, t.muted))
            .child(
                text("Forked from another session")
                    .key(format!("{pane_key}-fork-banner-label"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            )
    }
}

fn render_workspace_warning(reason: &str, pane_key: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key(format!("{pane_key}-ws-warn"))
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .radius(t.r_card)
        .fill(t.warn_soft)
        .border(1.0, t.warn)
        .child(icons::svg(&icons::ALERT, 15.0, t.warn))
        .child(
            text(reason)
                .font(k.ty.ui)
                .color(t.text)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .wrap_anywhere(),
        )
}

fn render_missing_state(
    message: &str,
    conv_id: ConversationId,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_msg = if message.trim().is_empty() {
        "This session is gone"
    } else {
        message.trim()
    };

    let home_btn = crate::ui::sheets_settings::widgets::sheet_button(
        row()
            .key(format!("{pane_key}-missing-home-btn"))
            .items_center()
            .justify_center()
            .px(14.0)
            .py(7.0)
            .radius(t.r_control)
            .fill(t.card)
            .hover_fill(t.card_raised)
            .press_fill(k.c.pressed)
            .border(1.0, t.hair_strong)
            .child(text("All sessions").font(k.ty.ui_medium).color(t.text)),
        "All sessions",
        false,
        k,
        move |st: &mut DesktopState| {
            st.app.rooms.remove(&conv_id);
            st.dispatch(pp_state::AppAction::SwitchSession(None));
        },
    );

    let card = col()
        .key(format!("{pane_key}-missing"))
        .w_full()
        .max_w(520.0)
        .min_w(0.0)
        .px(24.0)
        .py(24.0)
        .gap(16.0)
        .items_center()
        .child(
            row()
                .key(format!("{pane_key}-missing-msg-row"))
                .w_full()
                .min_w(0.0)
                .justify_center()
                .child(
                    text(display_msg)
                        .key(format!("{pane_key}-missing-msg"))
                        .font(k.ty.body_medium)
                        .color(t.text)
                        .flow(),
                ),
        )
        .child(home_btn);

    let viewport = col()
        .key(format!("{pane_key}-scroll"))
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .center()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(card)
        .pocket_scroll_bar(k);

    col()
        .key(format!("{pane_key}-root"))
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .w_full()
        .fill(t.pane)
        .child(viewport)
}

fn render_holding_updates_state(
    conv_id: ConversationId,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let spinner = crate::ui::working_mark::working_mark(
        crate::ui::working_mark::WorkingKind::Spinner,
        14.0,
        t.brand,
        &format!("{pane_key}-holding-spin-{conv_id}"),
        t,
    );
    col()
        .key(format!("{pane_key}-holding-updates-{conv_id}"))
        .grow(1.0)
        .w_full()
        .h_full()
        .min_h(0.0)
        .center()
        .fill(t.pane)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .px(14.0)
                .py(10.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(spinner)
                .child(
                    text("Loading latest updates…")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                ),
        )
}

fn render_empty_state(room: &RoomState, pane_key: &str, k: &Kit, t: &PocketTokens) -> El {
    let folder = folder_basename(&room.header.cwd);
    let dot_color = color_u32(folder_color_hex(&room.header.cwd));
    let branch_label = room
        .branch
        .as_ref()
        .map(|b| b.label().to_string())
        .or_else(|| room.header.worktree.as_ref().map(|w| w.branch.clone()));

    let mut path_row = row()
        .key(format!("{pane_key}-empty-path"))
        .items_center()
        .gap(8.0)
        .flex_wrap()
        .child(
            el().key(format!("{pane_key}-empty-dot"))
                .size(7.0, 7.0)
                .radius(t.r_round)
                .fill(dot_color),
        )
        .child(
            text(if room.header.cwd.is_empty() {
                "No workspace path"
            } else {
                room.header.cwd.as_str()
            })
            .font(k.ty.mono)
            .color(t.muted)
            .flow(),
        );

    if let Some(branch) = branch_label.filter(|b| !b.trim().is_empty()) {
        path_row = path_row.child(
            row()
                .key(format!("{pane_key}-empty-branch"))
                .fluid()
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::BRANCH, 11.5, t.muted))
                .child(text(branch).font(k.ty.small).color(t.muted).truncate()),
        );
    }

    col()
        .key(format!("{pane_key}-empty"))
        .w_full()
        .py(48.0)
        .items_center()
        .transition(rune::Transition::none())
        .child(
            col()
                .key(format!("{pane_key}-empty-card"))
                .w_full()
                .max_w(520.0)
                .px(22.0)
                .py(20.0)
                .gap(10.0)
                .radius(t.r_window)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .key(format!("{pane_key}-empty-hdr"))
                        .w_full()
                        .min_w(0.0)
                        .items_center()
                        .gap(10.0)
                        .child(
                            el().key(format!("{pane_key}-empty-badge"))
                                .size(28.0, 28.0)
                                .center()
                                .radius(t.r_control)
                                .fill(t.brand_soft)
                                .child(text("π").font(k.ty.body_medium).color(t.brand)),
                        )
                        .child(
                            text(format!("Ready in {folder}"))
                                .font(k.ty.body_medium)
                                .color(t.text)
                                .truncate(),
                        ),
                )
                .child(path_row)
                .child(
                    text("Ask a question, describe a change, type / for slash commands, or !cmd to run a shell command.")
                        .font(k.ty.ui)
                        .color(t.muted)
                        .wrap(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ApprovalRequest, ClientBlock, ClientEntry, ClientToolSlot, ForkRef, SessionArtifact,
    };
    use pp_state::ThinkingMode;
    use rune::{Env, Runtime};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn advance(rt: &mut Runtime<DesktopState>, start: f64, frames: usize) {
        for step in 0..frames {
            rt.frame(start + step as f64 * 0.25);
        }
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_text_containing(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, now: f64) {
        let r = rect_of(rt, key);
        let x = r[0] + r[2] / 2.0;
        let y = r[1] + r[3] / 2.0;
        rt.pointer_move(x, y);
        rt.frame(now);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        advance(rt, now + 0.1, 6);
    }

    fn long_demo_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        for idx in 1..=24u64 {
            let uid = idx * 2 - 1;
            let aid = idx * 2;
            room.entries.insert(
                uid,
                ClientEntry::User {
                    id: uid,
                    text: format!(
                        "Turn {idx}: please explain paragraph {idx} in enough detail to fill several lines of the conversation transcript."
                    ),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(1_700_000_000_000 + uid * 1000),
                    presentation: None,
                },
            );
            room.entries.insert(
                aid,
                ClientEntry::Assistant {
                    id: aid,
                    blocks: vec![ClientBlock::Text {
                        text: format!(
                            "Answer {idx}: here is a multi-line explanation for turn {idx}.\n\n- First detail for turn {idx}\n- Second detail for turn {idx}\n- Third detail for turn {idx}"
                        ),
                    }],
                    stop_reason: Some("stop".into()),
                    error: None,
                    model: Some("claude-sonnet-4-6".into()),
                    provider: Some("anthropic".into()),
                    at: Some(1_700_000_000_000 + aid * 1000),
                    partial: None,
                },
            );
            room.order.push(uid);
            room.order.push(aid);
        }
        room.entries_rev = room.entries_rev.wrapping_add(1);
        st
    }

    #[test]
    fn b119a_p057_jump_pill_hidden_at_bottom_and_shown_when_scrolled_to_top() {
        let mut rt = run(long_demo_state(), (1280.0, 800.0));
        let (_, max_y) = rt
            .scroll_max_f64("primary-scroll")
            .expect("transcript viewport must scroll");
        assert!(
            max_y > 900.0,
            "long demo transcript must be more than 1 screen tall (max_y={max_y})"
        );
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "jump pill must be hidden while at the bottom"
        );

        // Scroll to the top (more than 1 screen above the bottom).
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        advance(&mut rt, 3.0, 6);

        assert!(
            has_key(&rt, "primary-jump-pill"),
            "jump pill must appear when scrolled to the top"
        );
        assert!(
            has_text_containing(&rt, "Jump to bottom"),
            "jump pill must label itself 'Jump to bottom'"
        );
        assert!(
            !has_key(&rt, "primary-jump-dot"),
            "new-message dot must be absent before new entries arrive"
        );

        // New entry arrives while scrolled away -> dot appears.
        rt.update(|st, _| {
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            let new_id = 200;
            room.entries.insert(
                new_id,
                ClientEntry::User {
                    id: new_id,
                    text: "A new message arrived while reading earlier turns.".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(1_700_000_900_000),
                    presentation: None,
                },
            );
            room.order.push(new_id);
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        advance(&mut rt, 5.0, 4);

        assert!(
            has_key(&rt, "primary-jump-dot"),
            "new-message dot must appear when new entries arrive while scrolled away"
        );

        // Pressing the jump pill returns to the bottom and hides the pill.
        click_key(&mut rt, "primary-jump-pill", 7.0);
        advance(&mut rt, 9.0, 8);
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "jump pill must hide after jumping back to the bottom"
        );
        let (_, cur_y) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        let (_, end_y) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            end_y - cur_y < 10.0,
            "pressing Jump to bottom must scroll to the end (offset={cur_y}, max={end_y})"
        );
    }

    #[test]
    fn b119a_p058_approval_pending_pill_when_approval_out_of_view() {
        let mut st = long_demo_state();
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.approvals = vec![ApprovalRequest {
            id: "appr-b119a".into(),
            conversation_id: Some(101),
            tool: "bash".into(),
            subject: "cargo test".into(),
            reason: "Run tests".into(),
            command: Some("cargo test".into()),
            ..ApprovalRequest::default()
        }];

        let mut rt = run(st, (1280.0, 800.0));
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "approval pill must not show while the approval card is in view at the bottom"
        );

        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        advance(&mut rt, 3.0, 6);

        assert!(
            has_key(&rt, "primary-jump-pill"),
            "approval pill must appear when approval card is scrolled out of view"
        );
        assert!(
            has_text_containing(&rt, "Approval pending"),
            "pill must say 'Approval pending' for a pending approval"
        );

        click_key(&mut rt, "primary-jump-pill", 6.0);
        advance(&mut rt, 8.0, 8);
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "pressing the approval pill must scroll back to the approval and hide the pill"
        );

        // Ask-card (form approval) out of view shows "Question pending".
        rt.update(|st, tx| {
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.approvals = vec![ApprovalRequest {
                id: "ask-b119a".into(),
                conversation_id: Some(101),
                tool: "ask".into(),
                subject: "Pick a target".into(),
                reason: "".into(),
                form: Some(json!({
                    "title": "Pick a target",
                    "fields": [{
                        "name": "env",
                        "label": "Environment",
                        "choices": [{ "label": "Staging" }]
                    }]
                })),
                ..ApprovalRequest::default()
            }];
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        advance(&mut rt, 11.0, 6);
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "ask-card pill must appear when ask card is scrolled out of view"
        );
        assert!(
            has_text_containing(&rt, "Question pending"),
            "pill must say 'Question pending' for a pending ask card"
        );
    }

    #[test]
    fn b119a_p081_run_failed_box_with_no_answer_and_long_text_wraps_at_390() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let long_failure = format!(
            "Compaction failed because the upstream gateway returned an unexpected error payload: {}",
            "x".repeat(440)
        );
        assert!(long_failure.len() >= 500);

        if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            sess.failed = Some(true);
            sess.failure = Some(long_failure.clone());
        }
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        room.entries.insert(
            1,
            ClientEntry::User {
                id: 1,
                text: "Compact this session please".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(1_700_000_001_000),
                presentation: None,
            },
        );
        room.order = vec![1];
        room.entries_rev = room.entries_rev.wrapping_add(1);

        let rt = run(st, (390.0, 844.0));
        assert!(
            has_key(&rt, "primary-run-failure"),
            "run-failure error box must render when session failed with no answer"
        );
        assert!(
            has_text_containing(&rt, "Compaction failed because"),
            "run-failure box must include the session failure text"
        );
        assert_no_horizontal_overflow(&rt, "primary-run-failure", "P-081 run-failure at 390x844");

        // When the last turn is already an error assistant entry, do not duplicate the error box.
        let mut rt = rt;
        rt.update(|st, _| {
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.entries.insert(
                2,
                ClientEntry::Assistant {
                    id: 2,
                    blocks: vec![],
                    stop_reason: Some("error".into()),
                    error: Some("Provider failed".into()),
                    model: None,
                    provider: None,
                    at: Some(1_700_000_002_000),
                    partial: None,
                },
            );
            room.order.push(2);
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        advance(&mut rt, 3.0, 4);
        assert!(
            !has_key(&rt, "primary-run-failure"),
            "run-failure box must not duplicate an assistant error entry"
        );
    }

    #[test]
    fn b119a_p059_fork_banner_shows_source_title_or_fallback() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let source_id = st
            .app
            .sessions
            .iter()
            .find(|s| s.id != 101)
            .map(|s| s.id)
            .expect("second demo session");
        if let Some(src) = st.app.sessions.iter_mut().find(|s| s.id == source_id) {
            src.title = Some("Auth refactor".into());
        }
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.forked_from = Some(ForkRef {
            id: source_id,
            entry_id: Some(7),
        });

        let mut rt = run(st, (1280.0, 800.0));
        assert!(
            has_key(&rt, "primary-fork-banner"),
            "fork banner must render when forked_from is set"
        );
        assert!(
            has_text_containing(&rt, "Forked from Auth refactor"),
            "fork banner must show the source session title"
        );
        assert!(
            !has_text_containing(&rt, "entry #7"),
            "fork banner must not show raw entry ids"
        );

        // Scroll to the top so the fork banner is inside the viewport, then press it.
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        advance(&mut rt, 2.5, 4);
        click_key(&mut rt, "primary-fork-banner", 4.0);
        assert_eq!(
            rt.state.app.active_session,
            Some(source_id),
            "pressing the fork banner must switch to the source session"
        );

        // When the source session is not visible, show the fallback text.
        let mut st_hidden = DesktopState::new_with_demo(None, None, true);
        st_hidden.apply_scene("chat");
        let room = st_hidden.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.forked_from = Some(ForkRef {
            id: 999_999,
            entry_id: Some(42),
        });
        let rt_hidden = run(st_hidden, (1280.0, 800.0));
        assert!(
            has_text_containing(&rt_hidden, "Forked from another session"),
            "hidden source session must show 'Forked from another session'"
        );
    }

    #[test]
    fn b119a_t11_transcript_parts_preserve_block_order() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.thinking_mode = ThinkingMode::Open;
        st.app.fold_activity = false;

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();

        // Entry 1: [words, call, words]
        room.entries.insert(
            1,
            ClientEntry::Assistant {
                id: 1,
                blocks: vec![
                    ClientBlock::Text {
                        text: "BEFORE_CALL_WORDS".into(),
                    },
                    ClientBlock::ToolCall {
                        id: "call-mid".into(),
                        name: "bash".into(),
                        args: json!({ "command": "echo hi" }),
                        clipped: None,
                        partial: None,
                    },
                    ClientBlock::Text {
                        text: "AFTER_CALL_WORDS".into(),
                    },
                ],
                stop_reason: Some("stop".into()),
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            },
        );
        room.entries.insert(
            2,
            ClientEntry::ToolResult {
                id: 2,
                call_id: "call-mid".into(),
                name: "bash".into(),
                text: "hi".into(),
                is_error: false,
                at: None,
                details: None,
                clipped: None,
                images: None,
                partial: None,
            },
        );
        // Entry 3: [thinking, call, words]
        room.entries.insert(
            3,
            ClientEntry::Assistant {
                id: 3,
                blocks: vec![
                    ClientBlock::Thinking {
                        text: "THINKING_BEFORE_CALL".into(),
                        redacted: None,
                        partial: None,
                    },
                    ClientBlock::ToolCall {
                        id: "call-after-think".into(),
                        name: "read".into(),
                        args: json!({ "path": "Cargo.toml" }),
                        clipped: None,
                        partial: None,
                    },
                    ClientBlock::Text {
                        text: "FINAL_WORDS_AFTER_THINK".into(),
                    },
                ],
                stop_reason: Some("stop".into()),
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            },
        );
        room.entries.insert(
            4,
            ClientEntry::ToolResult {
                id: 4,
                call_id: "call-after-think".into(),
                name: "read".into(),
                text: "[package]".into(),
                is_error: false,
                at: None,
                details: None,
                clipped: None,
                images: None,
                partial: None,
            },
        );
        room.order = vec![1, 2, 3, 4];
        room.entries_rev = room.entries_rev.wrapping_add(1);

        let rt = run(st, (1280.0, 2400.0));
        let y_of_text = |needle: &str| -> f32 {
            rt.elements()
                .iter()
                .find(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
                .unwrap_or_else(|| panic!("missing element containing `{needle}`"))
                .rect[1]
        };

        let y_before = y_of_text("BEFORE_CALL_WORDS");
        let y_mid_group = rect_of(&rt, "primary-seg-grp-group-1-1")[1];
        let y_after = y_of_text("AFTER_CALL_WORDS");
        assert!(
            y_before < y_mid_group && y_mid_group < y_after,
            "[words, call, words] must draw in order: before={y_before}, group={y_mid_group}, after={y_after}"
        );

        let y_think = y_of_text("THINKING_BEFORE_CALL");
        let y_final = y_of_text("FINAL_WORDS_AFTER_THINK");
        assert!(
            y_think < y_final,
            "[thinking, call, words] must draw thinking above the final words: think={y_think}, final={y_final}"
        );
        let think_count = rt
            .elements()
            .iter()
            .filter(|e| {
                !e.exiting
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("THINKING_BEFORE_CALL"))
            })
            .count();
        assert_eq!(
            think_count, 1,
            "thinking block must appear once (in the activity group, not duplicated in the reply)"
        );
    }

    #[test]
    fn b119a_b117a_inline_artifact_memo_updates_when_deleted_without_entries_rev() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        room.artifacts = vec![SessionArtifact {
            id: "art-1".into(),
            title: "Status Board".into(),
            r#type: "html".into(),
            kind: None,
            group: None,
            current: 1,
            versions: 1,
            size: 120,
            updated_at: 1_700_000_000_000,
            ..SessionArtifact::default()
        }];
        room.artifacts_ended.clear();
        room.entries.insert(
            10,
            ClientEntry::Assistant {
                id: 10,
                blocks: vec![ClientBlock::ToolCall {
                    id: "call-art".into(),
                    name: "artifact".into(),
                    args: json!({ "id": "art-1", "title": "Status Board", "inline": true }),
                    clipped: None,
                    partial: None,
                }],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            },
        );
        room.entries.insert(
            11,
            ClientEntry::ToolResult {
                id: 11,
                call_id: "call-art".into(),
                name: "artifact".into(),
                text: "Published".into(),
                is_error: false,
                at: None,
                details: Some(json!({
                    "inline": true,
                    "id": "art-1",
                    "title": "Status Board",
                    "version": 1
                })),
                clipped: None,
                images: None,
                partial: None,
            },
        );
        room.order = vec![10, 11];
        room.entries_rev = room.entries_rev.wrapping_add(1);

        let mut rt = run(st, (1280.0, 800.0));
        assert!(
            has_key(&rt, "primary-iart-call-art-open"),
            "inline artifact card must show Open before deletion"
        );
        assert!(!has_text_containing(&rt, "This artifact was deleted."));

        // Incremental view deletes the artifact WITHOUT bumping `entries_rev`.
        rt.update(|st, _| {
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.artifacts.clear();
            room.artifacts_ended.insert("art-1".into(), 1);
        });
        advance(&mut rt, 3.0, 4);

        assert!(
            has_text_containing(&rt, "This artifact was deleted."),
            "inline artifact card must re-render as deleted even when entries_rev did not change"
        );
    }

    #[test]
    fn b119a_b219d_pending_shell_row_renders_in_transcript_with_stop() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools = vec![ClientToolSlot {
            call_id: "sh-slot-42".into(),
            name: "pocket.shell".into(),
            status: "running".into(),
            output: Some("compiling...".into()),
            details: Some(json!({ "command": "cargo check" })),
            task_id: Some(42),
        }];
        room.entries_rev = room.entries_rev.wrapping_add(1);

        let mut rt = run(st, (1280.0, 800.0));
        assert!(
            !has_key(&rt, "primary-empty"),
            "empty state must hide while a pending shell task is active"
        );
        assert!(
            has_key(&rt, "primary-sh-pending"),
            "pending shell container must render in transcript"
        );
        assert!(
            has_text_containing(&rt, "Running cargo check…"),
            "pending shell row must show the running command"
        );
        assert!(
            has_key(&rt, "primary-sh-pend-42-stop"),
            "pending shell row must show a Stop button"
        );

        // Once the finished shell entry arrives with the same task_id, the pending row disappears.
        rt.update(|st, _| {
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.entries.insert(
                50,
                ClientEntry::Shell {
                    id: 50,
                    command: "cargo check".into(),
                    output: "Finished".into(),
                    status: "done".into(),
                    code: Some(0),
                    truncated: Some(false),
                    by: None,
                    name: None,
                    task_id: Some(42),
                    context: None,
                },
            );
            room.order.push(50);
            room.live.tools.clear();
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        advance(&mut rt, 3.0, 4);

        assert!(
            !has_key(&rt, "primary-sh-pending"),
            "pending shell row must hide once the finished shell entry arrives"
        );
    }

    // T-53 (SE-01): a short session that grows past the window must follow its new rows.
    fn t53_push_turn(room: &mut pp_state::state::RoomState, idx: u64) {
        let uid = 1000 + idx * 2;
        let aid = uid + 1;
        room.entries.insert(
            uid,
            ClientEntry::User {
                id: uid,
                text: format!("T53 follow-up {idx}: one more question for the reply below."),
                images: 0,
                from: None,
                files: None,
                at: Some(1_700_001_000_000 + uid * 1000),
                presentation: None,
            },
        );
        room.entries.insert(
            aid,
            ClientEntry::Assistant {
                id: aid,
                blocks: vec![ClientBlock::Text {
                    text: format!(
                        "T53 answer {idx}.\n\n- First point of answer {idx}\n- Second point of answer {idx}\n- Third point of answer {idx}"
                    ),
                }],
                stop_reason: Some("stop".into()),
                error: None,
                model: None,
                provider: None,
                at: Some(1_700_001_000_000 + aid * 1000),
                partial: None,
            },
        );
        room.order.push(uid);
        room.order.push(aid);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    }

    fn t53_short_room(st: &mut DesktopState, conv: u64) {
        let room = st.app.rooms.get_mut(&conv).expect("t53 room");
        room.entries.clear();
        room.order.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        t53_push_turn(room, 0);
    }

    /// Adds turns 2 at a time, with frames between, until the content is 3 windows high.
    /// Returns the id of the newest entry and the next frame time.
    fn t53_grow(rt: &mut Runtime<DesktopState>, conv: u64, mut now: f64) -> (u64, f64) {
        let mut idx = 1u64;
        let mut last = 0;
        loop {
            rt.update(|st, _| {
                let room = st.app.rooms.get_mut(&conv).expect("t53 room");
                t53_push_turn(room, idx);
                t53_push_turn(room, idx + 1);
                last = *room.order.last().expect("entry");
            });
            idx += 2;
            advance(rt, now, 6);
            now += 2.0;
            let (_, max_y) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
            if max_y >= 2.0 * 800.0 || idx > 80 {
                break;
            }
        }
        (last, now)
    }

    /// Whether the element keyed `key` is wholly inside the transcript viewport, and a note.
    fn t53_in_view(rt: &Runtime<DesktopState>, key: &str) -> (bool, String) {
        let vp = rect_of(rt, "primary-scroll");
        let r = rect_of(rt, key);
        let inside = r[1] >= vp[1] - 0.5 && r[1] + r[3] <= vp[1] + vp[3] + 0.5;
        let (_, off) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        let (_, max) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
        let note = format!(
            "{key}: viewport={vp:?} rect={r:?} offset={off} max={max} pinned={:?}",
            rt.scroll_pinned("primary-scroll")
        );
        (inside, note)
    }

    /// The whole app (with its `poll`) on the chat scene: session 101 is long, and session 777
    /// has 1 short turn that fits the window.
    fn t53_app() -> Runtime<DesktopState> {
        let cfg = crate::worker::LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        };
        let mut rt = crate::build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let long_room = long_demo_state().app.rooms[&101].clone();
        rt.update(|st, _| {
            let mut short = long_room.clone();
            short.header.id = 777;
            st.app.rooms.insert(101, long_room);
            st.app.rooms.insert(777, short);
            st.app.sessions.push(pp_protocol::types::SessionListItem {
                id: 777,
                title: Some("Billing Webhook Retry Worker".into()),
                ..Default::default()
            });
            t53_short_room(st, 777);
        });
        advance(&mut rt, 0.5, 6);
        rt
    }

    /// The person reads session 101 at its top: the stick is released there.
    fn t53_read_top(rt: &mut Runtime<DesktopState>, now: f64) {
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        advance(rt, now, 6);
        let (_, off) = rt.scroll_offset_f64("primary-scroll").unwrap_or((1.0, 1.0));
        assert!(
            off < 1.0,
            "setup: session 101 must be read at its top (offset={off})"
        );
    }

    #[test]
    fn t53_short_session_sticks_when_it_grows() {
        let mut rt = t53_app();
        assert_eq!(rt.state.app.active_session, Some(101));
        t53_read_top(&mut rt, 3.0);

        // SE-01: open the short session after reading another one higher up.
        rt.update(|st, _| st.select_session(777));
        advance(&mut rt, 5.0, 6);
        assert_eq!(rt.state.app.active_session, Some(777));
        let (_, max_y) = rt.scroll_max_f64("primary-scroll").unwrap_or((1.0, 1.0));
        assert!(
            max_y < 1.0,
            "setup: the short session must fit the window (max={max_y})"
        );

        let (last, now) = t53_grow(&mut rt, 777, 7.0);
        let (_, max_y) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            max_y >= 1600.0,
            "setup: the content must grow to 3 windows high (max={max_y})"
        );
        let (inside, note) = t53_in_view(&rt, &format!("primary-entry-{last}"));
        assert!(
            inside,
            "the newest entry must be in view after the short session grew: {note}"
        );
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "no Jump to bottom pill while the view follows the bottom"
        );

        // A pending `!` row and its Stop button come into view too.
        rt.update(|st, _| {
            let room = st.app.rooms.get_mut(&777).expect("t53 room");
            room.live.tools = vec![ClientToolSlot {
                call_id: "sh-slot-53".into(),
                name: "pocket.shell".into(),
                status: "running".into(),
                output: Some("waiting...".into()),
                details: Some(json!({ "command": "cargo build --release" })),
                task_id: Some(53),
            }];
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        advance(&mut rt, now, 8);
        let (inside, note) = t53_in_view(&rt, "primary-sh-pend-53-stop");
        assert!(
            inside,
            "the pending `!` row's Stop button must come into view: {note}"
        );
    }

    #[test]
    fn t53_scrolled_up_does_not_jump() {
        let mut rt = t53_app();
        t53_read_top(&mut rt, 3.0);
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "setup: Jump to bottom must show while reading at the top"
        );

        let (last, _) = t53_grow(&mut rt, 101, 5.0);
        let (_, off) = rt.scroll_offset_f64("primary-scroll").unwrap_or((1.0, 1.0));
        assert!(
            off < 1.0,
            "new entries must not move a reader who scrolled up (offset={off})"
        );
        assert_eq!(rt.scroll_pinned("primary-scroll"), Some(false));
        let (inside, note) = t53_in_view(&rt, &format!("primary-entry-{last}"));
        assert!(!inside, "the newest entry must stay below the view: {note}");
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "Jump to bottom must still show after new entries came"
        );
        assert!(
            has_key(&rt, "primary-jump-dot"),
            "the New messages dot must show after new entries came"
        );
    }

    fn t77_user_entry(id: u64, body: &str) -> ClientEntry {
        ClientEntry::User {
            id,
            text: body.into(),
            images: 0,
            from: None,
            files: None,
            at: Some(1_700_000_000_000 + id * 1000),
            presentation: None,
        }
    }

    fn t77_presented_entry(
        id: u64,
        kind: &str,
        label: &str,
        summary: Option<&str>,
        body: &str,
    ) -> ClientEntry {
        ClientEntry::User {
            id,
            text: body.into(),
            images: 0,
            from: None,
            files: None,
            at: Some(1_700_000_000_000 + id * 1000),
            presentation: Some(pp_protocol::types::EntryPresentation {
                entry_kind: kind.into(),
                label: label.into(),
                summary: summary.map(str::to_string),
                clipped: None,
                prefixed: false,
            }),
        }
    }

    fn t77_clean_room(entries: Vec<ClientEntry>, history: Vec<ClientEntry>) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.entry_revs.clear();
        room.order.clear();
        room.history_entries.clear();
        room.history_has_more = false;
        room.history_next_before = None;
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        for entry in entries {
            let id = entry.id();
            room.order.push(id);
            room.entries.insert(id, entry);
        }
        room.history_entries = history;
        room.entries_rev = room.entries_rev.wrapping_add(1);
        st
    }

    #[test]
    fn empty_transcript_instructions_contrast_with_the_card() {
        let rt = run(t77_clean_room(vec![], vec![]), (1280.0, 800.0));
        let elements = rt.elements();
        let hint = elements
            .iter()
            .find(|e| !e.exiting && e.text.as_deref().is_some_and(|s| s.starts_with("Ask a question,")))
            .expect("empty transcript instructions");
        let card = &elements[hint.parent.unwrap()];
        assert!(crate::theme_kit::contrast_ratio(hint.text_color.unwrap(), card.fill) >= 4.5);
    }

    #[test]
    fn t77_x174_history_row_redraws_after_mode_change() {
        let st = t77_clean_room(
            vec![t77_presented_entry(
                11,
                "x.deploy.run",
                "Deploy",
                Some("live-run"),
                "Live deploy body text.",
            )],
            vec![t77_presented_entry(
                1,
                "x.deploy.run",
                "Deploy",
                Some("hist-run"),
                "History deploy body text.",
            )],
        );
        let mut rt = run(st, (960.0, 800.0));

        assert!(
            has_text_containing(&rt, "Deploy · hist-run"),
            "setup: folded history row must show its summary line"
        );
        assert!(
            !has_text_containing(&rt, "History deploy body text."),
            "setup: folded history row must hide its body"
        );
        assert!(
            !has_text_containing(&rt, "Live deploy body text."),
            "setup: folded live row must hide its body"
        );

        // External presentation_mode mutation without bumping entries_rev or entry_revs.
        rt.update(|s, _| {
            s.presentation_mode
                .insert("x.deploy.run".into(), "open".into());
        });
        advance(&mut rt, 3.0, 4);

        assert!(
            has_text_containing(&rt, "History deploy body text."),
            "X-174: pre-compaction history row must redraw after presentation_mode changes to open"
        );
        assert!(
            has_text_containing(&rt, "Live deploy body text."),
            "X-174: active user entry must redraw after presentation_mode changes to open"
        );

        // Switching to hidden must collapse both history and active entries into zero-height anchors.
        rt.update(|s, _| {
            s.presentation_mode
                .insert("x.deploy.run".into(), "hidden".into());
        });
        advance(&mut rt, 5.0, 4);

        assert!(
            !has_text_containing(&rt, "History deploy body text."),
            "X-174: history row must hide body when presentation_mode changes to hidden"
        );
        assert!(
            !has_text_containing(&rt, "Deploy · hist-run"),
            "X-174: history row must hide label when presentation_mode changes to hidden"
        );
        assert!(
            has_key(&rt, "primary-presented-1-anchor"),
            "X-174: hidden history row must keep its anchor element"
        );

        // Switching back to open and bumping history entry_rev must redraw updated history text.
        rt.update(|s, _| {
            s.presentation_mode
                .insert("x.deploy.run".into(), "open".into());
            let room = s.app.rooms.get_mut(&101).expect("room 101");
            room.history_entries[0] = t77_presented_entry(
                1,
                "x.deploy.run",
                "Deploy",
                Some("hist-run"),
                "History deploy updated text.",
            );
            let rev = room.entry_revs.entry(1).or_insert(0);
            *rev = rev.wrapping_add(1);
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        advance(&mut rt, 7.0, 4);

        assert!(
            has_text_containing(&rt, "History deploy updated text."),
            "X-174: history-row memo must include entry_rev so updated history entries redraw"
        );
    }

    #[inline(never)]
    fn t77_measure_gap_without_hidden() -> (f32, f32) {
        let st = t77_clean_room(
            vec![
                t77_user_entry(10, "First neighbour message"),
                t77_user_entry(30, "Second neighbour message"),
            ],
            vec![],
        );
        let rt = run(st, (960.0, 800.0));
        let r10 = rect_of(&rt, "primary-entry-10");
        let r30 = rect_of(&rt, "primary-entry-30");
        (r10[1], r30[1] - (r10[1] + r10[3]))
    }

    #[inline(never)]
    fn t77_measure_gap_with_middle_hidden() -> f32 {
        let mut st = t77_clean_room(
            vec![
                t77_user_entry(10, "First neighbour message"),
                t77_presented_entry(20, "x.deploy.run", "Deploy", Some("s"), "Hidden body"),
                t77_user_entry(30, "Second neighbour message"),
            ],
            vec![],
        );
        st.presentation_mode
            .insert("x.deploy.run".into(), "hidden".into());
        let rt = run(st, (960.0, 800.0));
        assert!(
            has_key(&rt, "primary-entry-20"),
            "X-174: hidden presented input must keep its entry anchor"
        );
        assert!(
            has_key(&rt, "primary-presented-20-anchor"),
            "X-174: hidden presented input must render its anchor element"
        );
        let anchor = rect_of(&rt, "primary-presented-20-anchor");
        assert!(
            anchor[3] <= 0.5,
            "X-174: hidden anchor must have zero height, got {anchor:?}"
        );
        let r10 = rect_of(&rt, "primary-entry-10");
        let r30 = rect_of(&rt, "primary-entry-30");
        r30[1] - (r10[1] + r10[3])
    }

    #[inline(never)]
    fn t77_measure_top_with_leading_hidden() -> f32 {
        let mut st = t77_clean_room(
            vec![
                t77_presented_entry(5, "x.deploy.run", "Deploy", Some("lead"), "Hidden lead"),
                t77_user_entry(10, "First neighbour message"),
                t77_user_entry(30, "Second neighbour message"),
            ],
            vec![],
        );
        st.presentation_mode
            .insert("x.deploy.run".into(), "hidden".into());
        let rt = run(st, (960.0, 800.0));
        assert!(
            has_key(&rt, "primary-entry-5"),
            "X-174: leading hidden presented input must keep its entry anchor"
        );
        rect_of(&rt, "primary-entry-10")[1]
    }

    #[inline(never)]
    fn t77_measure_gap_with_two_hidden() -> f32 {
        let mut st = t77_clean_room(
            vec![
                t77_user_entry(10, "First neighbour message"),
                t77_presented_entry(20, "x.deploy.run", "Deploy", Some("a"), "Hidden a"),
                t77_presented_entry(21, "x.deploy.run", "Deploy", Some("b"), "Hidden b"),
                t77_user_entry(30, "Second neighbour message"),
            ],
            vec![],
        );
        st.presentation_mode
            .insert("x.deploy.run".into(), "hidden".into());
        let rt = run(st, (960.0, 800.0));
        let r10 = rect_of(&rt, "primary-entry-10");
        let r30 = rect_of(&rt, "primary-entry-30");
        r30[1] - (r10[1] + r10[3])
    }

    #[inline(never)]
    fn t77_measure_history_gap_with_hidden() -> f32 {
        let mut st = t77_clean_room(
            vec![t77_user_entry(10, "Active message")],
            vec![
                t77_user_entry(1, "First history message"),
                t77_presented_entry(2, "x.deploy.run", "Deploy", Some("h"), "Hidden hist"),
                t77_user_entry(3, "Second history message"),
            ],
        );
        st.presentation_mode
            .insert("x.deploy.run".into(), "hidden".into());
        let rt = run(st, (960.0, 800.0));
        assert!(
            has_key(&rt, "primary-entry-2"),
            "X-174: hidden history entry must keep its anchor"
        );
        let r1 = rect_of(&rt, "primary-entry-1");
        let r3 = rect_of(&rt, "primary-entry-3");
        r3[1] - (r1[1] + r1[3])
    }

    #[test]
    fn t77_x174_hidden_anchor_adds_no_gap() {
        let (top_control, gap_control) = t77_measure_gap_without_hidden();
        assert!(
            gap_control > 4.0,
            "setup: neighbours must have a visible turn gap (got {gap_control})"
        );

        let gap_middle = t77_measure_gap_with_middle_hidden();
        assert!(
            (gap_middle - gap_control).abs() < 1.0,
            "X-174: hidden anchor between neighbours must not add an extra gap (with={gap_middle}, without={gap_control})"
        );

        let top_leading = t77_measure_top_with_leading_hidden();
        assert!(
            (top_leading - top_control).abs() < 1.0,
            "X-174: leading hidden anchor must not add a top gap (with={top_leading}, without={top_control})"
        );

        let gap_two = t77_measure_gap_with_two_hidden();
        assert!(
            (gap_two - gap_control).abs() < 1.0,
            "X-174: consecutive hidden anchors must not add extra gaps (with={gap_two}, without={gap_control})"
        );

        let gap_history = t77_measure_history_gap_with_hidden();
        assert!(
            (gap_history - gap_control).abs() < 1.0,
            "X-174: hidden anchor in history rows must not add an extra gap (with={gap_history}, without={gap_control})"
        );
    }

    #[inline(never)]
    fn t77_missing_active_with_server_message() {
        let st = t77_clean_room(vec![t77_user_entry(10, "Original active message")], vec![]);
        let mut rt = run(st, (960.0, 800.0));
        assert!(has_text_containing(&rt, "Original active message"));

        rt.update(|s, _| {
            pp_state::apply_server_event(
                &mut s.app,
                pp_protocol::types::ServerEvent::Missing(pp_protocol::types::MissingEvent {
                    conversation_id: 101,
                    message: "This session was removed.".into(),
                }),
            );
        });
        advance(&mut rt, 3.0, 4);

        assert_eq!(
            rt.state.app.active_session,
            Some(101),
            "ST-23: Missing must keep the active session route open"
        );
        assert!(
            rt.state.app.notices.is_empty(),
            "ST-23: Missing must not push a toast notice, got {:?}",
            rt.state.app.notices
        );
        assert!(
            has_text_containing(&rt, "This session was removed."),
            "ST-23: transcript must display the missing-session message in place"
        );
        assert!(
            !has_text_containing(&rt, "Original active message"),
            "ST-23: old transcript content must be cleared on Missing"
        );
        assert!(
            has_key(&rt, "primary-missing-home-btn"),
            "ST-23: missing-session pane must show a button to go Home"
        );
        assert!(
            has_text_containing(&rt, "All sessions"),
            "ST-23: Home button must use the web label 'All sessions'"
        );
        assert_no_horizontal_overflow(&rt, "primary-missing", "ST-23 missing session at 960x800");

        click_key(&mut rt, "primary-missing-home-btn", 6.0);
        assert_eq!(
            rt.state.app.active_session, None,
            "ST-23: pressing the Home button on the missing view must navigate Home"
        );
    }

    #[inline(never)]
    fn t77_missing_empty_fallback_and_other_id_silent() {
        let mut st = t77_clean_room(vec![t77_user_entry(10, "Still open transcript")], vec![]);
        let mut other = pp_state::RoomState::default();
        other.header.id = 202;
        st.app.rooms.insert(202, other);
        let mut rt = run(st, (390.0, 844.0));

        // Missing for a non-active session clears its cached room silently (no toast, route kept).
        rt.update(|s, _| {
            pp_state::apply_server_event(
                &mut s.app,
                pp_protocol::types::ServerEvent::Missing(pp_protocol::types::MissingEvent {
                    conversation_id: 202,
                    message: "This session is no longer shared with you.".into(),
                }),
            );
        });
        advance(&mut rt, 3.0, 4);

        assert_eq!(
            rt.state.app.active_session,
            Some(101),
            "ST-23: Missing for another session must not change active_session"
        );
        assert!(
            !rt.state.app.rooms.contains_key(&202),
            "ST-23: Missing for another session must drop its cached room"
        );
        assert!(
            rt.state.app.notices.is_empty(),
            "ST-23: Missing for another session must not push a toast"
        );
        assert!(
            has_text_containing(&rt, "Still open transcript"),
            "ST-23: Missing for another session must not disturb the open transcript"
        );

        // Missing for the active session with an empty message falls back to "This session is gone".
        rt.update(|s, _| {
            pp_state::apply_server_event(
                &mut s.app,
                pp_protocol::types::ServerEvent::Missing(pp_protocol::types::MissingEvent {
                    conversation_id: 101,
                    message: "   ".into(),
                }),
            );
        });
        advance(&mut rt, 5.0, 4);

        assert_eq!(rt.state.app.active_session, Some(101));
        assert!(rt.state.app.notices.is_empty());
        assert!(
            has_text_containing(&rt, "This session is gone"),
            "ST-23: empty Missing message must fall back to 'This session is gone'"
        );
        assert_no_horizontal_overflow(&rt, "primary-missing", "ST-23 fallback at 390x844");

        // Long unspaced server message wraps cleanly inside the narrow viewport.
        let long_msg = format!("SessionGone_{}", "x".repeat(480));
        rt.update(move |s, _| {
            pp_state::apply_server_event(
                &mut s.app,
                pp_protocol::types::ServerEvent::Missing(pp_protocol::types::MissingEvent {
                    conversation_id: 101,
                    message: long_msg,
                }),
            );
        });
        advance(&mut rt, 7.0, 4);
        assert!(has_text_containing(&rt, "SessionGone_"));
        assert_no_horizontal_overflow(&rt, "primary-missing", "ST-23 long message at 390x844");
    }

    #[test]
    fn t77_st23_missing_keeps_route_and_shows_message() {
        t77_missing_active_with_server_message();
        t77_missing_empty_fallback_and_other_id_silent();
    }

    #[inline(never)]
    fn t64_x145_run_session_place_scenario() {
        let mut rt = t53_app();
        // Add a second long session 202 so we can switch between two long sessions.
        rt.update(|st, _| {
            let mut room_b = st.app.rooms[&101].clone();
            room_b.header.id = 202;
            room_b.header.title = "Second long session".into();
            st.app.rooms.insert(202, room_b);
            st.app.sessions.push(pp_protocol::types::SessionListItem {
                id: 202,
                title: Some("Second long session".into()),
                ..Default::default()
            });
        });
        advance(&mut rt, 1.5, 6);

        assert_eq!(rt.state.app.active_session, Some(101));
        let (_, max_a) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            max_a > 1200.0,
            "setup: session 101 must be more than 1 screen tall (max_a={max_a})"
        );

        // Scroll session A (101) up to a mid-transcript offset far from the bottom.
        let place_a = 220.0_f64;
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant_f64("primary-scroll", 0.0, place_a);
        });
        advance(&mut rt, 3.0, 6);
        let (_, off_a_before) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            (off_a_before - place_a).abs() < 2.0,
            "setup: session 101 must be at {place_a}, got {off_a_before}"
        );
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "setup: Jump to bottom must show while reading higher up in session 101"
        );

        // Switch to unseen session B (202): must open at its bottom with stick_bottom armed.
        rt.update(|st, _| st.select_session(202));
        advance(&mut rt, 5.0, 6);
        assert_eq!(rt.state.app.active_session, Some(202));
        let (_, off_b) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        let (_, max_b) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            (max_b - off_b).abs() < 4.0,
            "X-145: unseen session B must open at its bottom (off={off_b}, max={max_b})"
        );
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "X-145: Jump to bottom must be hidden at the bottom of session B"
        );

        // Switch back to session A (101): must restore place_a, keep Jump to bottom, and not take focus.
        rt.update(|st, _| st.select_session(101));
        advance(&mut rt, 7.0, 6);
        assert_eq!(rt.state.app.active_session, Some(101));
        let (_, off_a_after) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            (off_a_after - place_a).abs() < 2.0,
            "X-145: returning to session A must restore its saved place {place_a}, got {off_a_after}"
        );
        assert_eq!(
            rt.scroll_pinned("primary-scroll"),
            Some(false),
            "X-145: restored session A must stay unpinned"
        );
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "X-145: Jump to bottom must show on return to a scrolled-up session"
        );
        assert_ne!(
            rt.presented_focus_key(),
            Some("primary-scroll"),
            "X-145: restoring a reading place must not take keyboard focus"
        );

        // Scroll B up too, then bounce between scrolled-up B and scrolled-up A: both keep their
        // own places and Jump to bottom stays visible.
        let place_b = 80.0_f64;
        rt.update(|st, _| st.select_session(202));
        advance(&mut rt, 9.0, 6);
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant_f64("primary-scroll", 0.0, place_b);
        });
        advance(&mut rt, 11.0, 6);

        rt.update(|st, _| st.select_session(101));
        advance(&mut rt, 13.0, 6);
        let (_, off_a_again) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            (off_a_again - place_a).abs() < 2.0,
            "X-145: session A must still restore {place_a} when coming from scrolled-up B, got {off_a_again}"
        );
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "X-145: Jump to bottom must show when switching from scrolled-up B to scrolled-up A"
        );

        rt.update(|st, _| st.select_session(202));
        advance(&mut rt, 15.0, 6);
        let (_, off_b_again) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            (off_b_again - place_b).abs() < 2.0,
            "X-145: session B must restore its own saved place {place_b}, got {off_b_again}"
        );
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "X-145: Jump to bottom must show on return to scrolled-up B"
        );

        // Return to A, jump to bottom via the pill, switch away and back -> A opens at bottom now.
        rt.update(|st, _| st.select_session(101));
        advance(&mut rt, 17.0, 6);
        click_key(&mut rt, "primary-jump-pill", 19.0);
        advance(&mut rt, 21.0, 8);
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "X-145: Jump to bottom must hide after jumping to bottom in A"
        );
        rt.update(|st, _| st.select_session(777));
        advance(&mut rt, 23.0, 6);
        rt.update(|st, _| st.select_session(101));
        advance(&mut rt, 25.0, 6);
        let (_, off_a_bottom) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        let (_, max_a_bottom) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            (max_a_bottom - off_a_bottom).abs() < 4.0,
            "X-145: session A left at its bottom must reopen at its bottom (off={off_a_bottom}, max={max_a_bottom})"
        );
        assert!(
            !has_key(&rt, "primary-jump-pill"),
            "X-145: Jump to bottom must stay hidden when reopening a session left at its bottom"
        );
    }

    #[test]
    fn t64_x145_place_kept_per_session() {
        t64_x145_run_session_place_scenario();
    }

    #[inline(never)]
    fn a11y25_sm03_check_ring_headroom() {
        let mut st = long_demo_state();
        st.app.demo_mode = false;
        st.transcript_limit = 100;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        let kit = crate::theme_kit::build_kit_cached_for_state(&st);
        let fr = kit
            .metrics
            .focus_ring
            .unwrap_or_else(|| rune_kit::FocusRingMetrics::kit(&kit));
        let ring_extent = fr.width + fr.offset.max(0.0);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..8 {
            clock += 0.05;
            rt.frame(clock);
        }

        let (_, max_y) = rt.scroll_max_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            max_y > 1200.0,
            "SM-03 setup: transcript must be taller than the viewport (max_y={max_y})"
        );

        let target = "primary-user-1-more";
        assert!(
            has_key(&rt, target),
            "SM-03 setup: `{target}` must be mounted in the transcript"
        );
        let mut steps = 0usize;
        let mut reached = false;
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some(target) {
                steps = step;
                reached = true;
                break;
            }
        }
        eprintln!(
            "a11y25_sm03_focus_scroll_keeps_ring_headroom: reached `{target}` in {steps} Tab steps"
        );
        assert!(
            reached,
            "SM-03: Tab must reach `{target}` within 400 steps (last focus: {:?})",
            rt.presented_focus_key()
        );
        // Settle any scroll glide.
        for _ in 0..16 {
            clock += 0.05;
            rt.frame(clock);
        }

        let (_, off_y) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
        assert!(
            off_y > 1.0,
            "SM-03 setup: `{target}` should sit past the top padding so scroll-into-view lands at off_y > 1 (got {off_y})"
        );

        let scroll_rect = crate::text_flow::check::rect_of(&rt, "primary-scroll");
        let btn_rect = crate::text_flow::check::rect_of(&rt, target);
        let headroom = btn_rect[1] - scroll_rect[1];
        assert!(
            headroom >= ring_extent,
            "SM-03: Tab scroll-into-view of `{target}` clipped its focus ring at top of `primary-scroll`: \
             btn_top={} scroll_top={} headroom={headroom:.2} < ring_extent={ring_extent:.2}",
            btn_rect[1],
            scroll_rect[1]
        );
    }

    #[test]
    fn a11y25_sm03_focus_scroll_keeps_ring_headroom() {
        a11y25_sm03_check_ring_headroom();
    }

    #[inline(never)]
    fn a11y27_sn04_check_jump_pill_clearance() {
        let mut st = long_demo_state();
        st.app.demo_mode = false;
        st.transcript_limit = 100;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        let kit = crate::theme_kit::build_kit_cached_for_state(&st);
        let fr = kit
            .metrics
            .focus_ring
            .unwrap_or_else(|| rune_kit::FocusRingMetrics::kit(&kit));
        let ring_extent = fr.width + fr.offset.max(0.0);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..8 {
            clock += 0.05;
            rt.frame(clock);
        }

        // Scroll to top so the floating "Jump to bottom" pill shows.
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        for _ in 0..6 {
            clock += 0.05;
            rt.frame(clock);
        }
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "SN-04 setup: `primary-jump-pill` must show when scrolled to top"
        );

        // Start inside the top of the transcript and Tab forward until a right-aligned
        // button (`primary-user-*-more`) triggers a bottom-edge scroll-into-view while the
        // Jump pill is still showing.
        rt.update(|_, tx| {
            tx.focus("primary-user-1-more", true);
        });
        for _ in 0..4 {
            clock += 0.05;
            rt.frame(clock);
        }

        let mut target: Option<String> = None;
        let mut steps = 0usize;
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            let (_, off_y) = rt.scroll_offset_f64("primary-scroll").unwrap_or((0.0, 0.0));
            if let Some(key) = rt.presented_focus_key()
                && key.starts_with("primary-user-")
                && key.ends_with("-more")
                && off_y > 10.0
                && has_key(&rt, "primary-jump-pill")
            {
                target = Some(key.to_string());
                steps = step;
                break;
            }
        }
        eprintln!(
            "a11y27_sn04_focused_control_not_under_jump_pill: reached {:?} in {steps} Tab steps",
            target
        );
        let target = target.unwrap_or_else(|| {
            panic!(
                "SN-04: Tab must reach a bottom-scrolled `primary-user-*-more` button while \
                 `primary-jump-pill` shows within 400 steps (last focus: {:?})",
                rt.presented_focus_key()
            )
        });

        // Settle any scroll glide.
        for _ in 0..16 {
            clock += 0.05;
            rt.frame(clock);
        }
        assert!(
            has_key(&rt, "primary-jump-pill"),
            "SN-04 setup: `primary-jump-pill` must still show after settling on `{target}`"
        );

        let btn_rect = crate::text_flow::check::rect_of(&rt, &target);
        let pill_rect = crate::text_flow::check::rect_of(&rt, "primary-jump-pill");
        let btn_bottom = btn_rect[1] + btn_rect[3];
        let pill_top = pill_rect[1];
        assert!(
            btn_bottom + ring_extent <= pill_top,
            "SN-04: Tab scroll-into-view left `{target}` (and its focus ring) under `primary-jump-pill`: \
             btn_rect={btn_rect:?} btn_bottom={btn_bottom:.2} ring_extent={ring_extent:.2} \
             pill_rect={pill_rect:?} pill_top={pill_top:.2}"
        );
    }

    #[test]
    fn a11y27_sn04_focused_control_not_under_jump_pill() {
        a11y27_sn04_check_jump_pill_clearance();
    }
}
