use std::collections::HashSet;

use pp_protocol::types::{
    ApprovalRequest, ClientBlock, ClientEntry, ClientToolSlot, LiveBlockItem, PersonSummary,
    SurfaceView, UserInfo,
};
use pp_state::{AppAction, RoomState, SendMode, ToolCallsPref};
use rune::{Align, Color, El, TextStyle, Tx, WakeKey, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::ui::markdown::reply_md;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

use super::TranscriptMetrics;
use super::activity::render_thinking_item;
use super::motion;
use super::tools::{extract_tool_subject, friendly_tool_label, tool_icon};
use super::wells::{render_ansi_well, status_pill};

// ---------------------------------------------------------------------------
// Live Streaming Section
// ---------------------------------------------------------------------------

/// The answer being written: its live thoughts, words, calls, and tool slots. `None` when it has
/// none yet. The live line draws apart, last (`render_live_tail`, X-120).
pub(super) fn render_live_section(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let mut any = false;
    let mut section = col()
        .key(format!("{pane_key}-live-sec"))
        .w_full()
        .min_w(0.0)
        .gap(metrics.block_gap)
        .transition(rune::Transition::none());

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

    let hide_running_tools = s.app.tool_calls == ToolCallsPref::OnlyWhenFinished;

    for (idx, block) in room.live_blocks.iter().enumerate() {
        match block {
            ClientBlock::Thinking {
                text: thought,
                redacted,
                partial,
            } => {
                if let Some(node) = render_thinking_item(
                    s,
                    room.header.id,
                    format!("live-thought-{idx}"),
                    thought,
                    redacted.unwrap_or(false),
                    partial.unwrap_or(true),
                    pane_key,
                    k,
                    t,
                ) {
                    section = section.child(motion::with_live_entrance(
                        node,
                        s,
                        pane_key,
                        &format!("live-thought:{idx}"),
                    ));
                    any = true;
                }
            }
            ClientBlock::Text { text: txt } if !txt.trim().is_empty() => {
                let md = reply_md(txt, s, Some(room.header.id), k)
                    .streaming(true)
                    .key(format!("{pane_key}-live-{idx}"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .build(k);
                let pi_avatar = el()
                    .key(format!("{pane_key}-live-{idx}-pi"))
                    .w(22.0)
                    .pt(1.0)
                    .child(
                        text("π")
                            .font(TextStyle::new(15.0, 700.0).lh(22.0))
                            .color(t.brand),
                    );
                let live_row = row()
                    .key(format!("{pane_key}-live-{idx}-row"))
                    .w_full()
                    .min_w(0.0)
                    .items_start()
                    .gap(8.0)
                    .child(pi_avatar)
                    .child(col().grow(1.0).min_w(0.0).child(md));
                section = section.child(motion::with_live_entrance(
                    live_row,
                    s,
                    pane_key,
                    &format!("live-text:{idx}"),
                ));
                any = true;
            }
            ClientBlock::ToolCall {
                id, name, args, ..
            } => {
                if hide_running_tools {
                    continue;
                }
                let already_in_slots = room.live.tools.iter().any(|slot| slot.call_id == *id);
                if !already_in_slots {
                    let (icon, icon_color) = tool_icon(name, t);
                    let display_name = friendly_tool_label(name, args);
                    let subj = extract_tool_subject(name, args);
                    let tc_motion_key = if id.is_empty() {
                        format!("live-tc:{idx}")
                    } else {
                        format!("live-tc:{id}")
                    };
                    let tc_row = row()
                        .key(format!("{pane_key}-live-tc-{idx}"))
                        .w_full()
                        .min_w(0.0)
                        .items_center()
                        .gap(8.0)
                        .px(10.0)
                        .py(7.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, mix(t.hair, t.brand, 0.4))
                        .child(icons::svg(icon, 13.5, icon_color))
                        .child(text(display_name).font(k.ty.ui_medium).color(t.text).truncate())
                        .child(
                            text(subj)
                                .font(k.ty.mono)
                                .color(t.muted)
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(status_pill(
                            format!("{pane_key}-live-tc-{idx}-st"),
                            "preparing",
                            t.brand,
                            t.brand_soft,
                            k,
                            t,
                        ));
                    section = section.child(motion::with_live_entrance(
                        tc_row,
                        s,
                        pane_key,
                        &tc_motion_key,
                    ));
                    any = true;
                }
            }
            ClientBlock::Text { .. } | ClientBlock::Unknown => {}
        }
    }

    for (idx, slot) in room.live.tools.iter().enumerate() {
        if !slot.call_id.is_empty() && paired_calls.contains(slot.call_id.as_str()) {
            continue;
        }
        // A `!` command's slot is its pending row (`shell::render_pending_shells`): draw it once.
        if is_shell_task_slot(slot) {
            continue;
        }
        if hide_running_tools && !slot.status.eq_ignore_ascii_case("waiting_approval") {
            continue;
        }
        let slot_id = if slot.call_id.is_empty() {
            format!("slot-{idx}")
        } else {
            slot.call_id.clone()
        };
        let card = render_live_tool_slot(s, slot, idx, pane_key, k, t);
        section = section.child(motion::with_live_entrance(
            card,
            s,
            pane_key,
            &format!("live-slot:{slot_id}"),
        ));
        any = true;
    }

    any.then_some(section)
}

fn is_shell_task_slot(slot: &ClientToolSlot) -> bool {
    slot.task_id.is_some()
        && (slot.name.eq_ignore_ascii_case("pocket.shell")
            || slot.name.eq_ignore_ascii_case("shell"))
}

/// The live line, while the room is busy or compacting; it draws last, under the approvals,
/// the run failure, and the post-turn footer (web `transcript.js:1967-1975`, X-120, X-153).
pub(super) fn render_live_tail(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let has_active_live_line = room.live.busy || !room.live.compactions.is_empty();
    if !has_active_live_line {
        return None;
    }
    observe_turn_exit(s, room);
    Some(render_live_line(s, room, pane_key, k, t))
}

fn render_live_tool_slot(
    s: &DesktopState,
    slot: &ClientToolSlot,
    idx: usize,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slot_id = if slot.call_id.is_empty() {
        format!("slot-{idx}")
    } else {
        slot.call_id.clone()
    };
    let (icon, icon_color) = tool_icon(&slot.name, t);
    let (st_label, st_fg, st_bg, border_tint) =
        if slot.status.eq_ignore_ascii_case("waiting_approval") {
            ("approval", t.warn, t.warn_soft, t.warn)
        } else if slot.status.eq_ignore_ascii_case("error")
            || slot.status.eq_ignore_ascii_case("failed")
        {
            ("error", t.err, t.err_soft, t.err)
        } else if slot.status.eq_ignore_ascii_case("done") {
            ("done", t.ok, t.ok_soft, t.ok)
        } else {
            ("running", t.brand, t.brand_soft, t.brand)
        };

    let header = row()
        .key(format!("{pane_key}-lt-{slot_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .child(icons::svg(icon, 13.5, icon_color))
        .child(text(slot.name.as_str()).font(k.ty.ui_medium).color(t.text).truncate())
        .child(el().grow(1.0))
        .child(status_pill(
            format!("{pane_key}-lt-{slot_id}-st"),
            st_label,
            st_fg,
            st_bg,
            k,
            t,
        ));

    let animate_height = !motion::is_reduced(s);
    let mut card = col()
        .key(format!("{pane_key}-lt-{slot_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, mix(t.hair, border_tint, 0.45))
        .clip_rounded(t.r_card);
    if animate_height {
        card = card.growth(motion::tool_card_growth_for(s));
    }
    card = card.child(header);

    let output_body = slot
        .output
        .as_deref()
        .filter(|o| !o.trim().is_empty())
        .map(|output| {
            col()
                .key(format!("{pane_key}-lt-{slot_id}-body"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .pt(2.0)
                .pb(10.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .transition(rune::Transition::none())
                .mount_whole()
                .child(render_ansi_well(
                    format!("{pane_key}-lt-{slot_id}-ansi"),
                    output,
                    k,
                    t,
                ))
        });

    if animate_height {
        let mut slot_el = col()
            .key(format!("{pane_key}-lt-{slot_id}-body-slot"))
            .w_full()
            .min_w(0.0)
            .streaming(true);
        if let Some(body) = output_body {
            slot_el = slot_el.child(body);
        } else {
            slot_el = slot_el.h(0.0);
        }
        card = card.child(slot_el);
    } else if let Some(body) = output_body {
        card = card.child(body);
    }

    card
}

/// Keyed wake handle for the 1-second elapsed/countdown redraw tick (P-085, P-086).
const LIVE_COUNTDOWN_WAKE_KEY: WakeKey = WakeKey::new(0x4C49_5645_4344);

/// Keyed wake handle for clearing the 450 ms turn-exit hand-off dot (P-083).
const LIVE_TURN_EXIT_WAKE_KEY: WakeKey = WakeKey::new(0x4C49_5645_4558);

/// How long the turn-exit hand-off dot stays visible after `busy` drops before an answer (P-083,
/// matching `usePresence(..., 450)` in `pi-pocket/web/transcript.js:1748-1750`).
pub(crate) const TURN_EXIT_HANDOFF_SECS: f64 = 0.45;

/// Visual tone for the live line's status dot and border tint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveTone {
    /// Active Pi work (`Thinking`, `Working`).
    Active,
    /// Context compaction (`Compacting context`).
    Compact,
    /// Waiting on a person (approval, question, or open interactive card).
    Waiting,
    /// Retrying after an error or waiting on a provider rate limit.
    Warn,
}

/// Pure label description for [`render_live_line`] (ported from `pi-pocket/web/transcript-live.js`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LiveLabel {
    pub text: String,
    pub tone: LiveTone,
    pub detail: Option<String>,
    pub countdown: Option<String>,
}

/// Viewer context needed to tell whether a pending question or approval waits on *this* person.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LiveViewer<'a> {
    pub user: Option<&'a UserInfo>,
    pub users: &'a [PersonSummary],
    pub approval_rule: Option<&'a str>,
}

impl<'a> LiveViewer<'a> {
    pub(crate) fn from_state(s: &'a DesktopState) -> Self {
        Self {
            user: (!s.app.user.id.is_empty() || !s.app.user.role.is_empty()).then_some(&s.app.user),
            users: &s.app.users,
            approval_rule: s.app.server_meta.approval_rule.as_deref(),
        }
    }
}

fn can_steer_role(role: &str) -> bool {
    !role.eq_ignore_ascii_case("viewer")
}

fn can_steer(s: &DesktopState) -> bool {
    can_steer_role(&s.app.user.role)
}

/// Formats a millisecond duration matching `formatDuration` in `pi-pocket/web/ui.js:1108-1120`.
pub(crate) fn format_live_duration(ms: u64) -> String {
    let seconds = ms.saturating_add(500) / 1000;
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {:02}m", seconds / 3600, (seconds / 60) % 60)
    }
}

/// Ceiling seconds remaining until `target_ms` (matches `Math.ceil((at - now) / 1000)` in
/// `pi-pocket/web/transcript-live.js:289`).
fn ceil_seconds_until(target_ms: u64, now_ms: u64) -> u64 {
    if target_ms <= now_ms {
        0
    } else {
        (target_ms - now_ms).div_ceil(1000)
    }
}

/// Who may use a card control (`whoWord` in `pi-pocket/web/surfaces-model.js:21-32`).
fn card_who_word(who: &str, by: &str) -> String {
    match who {
        "requester" => {
            if by.is_empty() {
                "the person Pi works for and the owner".to_string()
            } else {
                format!("{by} and the owner")
            }
        }
        "steer" => "guests who can steer and the owner".to_string(),
        "anyone" => "someone else".to_string(),
        _ => "the owner".to_string(),
    }
}

/// Returns `true` when an open surface is locked for the current user (`lockedFor` in
/// `pi-pocket/web/surfaces-model.js:34-40`).
fn surface_is_locked(surface: &SurfaceView) -> bool {
    surface.status == "open" && !surface.can.is_empty() && !surface.can.values().any(|&v| v)
}

/// Live-line waiting text for open interactive `ui` cards (`cardWaiting` in
/// `pi-pocket/web/surfaces-model.js:189-201`).
pub(crate) fn card_waiting(
    surfaces: &std::collections::HashMap<String, SurfaceView>,
) -> Option<String> {
    let mut waiting: Vec<&SurfaceView> = surfaces
        .values()
        .filter(|sv| sv.status == "open" && sv.waiting)
        .collect();
    if waiting.is_empty() {
        return None;
    }
    waiting.sort_by(|a, b| a.id.cmp(&b.id));
    if waiting.iter().any(|sv| !surface_is_locked(sv)) {
        Some("Waiting for input".to_string())
    } else {
        let first = waiting[0];
        Some(format!("Waiting for {}", card_who_word(&first.who, &first.by)))
    }
}

/// Splits pending questions from pending tool approvals and says whose answer/approval Pi waits
/// for (`pendingText` in `pi-pocket/web/transcript-live.js:57-82`).
fn pending_text(approvals: &[ApprovalRequest], viewer: LiveViewer<'_>) -> String {
    let has_questions = approvals.iter().any(|a| a.form.is_some());
    let has_approvals = approvals.iter().any(|a| a.form.is_none());

    if has_questions && has_approvals {
        return "Question and approval pending".to_string();
    }

    let me = viewer.user.filter(|u| !u.id.is_empty() && can_steer_role(&u.role));

    if has_questions {
        let yours = me.is_some_and(|m| {
            approvals
                .iter()
                .any(|a| a.requested_by.as_deref() == Some(m.id.as_str()))
        });
        return if yours {
            "Waiting for your answer".to_string()
        } else {
            "Waiting for an answer".to_string()
        };
    }

    let yours = me.is_some_and(|m| {
        approvals.iter().any(|a| {
            let requester_can_steer = a.requested_by.as_deref().is_some_and(|req| {
                viewer
                    .users
                    .iter()
                    .any(|u| u.id == req && can_steer_role(&u.role))
            });
            requester_can_steer
                && (m.role.eq_ignore_ascii_case("owner")
                    || (!a.owner_only.unwrap_or(false)
                        && (viewer.approval_rule != Some("others")
                            || a.requested_by.as_deref() != Some(m.id.as_str()))))
        })
    });

    if yours {
        "Waiting for your approval".to_string()
    } else {
        "Waiting for approval".to_string()
    }
}

fn last_live_block_is_non_thinking(room: &RoomState) -> bool {
    if let Some(last) = room.live_blocks.last() {
        return !matches!(last, ClientBlock::Thinking { .. });
    }
    room.live
        .generation
        .as_ref()
        .and_then(|g| g.message.as_ref())
        .and_then(|m| m.blocks.last())
        .is_some_and(|item| !matches!(item, LiveBlockItem::Thinking { .. }))
}

/// Pure `LiveLine` label rules with full viewer context (`pi-pocket/web/transcript-live.js:283-306`).
pub(crate) fn live_label_for(
    room: &RoomState,
    viewer: LiveViewer<'_>,
    now_ms: u64,
) -> LiveLabel {
    if !room.approvals.is_empty() {
        return LiveLabel {
            text: pending_text(&room.approvals, viewer),
            tone: LiveTone::Waiting,
            detail: None,
            countdown: None,
        };
    }

    if let Some(card_text) = card_waiting(&room.surfaces) {
        return LiveLabel {
            text: card_text,
            tone: LiveTone::Waiting,
            detail: None,
            countdown: None,
        };
    }

    if let Some(limit) = &room.live.limit {
        let countdown = if limit.probing {
            "trying now".to_string()
        } else {
            let rem_ms = limit.until.saturating_sub(now_ms);
            format!("next try in {}", format_live_duration(rem_ms))
        };
        let detail = (!limit.reason.trim().is_empty()).then(|| limit.reason.trim().to_string());
        return LiveLabel {
            text: "Waiting to retry".to_string(),
            tone: LiveTone::Warn,
            detail,
            countdown: Some(countdown),
        };
    }

    if let Some(gen_state) = &room.live.generation
        && let Some(retry) = &gen_state.retry
    {
        let attempt = gen_state.attempt.saturating_add(1);
        let secs = ceil_seconds_until(retry.at, now_ms);
        let countdown = if secs > 0 {
            format!("in {secs}s (attempt {attempt})")
        } else {
            format!("(attempt {attempt})")
        };
        let detail = (!retry.error.trim().is_empty()).then(|| retry.error.trim().to_string());
        return LiveLabel {
            text: "Retrying".to_string(),
            tone: LiveTone::Warn,
            detail,
            countdown: Some(countdown),
        };
    }

    if !room.live.compactions.is_empty() {
        return LiveLabel {
            text: "Compacting context".to_string(),
            tone: LiveTone::Compact,
            detail: None,
            countdown: None,
        };
    }

    let working = room
        .live
        .tools
        .iter()
        .any(|slot| !slot.status.eq_ignore_ascii_case("done"));
    if working || last_live_block_is_non_thinking(room) {
        LiveLabel {
            text: "Working".to_string(),
            tone: LiveTone::Active,
            detail: None,
            countdown: None,
        }
    } else {
        LiveLabel {
            text: "Thinking".to_string(),
            tone: LiveTone::Active,
            detail: None,
            countdown: None,
        }
    }
}

/// Pure `LiveLine` label rules without viewer identity (`live_label(room, now)`).
#[allow(dead_code)]
pub(crate) fn live_label(room: &RoomState, now_ms: u64) -> LiveLabel {
    live_label_for(room, LiveViewer::default(), now_ms)
}

/// Computes when the active run started (`runStart` in `pi-pocket/web/transcript-live.js:17-54`).
pub(crate) fn compute_run_start(
    room: &RoomState,
    prev: Option<(Option<u64>, u64)>,
    now_ms: u64,
) -> Option<(Option<u64>, u64)> {
    if !room.live.busy {
        return None;
    }

    let entries: Vec<&ClientEntry> = room
        .order
        .iter()
        .filter_map(|id| room.entries.get(id))
        .collect();

    let last_user_idx = entries
        .iter()
        .rposition(|e| matches!(e, ClientEntry::User { .. }));
    let newest = last_user_idx.map(|i| entries[i]);
    let newest_id = newest.map(ClientEntry::id);
    let newest_at = newest.and_then(|e| match e {
        ClientEntry::User { at, .. } => *at,
        _ => None,
    });

    let finished = |from: usize, to: usize| -> bool {
        entries.get(from..to).is_some_and(|slice| {
            slice.iter().any(|e| {
                matches!(
                    e,
                    ClientEntry::Assistant { stop_reason, .. }
                        if stop_reason.as_deref() != Some("toolUse")
                )
            })
        })
    };

    let begin = || -> (Option<u64>, u64) {
        let answered = last_user_idx.is_some_and(|idx| finished(idx + 1, entries.len()));
        let sent = if answered {
            None
        } else {
            newest_at.map(|ts| now_ms.min(ts))
        };
        (newest_id, sent.unwrap_or(now_ms))
    };

    let seen = match prev {
        None => begin(),
        Some((prev_msg, prev_at)) if prev_msg != newest_id => {
            let before = prev_msg
                .and_then(|pid| entries.iter().position(|e| e.id() == pid));
            let target_idx = last_user_idx.unwrap_or(entries.len());
            if before.is_some_and(|b| b < target_idx && finished(b + 1, target_idx)) {
                begin()
            } else {
                (newest_id, prev_at)
            }
        }
        Some(same) => same,
    };

    Some(seen)
}

fn demo_reference_now_ms(s: &DesktopState, room: &RoomState) -> u64 {
    let mut best = s.app.running_board.as_ref().map_or(0, |rb| rb.now);
    for sess in &s.app.sessions {
        best = best.max(sess.updated_at.max(sess.ended_at.unwrap_or(0)));
    }
    for entry in room.entries.values() {
        let ts = match entry {
            ClientEntry::User { at, .. }
            | ClientEntry::Assistant { at, .. }
            | ClientEntry::ToolResult { at, .. } => at.unwrap_or(0),
            _ => 0,
        };
        best = best.max(ts);
    }
    best
}

/// Frame-time-driven epoch timestamp in ms for elapsed/countdown rendering.
///
/// Quantized to whole seconds (`now_secs.floor()`) to match `tick_live_line`'s 1-second redraw
/// boundary so mid-second `Tx::live_only` checks never see elapsed/countdown drift (SD-02).
pub(crate) fn live_now_ms(s: &DesktopState, room: &RoomState) -> u64 {
    let tick_secs = if s.now_secs.is_finite() {
        s.now_secs.floor()
    } else {
        0.0
    };
    if let Some((base_ms, base_secs)) = s.live_clock_anchor.get() {
        let base_tick = if base_secs.is_finite() {
            base_secs.floor()
        } else {
            0.0
        };
        let delta_ms = ((tick_secs - base_tick).max(0.0) * 1000.0).round() as u64;
        return base_ms.saturating_add(delta_ms);
    }
    let base_ms = if s.app.demo_mode {
        demo_reference_now_ms(s, room)
    } else {
        crate::notify::now_ms()
    };
    s.live_clock_anchor.set(Some((base_ms, tick_secs)));
    base_ms
}

/// Returns `true` while the live line displays a ticking timer (run elapsed time, retry countdown,
/// or rate-limit next-try countdown) and therefore needs a 1-second redraw wake.
pub(crate) fn live_needs_second_tick(room: &RoomState, now_ms: u64) -> bool {
    if room.live.busy {
        return true;
    }
    if let Some(limit) = &room.live.limit
        && !limit.probing
        && limit.until > now_ms
    {
        return true;
    }
    room.live
        .generation
        .as_ref()
        .and_then(|g| g.retry.as_ref())
        .is_some_and(|r| r.at > now_ms)
}

/// Returns `true` when the latest run was stopped before Pi produced a final assistant answer
/// (P-082, SE-02): true when `session.stopped.at` is at or after the start of the last run and
/// the last run has no final assistant answer (an assistant entry with non-empty text whose
/// `stopReason` is not `"toolUse"`), and no assistant entry that already renders its own
/// aborted/error footer.
pub(crate) fn is_stopped_early(s: &DesktopState, room: &RoomState) -> bool {
    if room.live.busy || !room.live.compactions.is_empty() {
        return false;
    }
    let Some(stopped_at) = s
        .app
        .session_by_id(room.header.id)
        .and_then(|sess| sess.stopped.as_ref())
        .map(|stopped| stopped.at)
    else {
        return false;
    };
    let Some((last_user_pos, Some(user_at))) =
        room.order
            .iter()
            .enumerate()
            .rev()
            .find_map(|(idx, id)| match room.entries.get(id) {
                Some(ClientEntry::User { at, .. }) => Some((idx, *at)),
                _ => None,
            })
    else {
        return false;
    };
    if stopped_at < user_at {
        return false;
    }
    for id in &room.order[last_user_pos + 1..] {
        match room.entries.get(id) {
            Some(ClientEntry::Assistant {
                blocks,
                stop_reason,
                error,
                ..
            }) => {
                let has_text = blocks
                    .iter()
                    .any(|b| matches!(b, ClientBlock::Text { text } if !text.trim().is_empty()));
                let is_tool_use = stop_reason.as_deref() == Some("toolUse");
                let has_own_end = matches!(stop_reason.as_deref(), Some("aborted" | "error"))
                    || error.as_deref().is_some_and(|e| !e.trim().is_empty());
                if (has_text && !is_tool_use) || has_own_end {
                    return false;
                }
            }
            Some(ClientEntry::Reset { .. }) => return false,
            _ => {}
        }
    }
    true
}

fn active_failure_present(s: &DesktopState, room: &RoomState) -> bool {
    if room.live.busy {
        return false;
    }
    let last_said_error = room.order.iter().rev().find_map(|id| match room.entries.get(id) {
        Some(ClientEntry::Assistant { stop_reason, .. }) => {
            Some(stop_reason.as_deref() == Some("error"))
        }
        Some(ClientEntry::User { .. }) => Some(false),
        _ => None,
    });
    if last_said_error == Some(true) {
        return false;
    }
    s.app
        .session_by_id(room.header.id)
        .is_some_and(|sess| {
            sess.failed == Some(true)
                && sess
                    .failure
                    .as_deref()
                    .is_some_and(|f| !f.trim().is_empty())
        })
}

fn observe_turn_exit(s: &DesktopState, room: &RoomState) {
    let conv_id = room.header.id;
    let newest_user_id = room
        .order
        .last()
        .and_then(|id| room.entries.get(id))
        .and_then(|e| match e {
            ClientEntry::User { id, .. } => Some(*id),
            _ => None,
        });
    let mut map = s.live_turn_exit.borrow_mut();
    let entry = map.entry(conv_id).or_insert((None, None));
    if room.live.busy {
        entry.0 = newest_user_id;
        entry.1 = None;
    } else if let Some(prev_uid) = entry.0.take()
        && newest_user_id == Some(prev_uid)
    {
        entry.1 = Some((prev_uid, s.now_secs));
    }
}

/// Returns `true` during the 450 ms hand-off window after a busy run with a newest user entry
/// drops `busy` before an answer, failure, compaction, or `stoppedEarly` arrives (P-083).
pub(crate) fn turn_exit_dot_active(s: &DesktopState, room: &RoomState) -> bool {
    observe_turn_exit(s, room);
    if room.live.busy
        || !room.live.compactions.is_empty()
        || is_stopped_early(s, room)
        || active_failure_present(s, room)
    {
        if let Some(slot) = s.live_turn_exit.borrow_mut().get_mut(&room.header.id) {
            slot.1 = None;
        }
        return false;
    }
    let newest_id = room.order.last().copied();
    let mut map = s.live_turn_exit.borrow_mut();
    let Some(slot) = map.get_mut(&room.header.id) else {
        return false;
    };
    let Some((ending_uid, started_at)) = slot.1 else {
        return false;
    };
    let elapsed = s.now_secs - started_at;
    if newest_id == Some(ending_uid)
        && elapsed.is_finite()
        && (0.0..TURN_EXIT_HANDOFF_SECS).contains(&elapsed)
    {
        true
    } else {
        slot.1 = None;
        false
    }
}

impl DesktopState {
    /// Advances live-line countdown / elapsed redraw wakes and turn-exit hand-off expiry on
    /// frame clock `now`. Schedules a 1-second wake ONLY while a countdown/elapsed timer shows.
    /// Called from `poll`.
    pub(crate) fn tick_live_line(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now_secs = now;
        let mut changed = false;

        // Runs on every poll: read the active room in place, never clone it.
        let Some(room) = self.app.active_room().filter(|_| self.workspace_board.is_none()) else {
            tx.cancel_wake(LIVE_COUNTDOWN_WAKE_KEY);
            tx.cancel_wake(LIVE_TURN_EXIT_WAKE_KEY);
            self.live_last_tick_sec = None;
            return false;
        };

        let conv_id = room.header.id;
        if live_needs_second_tick(room, live_now_ms(self, room)) && now.is_finite() {
            let sec = now.floor() as i64;
            tx.wake_at_key(LIVE_COUNTDOWN_WAKE_KEY, now.floor() + 1.0);
            if self.live_last_tick_sec != Some(sec) {
                self.live_last_tick_sec = Some(sec);
                changed = true;
            }
        } else {
            tx.cancel_wake(LIVE_COUNTDOWN_WAKE_KEY);
            self.live_last_tick_sec = None;
        }

        // Advance turn-exit hand-off dot expiry (450 ms window).
        let exit_due = {
            let mut map = self.live_turn_exit.borrow_mut();
            if let Some(slot) = map.get_mut(&conv_id)
                && let Some((_, started_at)) = slot.1
            {
                let due = started_at + TURN_EXIT_HANDOFF_SECS;
                if now >= due || !now.is_finite() {
                    slot.1 = None;
                    changed = true;
                    None
                } else {
                    Some(due)
                }
            } else {
                None
            }
        };
        match exit_due {
            Some(due) => tx.wake_at_key(LIVE_TURN_EXIT_WAKE_KEY, due),
            None => tx.cancel_wake(LIVE_TURN_EXIT_WAKE_KEY),
        }

        changed
    }
}

/// Renders the quiet `"Stopped."` + **Continue** line when a turn was aborted before Pi wrote its
/// first assistant reply (P-082, matching `pi-pocket/web/transcript.js:1957-1966`).
pub(crate) fn render_stopped_early_line(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let mut line = row()
        .key(format!("{pane_key}-stopped-early"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .flex_wrap()
        .gap(10.0)
        .pt(2.0)
        .child(
            text("Stopped.")
                .key(format!("{pane_key}-stopped-early-label"))
                .font(k.ty.small)
                .color(t.muted),
        );

    if can_steer(s) {
        let continue_visual = row()
            .key(format!("{pane_key}-stopped-early-continue"))
            .min_w(24.0)
            .min_h(24.0)
            .items_center()
            .justify_center()
            .gap(5.0)
            .px(10.0)
            .py(4.0)
            .radius(t.r_control)
            .fill(t.card_raised)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .border(1.0, t.hair_strong)
            .child(text("Continue").font(k.ty.small_medium).color(t.text))
            .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.text).a11y_hidden());
        line = line.child(sheet_button(
            continue_visual,
            "Continue",
            false,
            k,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Submit {
                    id: conv_id,
                    text: "Continue".to_string(),
                    mode: SendMode::FollowUp,
                });
            },
        ));
    }

    line
}

/// Renders the quiet turn-exit hand-off dot held for 450 ms when `busy` drops before an answer
/// (P-083, matching `turn-exit` in `pi-pocket/web/transcript.js:1949-1956`).
pub(crate) fn render_turn_exit_dot(pane_key: &str, t: &PocketTokens) -> El {
    row()
        .key(format!("{pane_key}-turn-exit"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .px(12.0)
        .py(7.0)
        .child(
            el().key(format!("{pane_key}-turn-exit-dot"))
                .size(8.0, 8.0)
                .radius(t.r_round)
                .fill(t.muted),
        )
}

/// Renders either the stopped-before-answer quiet line (P-082) or the turn-exit hand-off dot
/// (P-083) when the room is idle.
///
/// `D:ui/transcript/mod.rs` draws it after the run failure box, above the live line.
pub(crate) fn render_post_turn_footer(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if is_stopped_early(s, room) {
        Some(render_stopped_early_line(s, room, pane_key, k, t))
    } else if turn_exit_dot_active(s, room) {
        Some(render_turn_exit_dot(pane_key, t))
    } else {
        None
    }
}

/// The live line's dot with its 4 pt soft ring (web `.live-dot`, `web/style.css:4600-4612`): it
/// pulses, 1.8 s (OWN-1c), except while a call waits for a person
/// (`.live-line.waiting .live-dot`, `web/style.css:4621-4625`).
fn live_dot(pane_key: &str, color: Color, waiting: bool, t: &PocketTokens) -> El {
    let key = format!("{pane_key}-liveline-dot");
    if waiting {
        el().key(key)
            .size(8.0, 8.0)
            .radius(t.r_round)
            .fill(color)
            .box_shadow(rune::Shadow {
                x: 0.0,
                y: 0.0,
                blur: 0.0,
                spread: 4.0,
                color: t.warn_soft,
                inset: false,
            })
            .a11y_hidden()
    } else {
        crate::ui::working_mark::working_mark(
            crate::ui::working_mark::WorkingKind::LivePulse,
            8.0,
            color,
            &key,
            t,
        )
    }
}

fn tone_color(tone: LiveTone, t: &PocketTokens) -> Color {
    match tone {
        LiveTone::Active => t.brand,
        LiveTone::Compact => t.spark,
        LiveTone::Waiting | LiveTone::Warn => t.warn,
    }
}

#[derive(Clone, Copy)]
struct LiveBtnStyle {
    fg: Color,
    bg: Color,
    hover_bg: Color,
    border: Color,
}

fn live_action_button(
    key: String,
    label: &str,
    icon: Option<&'static rune::Icon>,
    style: LiveBtnStyle,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut btn = row()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .items_center()
        .justify_center()
        .gap(5.0)
        .px(9.0)
        .py(4.0)
        .radius(t.r_control)
        .fill(style.bg)
        .hover_fill(style.hover_bg)
        .press_fill(k.c.pressed)
        .border(1.0, style.border);
    if let Some(glyph) = icon {
        btn = btn.child(icons::svg(glyph, 11.5, style.fg).a11y_hidden());
    }
    let body = btn.child(text(label).font(k.ty.small_medium).color(style.fg));
    sheet_button(body, label, false, k, on_press)
}

fn render_live_line(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let now_ms = live_now_ms(s, room);
    let viewer = LiveViewer::from_state(s);
    let label = live_label_for(room, viewer, now_ms);
    let dot_color = tone_color(label.tone, t);

    let is_waiting = label.tone == LiveTone::Waiting;
    let limit = (!is_waiting).then_some(room.live.limit.as_ref()).flatten();
    let is_limit = limit.is_some();

    // Track per-conversation run start time (P-085).
    let run_start_ms = {
        let mut starts = s.live_run_starts.borrow_mut();
        let prev = starts.get(&conv_id).copied();
        match compute_run_start(room, prev, now_ms) {
            Some(seen) => {
                starts.insert(conv_id, seen);
                Some(seen.1)
            }
            None => {
                starts.remove(&conv_id);
                None
            }
        }
    };

    let elapsed_text = run_start_ms.map(|start| {
        let dur = format_live_duration(now_ms.saturating_sub(start));
        if is_limit {
            format!("run time {dur}")
        } else {
            dur
        }
    });

    let steer = can_steer(s);
    let mut top = row()
        .key(format!("{pane_key}-liveline-top"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .flex_wrap()
        .gap(8.0)
        .child(live_dot(pane_key, dot_color, is_waiting, t))
        .child(
            text(&label.text)
                .key(format!("{pane_key}-liveline-state"))
                .font(k.ty.ui_medium)
                .color(t.text)
                .flow(),
        );

    if let Some(cd) = &label.countdown {
        let cd_color = if is_limit { t.warn } else { t.muted };
        top = top.child(
            text(cd)
                .key(format!("{pane_key}-liveline-countdown"))
                .font(k.ty.small_medium)
                .color(cd_color)
                .flow(),
        );
    }

    if let Some(elapsed) = &elapsed_text {
        // Fixed width sized to hold "88m 88s" / "88h 88m" (or "run time 88m 88s" during rate-limit
        // waits) with tabular figures and right alignment so ticking seconds never shift the live
        // line's layout rect (SD-02).
        let elapsed_font = k.ty.small.features("'tnum' 1");
        let elapsed_w = if is_limit {
            (elapsed_font.size * 9.5).ceil()
        } else {
            (elapsed_font.size * 5.0).ceil()
        };
        top = top.child(
            text(elapsed)
                .key(format!("{pane_key}-liveline-elapsed"))
                .font(elapsed_font)
                .color(t.faint)
                .min_w(elapsed_w)
                .align(Align::End),
        );
    }

    if !is_limit
        && !is_waiting
        && let Some(tps) = room.stats.tokens_per_sec.filter(|v| *v > 0.0)
    {
        top = top.child(
            text(format!("{tps:.0} tok/s"))
                .key(format!("{pane_key}-liveline-tps"))
                .font(k.ty.small)
                .color(t.faint),
        );
    }

    if !is_limit && steer {
        top = top
            .child(el().key(format!("{pane_key}-liveline-sp")).grow(1.0).min_w(0.0))
            .child(live_action_button(
                format!("{pane_key}-liveline-stop"),
                "Stop",
                Some(&icons::STOP),
                LiveBtnStyle {
                    fg: t.err,
                    bg: t.err_soft,
                    hover_bg: mix(t.err_soft, t.err, 0.22),
                    border: mix(t.hair, t.err, 0.5),
                },
                k,
                t,
                move |state: &mut DesktopState| {
                    state.dispatch(AppAction::Abort(conv_id));
                },
            ));
    }

    let mut card = col()
        .key(format!("{pane_key}-liveline"))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .px(12.0)
        .py(6.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, mix(t.hair, dot_color, 0.32))
        .on_unmount(|_st: &mut DesktopState, tx: &mut Tx| {
            tx.cancel_wake(LIVE_COUNTDOWN_WAKE_KEY);
            tx.live_only();
        })
        .child(top);

    // Rate-limit reason or retry error detail (collapsible single line → wrapped full text).
    if let Some(detail) = &label.detail {
        let why_open = s
            .live_why_expanded
            .get(&conv_id)
            .is_some_and(|saved| saved == detail);
        let detail_for_toggle = detail.clone();
        let detail_text_el = if why_open {
            text(detail.as_str())
                .key(format!("{pane_key}-liveline-why-text"))
                .font(k.ty.small)
                .color(t.muted)
                .flow()
        } else {
            text(detail.as_str())
                .key(format!("{pane_key}-liveline-why-text"))
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
        };
        let why_visual = col()
            .key(format!("{pane_key}-liveline-why"))
            .w_full()
            .min_w(0.0)
            .min_h(24.0)
            .justify_center()
            .child(detail_text_el);
        card = card.child(
            sheet_button(
                why_visual,
                detail.as_str(),
                false,
                k,
                move |st: &mut DesktopState| {
                    if st
                        .live_why_expanded
                        .get(&conv_id)
                        .is_some_and(|saved| saved == &detail_for_toggle)
                    {
                        st.live_why_expanded.remove(&conv_id);
                    } else {
                        st.live_why_expanded
                            .insert(conv_id, detail_for_toggle.clone());
                    }
                },
            )
            .expanded(why_open),
        );
    }

    // Rate-limit actions: Retry now (unless probing), Switch model, Stop (P-087).
    if let Some(lim) = limit
        && steer
    {
        let retry_inflight = s.live_retry_inflight.contains(&conv_id);
        let mut actions_row = row()
            .key(format!("{pane_key}-liveline-limit-actions"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .flex_wrap()
            .gap(6.0);

        if !lim.probing {
            let retry_label = if retry_inflight {
                "Trying…"
            } else {
                "Retry now"
            };
            actions_row = actions_row.child(live_action_button(
                format!("{pane_key}-liveline-retry-now"),
                retry_label,
                Some(&icons::RELOAD),
                LiveBtnStyle {
                    fg: t.warn,
                    bg: t.warn_soft,
                    hover_bg: mix(t.warn_soft, t.warn, 0.22),
                    border: mix(t.hair, t.warn, 0.5),
                },
                k,
                t,
                move |st: &mut DesktopState| {
                    if st.live_retry_inflight.insert(conv_id) {
                        st.send_command(BackendCommand::RetryLimit { conv_id });
                    }
                },
            ));
        }

        actions_row = actions_row
            .child(live_action_button(
                format!("{pane_key}-liveline-switch-model"),
                "Switch model",
                Some(&icons::CPU),
                LiveBtnStyle {
                    fg: t.text,
                    bg: t.card_raised,
                    hover_bg: k.c.hover,
                    border: t.hair_strong,
                },
                k,
                t,
                move |st: &mut DesktopState| {
                    st.open_overlay(Overlay::ModelPicker);
                },
            ))
            .child(live_action_button(
                format!("{pane_key}-liveline-stop"),
                "Stop",
                Some(&icons::STOP),
                LiveBtnStyle {
                    fg: t.err,
                    bg: t.err_soft,
                    hover_bg: mix(t.err_soft, t.err, 0.22),
                    border: mix(t.hair, t.err, 0.5),
                },
                k,
                t,
                move |st: &mut DesktopState| {
                    st.dispatch(AppAction::Abort(conv_id));
                },
            ));

        card = card.child(actions_row);
    }

    card
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        ApprovalRequest, ClientBlock, ClientEntry, ClientToolSlot, LiveCompaction, LiveGeneration,
        LiveLimit, PersonSummary, RetryInfo, SessionListItem, SessionStopped, SurfaceView,
        UserInfo,
    };
    use pp_state::RoomState;
    use rune::Tx;
    use serde_json::json;

    use crate::app_state::DesktopState;

    use super::{
        LiveLabel, LiveTone, LiveViewer, TURN_EXIT_HANDOFF_SECS, compute_run_start,
        format_live_duration, is_stopped_early, live_label, live_label_for,
        live_needs_second_tick, turn_exit_dot_active,
    };

    const NOW: u64 = 1_760_000_100_000;

    fn make_user(id: &str, role: &str) -> UserInfo {
        UserInfo {
            id: id.into(),
            name: id.into(),
            role: role.into(),
            ..Default::default()
        }
    }

    fn make_person(id: &str, role: &str) -> PersonSummary {
        PersonSummary {
            id: id.into(),
            name: id.into(),
            role: role.into(),
            online: true,
            avatar: None,
            last_seen: None,
            sessions: None,
        }
    }

    #[test]
    fn b219b_p084_live_label_thinking_working_compacting() {
        let mut room = RoomState::default();
        room.live.busy = true;

        // Default busy with no blocks/tools → Thinking
        assert_eq!(
            live_label(&room, NOW),
            LiveLabel {
                text: "Thinking".into(),
                tone: LiveTone::Active,
                detail: None,
                countdown: None,
            }
        );

        // Trailing thinking block → still Thinking
        room.live_blocks.push(ClientBlock::Thinking {
            text: "hmm".into(),
            redacted: None,
            partial: Some(true),
        });
        assert_eq!(live_label(&room, NOW).text, "Thinking");

        // Trailing non-thinking block → Working
        room.live_blocks.push(ClientBlock::Text {
            text: "Hello".into(),
        });
        assert_eq!(live_label(&room, NOW).text, "Working");
        assert_eq!(live_label(&room, NOW).tone, LiveTone::Active);

        // Active tool slot → Working (even with no live blocks)
        room.live_blocks.clear();
        room.live.tools.push(ClientToolSlot {
            call_id: "c1".into(),
            task_id: None,
            name: "bash".into(),
            status: "running".into(),
            output: None,
            details: None,
        });
        assert_eq!(live_label(&room, NOW).text, "Working");

        // Finished tool slot only → Thinking
        room.live.tools[0].status = "done".into();
        assert_eq!(live_label(&room, NOW).text, "Thinking");

        // Compaction active → Compacting context
        room.live.compactions.push(LiveCompaction {
            reason: "threshold".into(),
            blocking: true,
            attempt: 0,
            retry: None,
        });
        assert_eq!(
            live_label(&room, NOW),
            LiveLabel {
                text: "Compacting context".into(),
                tone: LiveTone::Compact,
                detail: None,
                countdown: None,
            }
        );
    }

    #[test]
    fn b219b_p084_live_label_approval_and_question_mine_vs_other() {
        let owner = make_user("u-owner", "owner");
        let guest = make_user("u-guest", "collaborator");
        let viewer_user = make_user("u-view", "viewer");
        let users = vec![
            make_person("u-owner", "owner"),
            make_person("u-guest", "collaborator"),
            make_person("u-view", "viewer"),
        ];

        // Tool approval requested by guest
        let mut room = RoomState::default();
        room.approvals.push(ApprovalRequest {
            id: "a1".into(),
            tool: "bash".into(),
            requested_by: Some("u-guest".into()),
            owner_only: Some(false),
            form: None,
            ..Default::default()
        });

        // Owner can approve → Waiting for your approval
        let owner_ctx = LiveViewer {
            user: Some(&owner),
            users: &users,
            approval_rule: Some("others"),
        };
        let lbl = live_label_for(&room, owner_ctx, NOW);
        assert_eq!(lbl.text, "Waiting for your approval");
        assert_eq!(lbl.tone, LiveTone::Waiting);

        // Guest with approvalRule = "others" cannot approve their own call → Waiting for approval
        let guest_others = LiveViewer {
            user: Some(&guest),
            users: &users,
            approval_rule: Some("others"),
        };
        assert_eq!(
            live_label_for(&room, guest_others, NOW).text,
            "Waiting for approval"
        );

        // Guest with approvalRule != "others" CAN approve → Waiting for your approval
        let guest_any = LiveViewer {
            user: Some(&guest),
            users: &users,
            approval_rule: Some("any"),
        };
        assert_eq!(
            live_label_for(&room, guest_any, NOW).text,
            "Waiting for your approval"
        );

        // ownerOnly approval: guest sees Waiting for approval, owner sees Waiting for your approval
        room.approvals[0].owner_only = Some(true);
        assert_eq!(
            live_label_for(&room, guest_any, NOW).text,
            "Waiting for approval"
        );
        assert_eq!(
            live_label_for(&room, owner_ctx, NOW).text,
            "Waiting for your approval"
        );

        // Viewer sees Waiting for approval
        let viewer_ctx = LiveViewer {
            user: Some(&viewer_user),
            users: &users,
            approval_rule: None,
        };
        assert_eq!(
            live_label_for(&room, viewer_ctx, NOW).text,
            "Waiting for approval"
        );

        // Question pending (form = Some)
        let mut q_room = RoomState::default();
        q_room.approvals.push(ApprovalRequest {
            id: "q1".into(),
            requested_by: Some("u-guest".into()),
            form: Some(json!({ "title": "Pick one", "fields": [] })),
            ..Default::default()
        });
        assert_eq!(
            live_label_for(&q_room, guest_any, NOW).text,
            "Waiting for your answer"
        );
        assert_eq!(
            live_label_for(&q_room, owner_ctx, NOW).text,
            "Waiting for an answer"
        );
        assert_eq!(
            live_label_for(&q_room, viewer_ctx, NOW).text,
            "Waiting for an answer"
        );

        // Mixed question + approval → Question and approval pending
        q_room.approvals.push(ApprovalRequest {
            id: "a2".into(),
            tool: "bash".into(),
            requested_by: Some("u-owner".into()),
            form: None,
            ..Default::default()
        });
        assert_eq!(
            live_label_for(&q_room, owner_ctx, NOW).text,
            "Question and approval pending"
        );
    }

    #[test]
    fn b219b_p084_live_label_card_waiting() {
        let mut room = RoomState::default();
        room.live.busy = true;

        // Open waiting card unlocked for this user → Waiting for input
        let mut can_yes = HashMap::new();
        can_yes.insert("submit".into(), true);
        room.surfaces.insert(
            "s1".into(),
            SurfaceView {
                id: "s1".into(),
                status: "open".into(),
                waiting: true,
                who: "requester".into(),
                by: "Sam".into(),
                can: can_yes,
                ..Default::default()
            },
        );
        let lbl = live_label(&room, NOW);
        assert_eq!(lbl.text, "Waiting for input");
        assert_eq!(lbl.tone, LiveTone::Waiting);

        // Open waiting card locked for this user → Waiting for Sam and the owner
        let mut can_no = HashMap::new();
        can_no.insert("submit".into(), false);
        room.surfaces.get_mut("s1").unwrap().can = can_no;
        let lbl_locked = live_label(&room, NOW);
        assert_eq!(lbl_locked.text, "Waiting for Sam and the owner");
        assert_eq!(lbl_locked.tone, LiveTone::Waiting);

        // Closed card is ignored → falls back to Thinking
        room.surfaces.get_mut("s1").unwrap().status = "done".into();
        assert_eq!(live_label(&room, NOW).text, "Thinking");
    }

    #[test]
    fn b219b_p086_p087_live_label_retry_and_rate_limit() {
        // Retry attempt 2 (0-indexed attempt = 1) in 12 s with error text
        let mut room = RoomState::default();
        room.live.busy = true;
        room.live.generation = Some(LiveGeneration {
            attempt: 1,
            message: None,
            retry: Some(RetryInfo {
                at: NOW + 12_000,
                error: "HTTP 529 Overloaded".into(),
            }),
        });
        assert_eq!(
            live_label(&room, NOW),
            LiveLabel {
                text: "Retrying".into(),
                tone: LiveTone::Warn,
                detail: Some("HTTP 529 Overloaded".into()),
                countdown: Some("in 12s (attempt 2)".into()),
            }
        );

        // Retry when countdown reaches 0 → drops `in Ns`, keeps attempt number
        assert_eq!(
            live_label(&room, NOW + 15_000).countdown.as_deref(),
            Some("(attempt 2)")
        );

        // Rate limited takes priority over retry
        room.live.limit = Some(LiveLimit {
            provider: "anthropic".into(),
            model_id: Some("claude-sonnet-4-6".into()),
            kind: "rate".into(),
            until: NOW + 75_000,
            reset_at: None,
            reason: "Rate limit exceeded on anthropic".into(),
            tries: 2,
            probing: false,
        });
        assert_eq!(
            live_label(&room, NOW),
            LiveLabel {
                text: "Waiting to retry".into(),
                tone: LiveTone::Warn,
                detail: Some("Rate limit exceeded on anthropic".into()),
                countdown: Some("next try in 1m 15s".into()),
            }
        );

        // While probing, countdown reads "trying now"
        room.live.limit.as_mut().unwrap().probing = true;
        assert_eq!(
            live_label(&room, NOW).countdown.as_deref(),
            Some("trying now")
        );
    }

    #[test]
    fn b219b_p085_elapsed_run_start_and_duration_formatting() {
        assert_eq!(format_live_duration(0), "0s");
        assert_eq!(format_live_duration(12_000), "12s");
        assert_eq!(format_live_duration(65_000), "1m 05s");
        assert_eq!(format_live_duration(3_660_000), "1h 01m");

        let mut room = RoomState::default();
        room.live.busy = true;
        room.order = vec![1];
        room.entries.insert(
            1,
            ClientEntry::User {
                id: 1,
                text: "hi".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(NOW - 14_000),
                presentation: None,
            },
        );
        let first = compute_run_start(&room, None, NOW).expect("busy run start");
        assert_eq!(first, (Some(1), NOW - 14_000));

        // Steer during the same run keeps the original clock
        room.order.push(2);
        room.entries.insert(
            2,
            ClientEntry::User {
                id: 2,
                text: "also do X".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(NOW - 2_000),
                presentation: None,
            },
        );
        let steered = compute_run_start(&room, Some(first), NOW).expect("steered run start");
        assert_eq!(steered, (Some(2), NOW - 14_000));

        // Idle clears run start
        room.live.busy = false;
        assert!(compute_run_start(&room, Some(steered), NOW).is_none());
    }

    #[test]
    fn b219b_p085_p086_tick_live_line_schedules_redraw_only_while_active() {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.live_clock_anchor.set(Some((NOW, 0.0)));
        st.app.active_session = Some(7);
        let mut room = RoomState::default();
        room.header.id = 7;
        room.live.busy = false;
        st.app.rooms.insert(7, room);

        let mut tx = Tx::default();
        assert!(!st.tick_live_line(0.2, &mut tx));
        assert!(!live_needs_second_tick(st.app.rooms.get(&7).unwrap(), NOW));

        // Turn on a retry countdown → ticks once per whole second
        st.app.rooms.get_mut(&7).unwrap().live.generation = Some(LiveGeneration {
            attempt: 1,
            message: None,
            retry: Some(RetryInfo {
                at: NOW + 12_000,
                error: "timeout".into(),
            }),
        });
        assert!(live_needs_second_tick(st.app.rooms.get(&7).unwrap(), NOW));
        assert!(st.tick_live_line(0.2, &mut tx), "first tick on sec 0");
        assert!(
            !st.tick_live_line(0.8, &mut tx),
            "same whole second must not request extra rebuild"
        );
        assert!(st.tick_live_line(1.0, &mut tx), "next whole second redraws");

        st.workspace_board = Some(crate::app_state::WorkspaceBoard::Running);
        assert!(!st.tick_live_line(2.0, &mut tx));
        assert!(st.live_last_tick_sec.is_none());
        st.workspace_board = None;
        assert!(st.tick_live_line(2.1, &mut tx));

        // Once countdown clears, ticking stops
        st.app.rooms.get_mut(&7).unwrap().live.generation = None;
        assert!(!st.tick_live_line(3.0, &mut tx));
        assert!(st.live_last_tick_sec.is_none());
    }

    #[test]
    fn b219b_p082_p083_stopped_early_and_turn_exit_handoff_dot() {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.now_secs = 1.0;
        let mut room = RoomState::default();
        room.header.id = 9;
        room.live.busy = true;
        room.order = vec![10];
        room.entries.insert(
            10,
            ClientEntry::User {
                id: 10,
                text: "run tests".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(NOW - 5_000),
                presentation: None,
            },
        );
        st.app.sessions.push(SessionListItem {
            id: 9,
            ..Default::default()
        });

        // While busy: neither stoppedEarly nor turn-exit dot is active
        assert!(!is_stopped_early(&st, &room));
        assert!(!turn_exit_dot_active(&st, &room));

        // Busy drops before session list reports stopped → turn-exit hand-off dot shows for 450 ms
        room.live.busy = false;
        assert!(turn_exit_dot_active(&st, &room));
        st.now_secs = 1.0 + TURN_EXIT_HANDOFF_SECS - 0.05;
        assert!(turn_exit_dot_active(&st, &room));

        // Once session.stopped arrives at >= user.at → stoppedEarly activates and dot clears
        st.app.sessions[0].stopped = Some(SessionStopped {
            by: "user".into(),
            who: None,
            note: None,
            at: NOW - 1_000,
        });
        assert!(is_stopped_early(&st, &room));
        assert!(!turn_exit_dot_active(&st, &room));

        // If stopped.at < user.at, stoppedEarly is false
        st.app.sessions[0].stopped.as_mut().unwrap().at = NOW - 10_000;
        assert!(!is_stopped_early(&st, &room));
    }

    #[test]
    fn b219b_p082_p083_stopped_early_continue_and_turn_exit_dot_headless() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
        use crate::worker::BackendCommand;
        use pp_state::{AppAction, SendMode};
        use rune::{Env, Runtime};

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.now_secs = 1.0;

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.live.limit = None;
        room.live.compactions.clear();
        room.order = vec![9200];
        room.entries.clear();
        room.entries.insert(
            9200,
            ClientEntry::User {
                id: 9200,
                text: "check status".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(NOW - 4_000),
                presentation: None,
            },
        );
        assert!(!turn_exit_dot_active(&st, st.app.rooms.get(&101).unwrap()));
        st.app.rooms.get_mut(&101).unwrap().live.busy = false;
        if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            sess.stopped = None;
        }

        let view = |s: &DesktopState, cx: &mut rune::Cx<DesktopState>| -> rune::El {
            let k = build_kit_cached_for_state(s);
            crate::theme_kit::apply_view_defaults(cx, &k);
            let t = *k.ext::<PocketTokens>();
            let r = s.app.rooms.get(&101).expect("room 101");
            let footer = super::render_post_turn_footer(s, r, "primary", &k, &t)
                .unwrap_or_else(|| rune::el().key("primary-no-footer"));
            rune::col()
                .key("b219b-wrap")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .child(footer)
        };

        let mut rt = Runtime::new(st, view, (390.0, 844.0), Env::new(true, 1.0));
        rt.frame(1.1);
        let has_key = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        let has_text = |rt: &Runtime<DesktopState>, text: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some(text))
        };

        assert!(
            has_key(&rt, "primary-turn-exit-dot"),
            "P-083: turn-exit hand-off dot must appear during 450ms handoff"
        );
        assert!(
            !has_key(&rt, "primary-liveline-stop"),
            "P-083: hand-off dot must never show Stop button"
        );

        if let Some(sess) = rt.state.app.sessions.iter_mut().find(|s| s.id == 101) {
            sess.stopped = Some(SessionStopped {
                by: "user".into(),
                who: None,
                note: None,
                at: NOW - 1_000,
            });
        }
        rt.invalidate();
        rt.frame(1.2);
        assert!(
            !has_key(&rt, "primary-turn-exit-dot"),
            "P-083: hand-off dot must clear once stoppedEarly arrives"
        );
        assert!(has_text(&rt, "Stopped."), "P-082: quiet Stopped. line");
        assert!(
            has_key(&rt, "primary-stopped-early-continue"),
            "P-082: Continue button"
        );
        assert_no_horizontal_overflow(
            &rt,
            "primary-stopped-early",
            "B2-19b P-082 stopped-early line at 390x844",
        );

        while cmd_rx.try_recv().is_ok() {}
        rt.click("primary-stopped-early-continue");
        let mut continues = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let BackendCommand::App(AppAction::Submit { id, text, mode }) = cmd {
                continues.push((id, text, mode));
            }
        }
        assert_eq!(
            continues,
            vec![(101, "Continue".to_string(), SendMode::FollowUp)],
            "P-082: Continue must submit FollowUp `Continue`"
        );
    }

    #[test]
    fn t54_stop_after_tool_call_shows_stopped_footer() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use crate::worker::BackendCommand;
        use pp_state::{AppAction, InspectorTab, SendMode};
        use rune::{Env, Runtime};

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::None;
        st.now_secs = 1.0;

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = false;
        room.live.limit = None;
        room.live.compactions.clear();
        room.live.tools.clear();
        room.live_blocks.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.entries.clear();
        room.order = vec![9300, 9301, 9302];
        room.entries.insert(
            9300,
            ClientEntry::User {
                id: 9300,
                text: "run bash check".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(NOW - 5_000),
                presentation: None,
            },
        );
        room.entries.insert(
            9301,
            ClientEntry::Assistant {
                id: 9301,
                blocks: vec![ClientBlock::ToolCall {
                    id: "call-bash-1".into(),
                    name: "bash".into(),
                    args: json!({ "command": "sleep 5" }),
                    clipped: None,
                    partial: None,
                }],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(NOW - 4_000),
                partial: None,
            },
        );
        room.entries.insert(
            9302,
            ClientEntry::ToolResult {
                id: 9302,
                call_id: "call-bash-1".into(),
                name: "bash".into(),
                text: "Command aborted".into(),
                is_error: true,
                at: Some(NOW - 1_500),
                details: None,
                clipped: None,
                images: None,
                partial: None,
            },
        );
        room.entries_rev = room.entries_rev.wrapping_add(1);

        if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            sess.stopped = Some(SessionStopped {
                by: "user".into(),
                who: None,
                note: None,
                at: NOW - 1_000,
            });
            sess.failed = None;
            sess.failure = None;
        }

        // Pure predicate must hold after tool calls with no final assistant text.
        assert!(
            is_stopped_early(&st, st.app.rooms.get(&101).unwrap()),
            "SE-02: stop after tool calls before a final answer must set is_stopped_early"
        );

        // False cases still hold: busy, compacting, stopped.at < user.at.
        {
            let mut busy_room = st.app.rooms.get(&101).unwrap().clone();
            busy_room.live.busy = true;
            assert!(
                !is_stopped_early(&st, &busy_room),
                "busy hides stopped footer"
            );

            let mut compact_room = st.app.rooms.get(&101).unwrap().clone();
            compact_room.live.compactions.push(LiveCompaction {
                reason: "threshold".into(),
                blocking: true,
                attempt: 0,
                retry: None,
            });
            assert!(
                !is_stopped_early(&st, &compact_room),
                "compacting hides stopped footer"
            );

            // Intermediate text with stopReason = toolUse is not a final answer.
            let mut mid_text_room = st.app.rooms.get(&101).unwrap().clone();
            if let Some(ClientEntry::Assistant { blocks, .. }) =
                mid_text_room.entries.get_mut(&9301)
            {
                blocks.insert(
                    0,
                    ClientBlock::Text {
                        text: "Let me run that command.".into(),
                    },
                );
            }
            assert!(
                is_stopped_early(&st, &mid_text_room),
                "SE-02: assistant text with stopReason=toolUse is not a final answer"
            );

            // Assistant with stopReason=aborted already renders its own Stopped. + Continue.
            let mut aborted_room = st.app.rooms.get(&101).unwrap().clone();
            aborted_room.order.push(9303);
            aborted_room.entries.insert(
                9303,
                ClientEntry::Assistant {
                    id: 9303,
                    blocks: vec![],
                    stop_reason: Some("aborted".into()),
                    error: None,
                    model: None,
                    provider: None,
                    at: Some(NOW - 1_000),
                    partial: None,
                },
            );
            assert!(
                !is_stopped_early(&st, &aborted_room),
                "SE-02: assistant entry with stopReason=aborted already renders its own footer"
            );
        }

        // Full headless render_root must show Stopped. and working Continue button.
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let has_key = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        let has_text = |rt: &Runtime<DesktopState>, txt: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some(txt))
        };

        assert!(
            has_text(&rt, "Stopped."),
            "SE-02: Stopped. label must render after tool call stop"
        );
        assert!(
            has_key(&rt, "primary-stopped-early-continue"),
            "SE-02: Continue button must render after tool call stop"
        );
        assert_no_horizontal_overflow(
            &rt,
            "primary-stopped-early",
            "T-54 SE-02 stopped-early footer after tool call",
        );

        while cmd_rx.try_recv().is_ok() {}
        rt.click("primary-stopped-early-continue");
        let mut continues = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let BackendCommand::App(AppAction::Submit { id, text, mode }) = cmd {
                continues.push((id, text, mode));
            }
        }
        assert_eq!(
            continues,
            vec![(101, "Continue".to_string(), SendMode::FollowUp)],
            "SE-02: Continue must submit FollowUp `Continue`"
        );
    }

    #[test]
    fn t54_answer_after_stop_hides_footer() {
        use pp_state::InspectorTab;
        use rune::{Env, Runtime};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::None;
        st.now_secs = 1.0;

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = false;
        room.live.limit = None;
        room.live.compactions.clear();
        room.live.tools.clear();
        room.live_blocks.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.entries.clear();
        room.order = vec![9400, 9401, 9402, 9403];
        room.entries.insert(
            9400,
            ClientEntry::User {
                id: 9400,
                text: "run bash check".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(NOW - 6_000),
                presentation: None,
            },
        );
        room.entries.insert(
            9401,
            ClientEntry::Assistant {
                id: 9401,
                blocks: vec![ClientBlock::ToolCall {
                    id: "call-bash-2".into(),
                    name: "bash".into(),
                    args: json!({ "command": "echo hi" }),
                    clipped: None,
                    partial: None,
                }],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(NOW - 5_000),
                partial: None,
            },
        );
        room.entries.insert(
            9402,
            ClientEntry::ToolResult {
                id: 9402,
                call_id: "call-bash-2".into(),
                name: "bash".into(),
                text: "hi".into(),
                is_error: false,
                at: Some(NOW - 4_000),
                details: None,
                clipped: None,
                images: None,
                partial: None,
            },
        );
        room.entries.insert(
            9403,
            ClientEntry::Assistant {
                id: 9403,
                blocks: vec![ClientBlock::Text {
                    text: "All checks completed cleanly.".into(),
                }],
                stop_reason: Some("stop".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(NOW - 1_000),
                partial: None,
            },
        );
        room.entries_rev = room.entries_rev.wrapping_add(1);

        if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            sess.stopped = Some(SessionStopped {
                by: "user".into(),
                who: None,
                note: None,
                at: NOW - 3_000,
            });
            sess.failed = None;
            sess.failure = None;
        }

        assert!(
            !is_stopped_early(&st, st.app.rooms.get(&101).unwrap()),
            "SE-02: final assistant answer after stop must hide stopped-early footer"
        );

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let has_key = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        assert!(
            !has_key(&rt, "primary-stopped-early"),
            "SE-02: stopped-early footer must not render after a final answer"
        );
        assert!(
            !has_key(&rt, "primary-stopped-early-continue"),
            "SE-02: Continue button must not render after a final answer"
        );
    }

    #[test]
    fn t54_elapsed_rect_is_stable() {
        use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
        use pp_state::InspectorTab;
        use rune::{Env, Runtime};

        let render_width = |elapsed_secs: u64, viewport: (f32, f32)| -> (f32, String) {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.demo_mode = false;
            st.app.inspector = InspectorTab::None;
            st.now_secs = 0.0;
            st.live_clock_anchor.set(Some((NOW, 0.0)));

            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.live.busy = true;
            room.live.limit = None;
            room.live.compactions.clear();
            room.live.tools.clear();
            room.live_blocks.clear();
            room.approvals.clear();
            room.surfaces.clear();
            room.entries.clear();
            room.order = vec![9500];
            room.entries.insert(
                9500,
                ClientEntry::User {
                    id: 9500,
                    text: "run".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(NOW - elapsed_secs * 1_000),
                    presentation: None,
                },
            );
            room.entries_rev = room.entries_rev.wrapping_add(1);

            let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
            for step in 0..3 {
                rt.frame(step as f64 * 0.1);
            }
            assert_no_horizontal_overflow(
                &rt,
                "primary-liveline",
                &format!(
                    "T-54 SD-02 live line at {elapsed_secs}s ({}x{})",
                    viewport.0, viewport.1
                ),
            );
            let rect = rect_of(&rt, "primary-liveline-elapsed");
            let txt = rt
                .elements()
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("primary-liveline-elapsed"))
                .and_then(|e| e.text.clone())
                .expect("primary-liveline-elapsed text");
            (rect[2], txt)
        };

        let (w_9s, t_9s) = render_width(9, (1280.0, 900.0));
        let (w_10s, t_10s) = render_width(10, (1280.0, 900.0));
        let (w_1m5s, t_1m5s) = render_width(65, (1280.0, 900.0));
        let (w_59m59s, t_59m59s) = render_width(3_599, (1280.0, 900.0));

        assert_eq!(t_9s, "9s");
        assert_eq!(t_10s, "10s");
        assert_eq!(t_1m5s, "1m 05s");
        assert_eq!(t_59m59s, "59m 59s");

        assert!(
            (w_9s - w_10s).abs() < 0.01,
            "SD-02: width must not change between 9s ({w_9s}) and 10s ({w_10s})"
        );
        assert!(
            (w_9s - w_1m5s).abs() < 0.01,
            "SD-02: width must not change between 9s ({w_9s}) and 1m 05s ({w_1m5s})"
        );
        assert!(
            (w_9s - w_59m59s).abs() < 0.01,
            "SD-02: width must not change between 9s ({w_9s}) and 59m 59s ({w_59m59s})"
        );

        // Also check narrow viewport (390x844) does not overflow or shift width.
        let (w_narrow_9s, _) = render_width(9, (390.0, 844.0));
        let (w_narrow_1m5s, _) = render_width(65, (390.0, 844.0));
        assert!(
            (w_narrow_9s - w_narrow_1m5s).abs() < 0.01,
            "SD-02: narrow width must stay stable ({w_narrow_9s} vs {w_narrow_1m5s})"
        );

        // Rate-limit variant ("run time 9s" vs "run time 10s" vs "run time 1m 05s") also stays stable.
        let render_limit_width = |elapsed_secs: u64| -> (f32, String) {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.demo_mode = false;
            st.app.inspector = InspectorTab::None;
            st.now_secs = 0.0;
            st.live_clock_anchor.set(Some((NOW, 0.0)));

            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.approvals.clear();
            room.surfaces.clear();
            room.live.compactions.clear();
            room.live.tools.clear();
            room.live_blocks.clear();
            room.live.busy = true;
            room.live.limit = Some(LiveLimit {
                provider: "anthropic".into(),
                model_id: Some("claude-sonnet-4-6".into()),
                kind: "rate".into(),
                until: NOW + 75_000,
                reset_at: None,
                reason: "Rate limit".into(),
                tries: 1,
                probing: false,
            });
            room.entries.clear();
            room.order = vec![9501];
            room.entries.insert(
                9501,
                ClientEntry::User {
                    id: 9501,
                    text: "run".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(NOW - elapsed_secs * 1_000),
                    presentation: None,
                },
            );
            room.entries_rev = room.entries_rev.wrapping_add(1);

            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1280.0, 900.0),
                Env::new(true, 1.0),
            );
            for step in 0..3 {
                rt.frame(step as f64 * 0.1);
            }
            assert_no_horizontal_overflow(
                &rt,
                "primary-liveline",
                &format!("T-54 SD-02 rate-limit live line at {elapsed_secs}s"),
            );
            let rect = rect_of(&rt, "primary-liveline-elapsed");
            let txt = rt
                .elements()
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("primary-liveline-elapsed"))
                .and_then(|e| e.text.clone())
                .expect("primary-liveline-elapsed text");
            (rect[2], txt)
        };
        let (wl_9s, tl_9s) = render_limit_width(9);
        let (wl_10s, tl_10s) = render_limit_width(10);
        let (wl_1m5s, tl_1m5s) = render_limit_width(65);
        assert_eq!(tl_9s, "run time 9s");
        assert_eq!(tl_10s, "run time 10s");
        assert_eq!(tl_1m5s, "run time 1m 05s");
        assert!(
            (wl_9s - wl_10s).abs() < 0.01 && (wl_9s - wl_1m5s).abs() < 0.01,
            "SD-02: rate-limit elapsed width must stay stable ({wl_9s}, {wl_10s}, {wl_1m5s})"
        );
    }

    #[test]
    fn t54_sd02_live_only_pointer_move_during_run_emits_no_warning() {
        use crate::text_flow::check::rect_of;
        use crate::worker::LaunchConfig;
        use rune::Env;

        let mut rt = crate::build_app(LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        })
        .headless_runtime((1280.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        rt.update(|st, _| {
            st.app.demo_mode = false;
            st.live_clock_anchor.set(Some((NOW, st.now_secs)));
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.entries.clear();
            room.order = vec![9600];
            room.entries.insert(
                9600,
                ClientEntry::User {
                    id: 9600,
                    text: "run multi-second check".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(NOW - 9_000),
                    presentation: None,
                },
            );
            room.live.busy = true;
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        rt.frame(0.05);

        // Move pointer across primary-scroll-scroll-area across mid-second and whole-second steps.
        let scroll_rect = rect_of(&rt, "primary-scroll-scroll-area");
        let cx = scroll_rect[0] + scroll_rect[2] * 0.5;
        let cy = scroll_rect[1] + scroll_rect[3] * 0.5;
        for step in 0..12 {
            rt.frame(0.3);
            rt.pointer_move(cx + (step as f32) * 3.0, cy + (step as f32) * 2.0);
        }

        assert!(
            rt.live_only_warnings().is_empty(),
            "SD-02: pointer move over transcript during a run must emit zero Tx::live_only warnings, got: {:?}",
            rt.live_only_warnings()
        );
    }

    #[test]
    fn t54_sd02_live_now_ms_stable_within_whole_second() {
        let mut st = DesktopState::new_with_demo(None, None, false);
        let mut room = RoomState::default();
        room.header.id = 7;
        room.live.busy = true;

        st.now_secs = 5.10;
        st.live_clock_anchor.set(Some((NOW, 5.10)));
        let at_5_10 = super::live_now_ms(&st, &room);

        // Mid-second advance (same whole second 5, before tick_live_line commits):
        // live_now_ms must stay unchanged so Tx::live_only checks never see drift.
        st.now_secs = 5.85;
        let at_5_85 = super::live_now_ms(&st, &room);
        assert_eq!(
            at_5_10, at_5_85,
            "SD-02: live_now_ms must not drift mid-second before tick_live_line ticks"
        );

        // Next whole second (6.0): advances by 1000 ms.
        st.now_secs = 6.0;
        let at_6_00 = super::live_now_ms(&st, &room);
        assert_eq!(at_6_00, at_5_10 + 1_000);
    }

    fn a11y4_run(st: DesktopState, size: (f32, f32)) -> rune::Runtime<DesktopState> {
        let mut rt = rune::Runtime::new(st, crate::ui::render_root, size, rune::Env::new(true, 1.0));
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }
        rt
    }

    fn a11y4_key_press(
        rt: &mut rune::Runtime<DesktopState>,
        key: rune::Key,
        clock: &mut f64,
    ) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn a11y4_find_el(rt: &rune::Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn a11y4_has_focus_ring(
        rt: &mut rune::Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && (color.r - ring_color.r).abs() < 1e-3
                    && (color.g - ring_color.g).abs() < 1e-3
                    && (color.b - ring_color.b).abs() < 1e-3
                    && (color.a - ring_color.a).abs() < 1e-3
            )
        })
    }

    fn a11y4_busy_state() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = pp_state::InspectorTab::None;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    #[inline(never)]
    fn a11y4_check_stop_tab_focus_ring_24pt_and_space() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use crate::theme_kit::build_kit_cached_for_state;
        use crate::worker::BackendCommand;
        use pp_state::AppAction;
        use rune::Key;

        let (st, mut rx) = a11y4_busy_state();
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = a11y4_run(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}

        let stop_key = "primary-liveline-stop";
        let info = a11y4_find_el(&rt, stop_key);
        assert_eq!(info.role, "button", "AY-04: Stop must have role button");
        assert!(info.focusable, "AY-04: Stop must be a Tab stop");
        assert!(!info.disabled, "AY-04: Stop must be enabled");
        let name = info
            .accessible_name
            .as_deref()
            .or(info.label.as_deref())
            .unwrap_or("");
        assert!(
            name.starts_with("Stop"),
            "AY-04: Stop accessible name `{name}` must start with `Stop`"
        );
        assert!(
            info.target[2] >= 24.0 && info.target[3] >= 24.0,
            "AY-04: Stop hit target {:?} must be at least 24x24 pt",
            info.target
        );

        let issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some(stop_key))
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            issues.is_empty(),
            "AY-04: Stop must have zero a11y_audit issues: {issues:?}"
        );
        assert_no_horizontal_overflow(&rt, "primary-liveline", "AY-04 live line at 1280x800");

        let mut clock = 2.0;
        let mut reached = false;
        for _ in 0..160 {
            a11y4_key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some(stop_key) {
                reached = true;
                break;
            }
        }
        assert!(reached, "AY-04: Tab must reach `{stop_key}`");
        assert!(
            a11y4_has_focus_ring(&mut rt, clock, focus_ring_color),
            "AY-04: focused Stop must paint kit focus ring"
        );

        // Space activates Stop -> AppAction::Abort(101).
        while rx.try_recv().is_ok() {}
        a11y4_key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        let mut aborted = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::App(AppAction::Abort(101))) {
                aborted = true;
            }
        }
        assert!(aborted, "AY-04: Space on Stop must dispatch AppAction::Abort(101)");
    }

    #[inline(never)]
    fn a11y4_check_stop_return_and_rate_limit_buttons() {
        use crate::worker::BackendCommand;
        use pp_state::AppAction;
        use rune::Key;

        let (mut st, mut rx) = a11y4_busy_state();
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.approvals.clear();
            room.live.busy = true;
            room.live.limit = Some(LiveLimit {
                provider: "anthropic".into(),
                model_id: Some("claude-sonnet-4-6".into()),
                kind: "rate".into(),
                until: NOW + 75_000,
                reset_at: None,
                reason: "Rate limit exceeded".into(),
                tries: 1,
                probing: false,
            });
        }
        let mut rt = a11y4_run(st, (800.0, 600.0));
        while rx.try_recv().is_ok() {}

        for (key, prefix) in [
            ("primary-liveline-why", "Rate limit exceeded"),
            ("primary-liveline-retry-now", "Retry now"),
            ("primary-liveline-switch-model", "Switch model"),
            ("primary-liveline-stop", "Stop"),
        ] {
            let info = a11y4_find_el(&rt, key);
            assert_eq!(info.role, "button", "AY-04: `{key}` must have role button");
            assert!(info.focusable, "AY-04: `{key}` must be a Tab stop");
            assert!(
                info.target[2] >= 24.0 && info.target[3] >= 24.0,
                "AY-04: `{key}` hit target {:?} must be at least 24x24 pt",
                info.target
            );
            let name = info
                .accessible_name
                .as_deref()
                .or(info.label.as_deref())
                .unwrap_or("");
            assert!(
                name.starts_with(prefix),
                "AY-04: `{key}` name `{name}` must start with `{prefix}`"
            );
        }

        let issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("primary-liveline-"))
            })
            .map(|i| format!("{:?} ({:?}): {}", i.rule, i.key, i.detail))
            .collect();
        assert!(
            issues.is_empty(),
            "AY-04: rate-limit live-line buttons must have zero a11y_audit issues: {issues:?}"
        );

        let mut clock = 2.0;
        let mut reached = false;
        for _ in 0..160 {
            a11y4_key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("primary-liveline-stop") {
                reached = true;
                break;
            }
        }
        assert!(reached, "AY-04: Tab must reach rate-limit Stop button");

        // Return activates Stop -> AppAction::Abort(101).
        while rx.try_recv().is_ok() {}
        a11y4_key_press(&mut rt, Key::Enter, &mut clock);
        let mut aborted = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::App(AppAction::Abort(101))) {
                aborted = true;
            }
        }
        assert!(aborted, "AY-04: Return on Stop must dispatch AppAction::Abort(101)");
    }

    #[inline(never)]
    fn a11y4_check_stopped_early_continue_is_tab_stop() {
        use crate::worker::BackendCommand;
        use pp_state::{AppAction, SendMode};
        use rune::Key;

        let (mut st, mut rx) = a11y4_busy_state();
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.live.busy = false;
            room.live.limit = None;
            room.live.compactions.clear();
            room.live.tools.clear();
            room.live_blocks.clear();
            room.approvals.clear();
            room.surfaces.clear();
            room.entries.clear();
            room.order = vec![9700];
            room.entries.insert(
                9700,
                ClientEntry::User {
                    id: 9700,
                    text: "check".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(NOW - 5_000),
                    presentation: None,
                },
            );
            room.entries_rev = room.entries_rev.wrapping_add(1);
        }
        if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            sess.stopped = Some(SessionStopped {
                by: "user".into(),
                who: None,
                note: None,
                at: NOW - 1_000,
            });
            sess.failed = None;
            sess.failure = None;
        }
        let mut rt = a11y4_run(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}

        let key = "primary-stopped-early-continue";
        let info = a11y4_find_el(&rt, key);
        assert_eq!(info.role, "button", "AY-04: Continue must have role button");
        assert!(info.focusable, "AY-04: Continue must be a Tab stop");
        assert!(
            info.target[2] >= 24.0 && info.target[3] >= 24.0,
            "AY-04: Continue hit target {:?} must be at least 24x24 pt",
            info.target
        );
        let name = info
            .accessible_name
            .as_deref()
            .or(info.label.as_deref())
            .unwrap_or("");
        assert!(
            name.starts_with("Continue"),
            "AY-04: Continue name `{name}` must start with `Continue`"
        );

        let mut clock = 2.0;
        let mut reached = false;
        for _ in 0..160 {
            a11y4_key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some(key) {
                reached = true;
                break;
            }
        }
        assert!(reached, "AY-04: Tab must reach `{key}`");

        while rx.try_recv().is_ok() {}
        a11y4_key_press(&mut rt, Key::Enter, &mut clock);
        let mut submitted = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::Submit {
                    id: 101,
                    ref text,
                    mode: SendMode::FollowUp,
                }) if text == "Continue"
            ) {
                submitted = true;
            }
        }
        assert!(
            submitted,
            "AY-04: Return on Continue must submit FollowUp `Continue`"
        );
    }

    #[inline(never)]
    fn a11y4_check_budget_prefixes_zero() {
        use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

        let prefixes = &["primary-appr-", "primary-ask-", "primary-liveline-"];
        for (view, size) in [
            (View::Session, (1280.0, 800.0)),
            (View::Session, (800.0, 600.0)),
            (View::TeamBar, (1280.0, 800.0)),
        ] {
            let got = measure_prefixes(view, size, prefixes);
            assert_eq!(
                got,
                Counts::default(),
                "AY-04: expected zero a11y issues/raw hits for A11Y-4 prefixes in {view:?} {size:?}, got {got:?}"
            );
        }
    }

    #[test]
    fn a11y4_liveline_stop_is_tab_stop_24pt() {
        a11y4_check_stop_tab_focus_ring_24pt_and_space();
        a11y4_check_stop_return_and_rate_limit_buttons();
        a11y4_check_stopped_early_continue_is_tab_stop();
        a11y4_check_budget_prefixes_zero();
    }

    #[inline(never)]
    fn t64_x153_check_idle_pending_shell_and_active_cases() {
        use pp_state::InspectorTab;
        use rune::{Env, Runtime};

        let has_key = |rt: &Runtime<DesktopState>, key: &str| -> bool {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(key))
        };

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::None;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.approvals.clear();
        room.surfaces.clear();
        room.live.busy = false;
        room.live.compactions.clear();
        room.live.limit = None;
        room.live.generation = None;
        room.live_blocks.clear();
        room.live.tools = vec![ClientToolSlot {
            call_id: "sh-slot-64".into(),
            task_id: Some(64),
            name: "pocket.shell".into(),
            status: "running".into(),
            output: Some("running...".into()),
            details: Some(serde_json::json!({ "command": "cargo check" })),
        }];
        room.entries_rev = room.entries_rev.wrapping_add(1);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        for step in 0..3 {
            rt.frame(step as f64 * 0.25);
        }

        assert!(
            has_key(&rt, "primary-sh-pending"),
            "setup: pending `!` shell row must show in the idle room"
        );
        assert!(
            !has_key(&rt, "primary-liveline"),
            "X-153: an idle room with only a pending `!` shell slot must not draw the live line"
        );

        // When the room becomes busy, the live line draws.
        rt.update(|s, _| {
            let room = s.app.rooms.get_mut(&101).expect("room 101");
            room.live.busy = true;
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        rt.frame(1.0);
        rt.frame(1.25);
        assert!(
            has_key(&rt, "primary-liveline"),
            "X-153: a busy room must draw the live line"
        );

        // When idle again but compacting, the live line still draws.
        rt.update(|s, _| {
            let room = s.app.rooms.get_mut(&101).expect("room 101");
            room.live.busy = false;
            room.live.compactions = vec![serde_json::from_value(serde_json::json!({
                "reason": "manual"
            }))
            .expect("compaction")];
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        rt.frame(1.5);
        rt.frame(1.75);
        assert!(
            has_key(&rt, "primary-liveline"),
            "X-153: a compacting room must draw the live line"
        );

        // When compaction finishes and room is idle (still with pending shell slot), live line hides.
        rt.update(|s, _| {
            let room = s.app.rooms.get_mut(&101).expect("room 101");
            room.live.compactions.clear();
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        rt.frame(2.0);
        rt.frame(2.25);
        assert!(
            !has_key(&rt, "primary-liveline"),
            "X-153: after compaction ends in an idle room, live line must hide"
        );
    }

    #[test]
    fn t64_x153_idle_pending_shell_draws_no_live_line() {
        t64_x153_check_idle_pending_shell_and_active_cases();
    }
}

