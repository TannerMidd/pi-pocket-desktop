mod strip;

pub(crate) use strip::{HEIGHT as STRIP_HEIGHT, render_strip};

use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, PeekSummary, SessionListItem};
use pp_state::{AppAction, Priority, folder_color_hex};
use rune::{Color, Cursor, El, Icon, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, PeekTarget, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
use crate::ui::boards::{can_steer, is_own_call, whole_on_tile};
use crate::ui::icons;

use super::widgets::{
    badge_pill, empty_state, icon_small_button, peek_line_preview, session_status_visual,
    strip_markdown_preview, truncate_chars,
};

// ---------------------------------------------------------------------------
// Peeks Tab
// ---------------------------------------------------------------------------

/// At most this many subagent rows show under a tile; the rest are counted.
const PEEK_AGENT_ROWS: usize = 3;

fn subagent_count(sess: &SessionListItem, state: &str) -> u32 {
    sess.subagents
        .as_ref()
        .and_then(|counts| counts.get(state).copied())
        .unwrap_or(0)
}

/// Where a session's tile sits: what needs a person, what works, what finished unseen, pinned, then
/// the session just left (web `peeks.js` `rank`).
fn peek_rank(sess: &SessionListItem, priority: &Priority<'_>, pinned: bool) -> u8 {
    if waiting(sess) {
        0
    } else if sess.busy || subagent_count(sess, "working") > 0 {
        1
    } else if priority.finished_unseen(sess) {
        2
    } else if pinned {
        3
    } else {
        4
    }
}

/// The sessions that the Peeks tab shows (web `peeks.js` `peekTiles`): non-archived sessions other
/// than the active one that wait, work, have subagents at work, finished unseen, are pinned, or
/// were just left. The order stays stable while tiles remain, as web's `slots`.
pub(crate) fn peek_candidate_ids(s: &DesktopState) -> Vec<ConversationId> {
    let priority = Priority::new(&s.app);
    let pinned: HashSet<ConversationId> = s.app.pinned_sessions.iter().copied().collect();
    let shown: Vec<&SessionListItem> = s
        .app
        .sessions
        .iter()
        .filter(|sess| {
            !sess.is_archived()
                && Some(sess.id) != s.app.active_session
                && (sess.busy
                    || waiting(sess)
                    || subagent_count(sess, "working") > 0
                    || priority.finished_unseen(sess)
                    || pinned.contains(&sess.id)
                    || Some(sess.id) == s.last_left_session)
        })
        .collect();
    let shown_ids: HashSet<ConversationId> = shown.iter().map(|sess| sess.id).collect();
    let mut slots = s.peek_slots.borrow_mut();

    // The active session may still have a slot: put the session just left in its place.
    if let Some(open) = s.app.active_session
        && let Some(left) = s.last_left_session
        && left != open
        && let Some(at) = slots.iter().position(|id| *id == open)
    {
        slots[at] = left;
    }

    // Several session switches can happen while the strip is hidden.
    let mut placed = HashSet::new();
    slots.retain(|id| shown_ids.contains(id) && placed.insert(*id));
    let mut fresh: Vec<&SessionListItem> = shown
        .iter()
        .copied()
        .filter(|sess| !placed.contains(&sess.id))
        .collect();
    fresh.sort_by_key(|sess| peek_rank(sess, &priority, pinned.contains(&sess.id)));
    slots.extend(fresh.iter().map(|sess| sess.id));

    slots.clone()
}

/// One subagent at work in a peek tile.
struct PeekAgentRow {
    conversation_id: ConversationId,
    name: String,
    waiting: bool,
    doing: String,
    asks: usize,
}

fn value_conversation_id(value: &serde_json::Value) -> Option<ConversationId> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

/// The conversation ids of the subagents at work in `peek`, in display order: those waiting on
/// an approval first, as the tile's calls list them.
pub(crate) fn peek_agent_ids(peek: &PeekSummary) -> Vec<ConversationId> {
    let mut agents: Vec<(usize, usize, ConversationId)> = peek
        .agents
        .iter()
        .enumerate()
        .filter_map(|(index, agent)| {
            let cid = agent.get("conversationId").and_then(value_conversation_id)?;
            let asks = peek
                .approvals
                .iter()
                .position(|a| a.conversation_id == cid)
                .unwrap_or(usize::MAX);
            Some((asks, index, cid))
        })
        .collect();
    agents.sort_by_key(|(asks, index, _)| (*asks, *index));
    agents.into_iter().map(|(_, _, cid)| cid).collect()
}

fn approval_words(tool: &str, subject: &str) -> String {
    if subject.trim().is_empty() {
        tool.trim().to_string()
    } else {
        format!("{} {}", tool.trim(), subject.trim())
    }
}

/// The subagents at work in `peek`, with what each does now (web `peeks.js` `agentsOf` and
/// `agent-now.js` `nowDoing`). Those waiting on an approval come first, in the order the tile
/// lists the session's calls.
fn peek_agent_rows(s: &DesktopState, peek: &PeekSummary) -> Vec<PeekAgentRow> {
    let mut rows = Vec::new();
    for agent in &peek.agents {
        let Some(conversation_id) = agent.get("conversationId").and_then(value_conversation_id)
        else {
            continue;
        };
        let name = agent
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("Subagent")
            .to_string();
        let asked = agent
            .get("asked")
            .and_then(|v| v.as_str())
            .filter(|a| !a.trim().is_empty());
        let asks = peek
            .approvals
            .iter()
            .position(|a| a.conversation_id == conversation_id);
        let parent_call = asks.map(|idx| &peek.approvals[idx]);
        let embedded_call = agent
            .get("approval")
            .filter(|v| v.is_object())
            .map(|v| {
                let tool = v.get("tool").and_then(|t| t.as_str()).unwrap_or("");
                let subject = v.get("subject").and_then(|t| t.as_str()).unwrap_or("");
                approval_words(tool, subject)
            })
            .filter(|text| !text.is_empty());
        let own_peek = s.app.peeks.get(&conversation_id);
        let own_call = own_peek.and_then(|p| p.approvals.first());
        let embedded_waiting = agent.get("waiting").and_then(|v| v.as_bool()) == Some(true);
        let waiting = parent_call.is_some()
            || embedded_waiting
            || embedded_call.is_some()
            || own_call.is_some();
        let doing = if let Some(call) = parent_call {
            approval_words(&call.tool, &call.subject)
        } else if let Some(words) = embedded_call {
            words
        } else if let Some(call) = own_call {
            approval_words(&call.tool, &call.subject)
        } else if agent.get("limited").is_some_and(|v| !v.is_null()) {
            "Waiting to retry".to_string()
        } else if let Some(own) = own_peek {
            if let Some(line) = own.lines.last()
                && let Some((source, preview)) = peek_line_preview(line)
            {
                match source {
                    Some(source) => format!("{source}: {preview}"),
                    None => preview,
                }
            } else {
                "Thinking…".to_string()
            }
        } else if let Some(asked) = asked {
            format!("Working on: {asked}")
        } else {
            "Working…".to_string()
        };
        rows.push(PeekAgentRow {
            conversation_id,
            name,
            waiting,
            doing,
            asks: asks.unwrap_or(usize::MAX),
        });
    }
    rows.sort_by_key(|row| (!row.waiting, row.asks));
    rows
}

fn render_peek_agents(
    s: &DesktopState,
    sid: ConversationId,
    sess: &SessionListItem,
    peek: Option<&PeekSummary>,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let rows = peek
        .map(|p| peek_agent_rows(s, p))
        .filter(|rows| !rows.is_empty())?;
    let folder = color_u32(folder_color_hex(&sess.cwd));
    let shown_count = rows.len().min(PEEK_AGENT_ROWS);
    let mut list = col()
        .key(format!("peek-agents-{sid}"))
        .w_full()
        .min_w(0.0)
        .gap(4.0);
    for agent in &rows[..shown_count] {
        let cid = agent.conversation_id;
        let dot = if agent.waiting { t.warn } else { folder };
        let state_label = if agent.waiting {
            "needs approval"
        } else {
            "working"
        };
        let doing = truncate_chars(&agent.doing, 140);
        let row_label = format!("{}: {} — {}", agent.name, state_label, doing);
        let tile = col()
            .key(format!("peek-agent-{sid}-{cid}"))
            .w_full()
            .min_w(0.0)
            .px(7.0)
            .py(5.0)
            .gap(3.0)
            .radius(t.r_row)
            .fill(t.card_raised)
            .hover_fill(t.card)
            .cursor(Cursor::Pointer)
            .hit()
            .role("button")
            .focusable(true)
            .press_on_return()
            .label(row_label)
            .on_press(move |st: &mut DesktopState| st.open_subagent(cid))
            .child(
                row()
                    .key(format!("peek-agent-head-{sid}-{cid}"))
                    .w_full()
                    .gap(5.0)
                    .items_center()
                    .child(el().size(6.0, 6.0).radius(t.r_round).fill(dot))
                    .child(
                        text(agent.name.clone())
                            .font(k.ty.small_medium)
                            .color(t.text)
                            .grow(1.0)
                            .fluid()
                            .truncate(),
                    )
                    .child(
                        text(state_label)
                            .font(k.ty.small)
                            .color(if agent.waiting { t.warn } else { t.muted })
                            .truncate(),
                    ),
            )
            .child(
                text(doing)
                    .key(format!("peek-agent-doing-{sid}-{cid}"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        list = list.child(PeekTarget::Agent(sid, cid).watch(tile));
    }
    if rows.len() > shown_count {
        let more = &rows[shown_count..];
        let waiting_more = more.iter().filter(|row| row.waiting).count();
        let first_more = more[0].conversation_id;
        let count_label = format!("{} more", more.len());
        let wait_label = if waiting_more > 0 {
            format!(
                "{waiting_more} {} approval",
                if waiting_more == 1 { "needs" } else { "need" }
            )
        } else {
            String::new()
        };
        let row_label = if wait_label.is_empty() {
            format!("{} — see all subagents", count_label)
        } else {
            format!("{} — {} — see all subagents", count_label, wait_label)
        };
        let mut more_row = row()
            .key(format!("peek-agents-more-{sid}"))
            .w_full()
            .gap(6.0)
            .items_center()
            .px(7.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(t.card_raised)
            .hover_fill(t.card)
            .cursor(Cursor::Pointer)
            .hit()
            .role("button")
            .focusable(true)
            .press_on_return()
            .label(row_label)
            .on_press(move |st: &mut DesktopState| {
                st.subagents_board_selected = Some(first_more);
                st.open_workspace_board(WorkspaceBoard::Subagents);
            })
            .child(
                text(count_label)
                    .font(k.ty.small_medium)
                    .color(t.body)
                    .fluid()
                    .truncate(),
            );
        if !wait_label.is_empty() {
            more_row = more_row.child(text(wait_label).font(k.ty.small).color(t.warn).truncate());
        }
        list = list.child(more_row);
    }
    Some(list)
}

fn waiting(sess: &SessionListItem) -> bool {
    sess.waiting || sess.approval.is_some() || subagent_count(sess, "waiting") > 0
}

fn pending<'a>(
    sess: &'a SessionListItem,
    peek: Option<&'a PeekSummary>,
) -> Option<&'a pp_protocol::types::SessionApprovalBrief> {
    // A scrolled-away tile can retain an old call after someone answered it.
    sess.approval.as_ref().or_else(|| {
        peek.filter(|_| waiting(sess))
            .and_then(|pk| pk.approvals.first())
    })
}

fn status(sess: &SessionListItem, t: &PocketTokens) -> (Color, &'static str) {
    if waiting(sess) {
        (t.warn, "Waiting")
    } else if subagent_count(sess, "working") > 0 {
        (t.ok, "Working")
    } else {
        session_status_visual(sess, t)
    }
}

fn candidates(s: &DesktopState) -> Vec<&SessionListItem> {
    let by_id: HashMap<_, _> = s.app.sessions.iter().map(|sess| (sess.id, sess)).collect();
    peek_candidate_ids(s)
        .iter()
        .filter_map(|id| by_id.get(id).copied())
        .collect()
}

fn hide_button(k: &Kit, t: &PocketTokens) -> El {
    crate::ui::sheets_settings::widgets::sheet_button(
        el().key("peeks-hide")
            .size(28.0, 28.0)
            .center()
            .radius(t.r_control)
            .hover_fill(t.card_raised)
            .help("Hide Peeks (Alt+P)")
            .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden()),
        "Hide Peeks",
        false,
        k,
        DesktopState::toggle_peeks,
    )
}

fn jumps(
    s: &DesktopState,
    tiles: &[&SessionListItem],
    across: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Vec<El> {
    let Some(first) = tiles
        .iter()
        .position(|sess| s.peek_visibility.tile_visible(sess.id))
    else {
        return Vec::new();
    };
    let mut buttons = Vec::new();
    for before in [true, false] {
        let away: Vec<_> = tiles
            .iter()
            .enumerate()
            .filter(|(i, sess)| {
                (*i < first) == before && waiting(sess) && !s.peek_visibility.tile_visible(sess.id)
            })
            .map(|(_, sess)| sess.id)
            .collect();
        let Some(&id) = (if before { away.last() } else { away.first() }) else {
            continue;
        };
        let arrow = match (before, across) {
            (true, true) => "←",
            (false, true) => "→",
            (true, false) => "↑",
            (false, false) => "↓",
        };
        let side = if before { "before" } else { "after" };
        let count = away.len();
        let label = format!("{count} waiting {side} — show nearest");
        buttons.push(
            row()
                .key(format!("peeks-jump-{side}"))
                .min_h(26.0)
                .min_w(32.0)
                .max_w(52.0)
                .px(4.0)
                .center()
                .radius(t.r_control)
                .fill(t.warn_soft)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .focusable(true)
                .press_on_return()
                .label(label.clone())
                .help(label)
                .on_press(move |_: &mut DesktopState, tx: &mut rune::Tx| {
                    tx.scroll_center_in_instant("peeks-scroll", format!("peek-card-{id}"));
                })
                .child(
                    text(format!("{arrow} {count}"))
                        .font(k.ty.small_medium)
                        .color(t.warn)
                        .truncate(),
                ),
        );
    }
    buttons
}

pub(crate) fn render_peeks_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let candidates = candidates(s);
    let mut header = row()
        .key("peeks-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::GRID, 13.0, t.muted))
        .child(
            text(format!("Live Peeks ({})", candidates.len()))
                .font(k.ty.small_medium)
                .color(t.muted)
                .grow(1.0)
                .fluid()
                .truncate(),
        );
    for jump in jumps(s, &candidates, false, k, t) {
        header = header.child(jump);
    }
    if s.app.inspector != pp_state::InspectorTab::Peeks {
        header = header.child(hide_button(k, t));
    }

    if candidates.is_empty() {
        return col()
            .key("peeks-tab")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(header)
            .child(
                empty_state(
                    "No other active sessions",
                    "Open or create another session to glance at its live progress here.",
                    k,
                    t,
                )
                .key("peeks-empty"),
            );
    }

    let mut list = col().key("peeks-list").w_full().padding(10.0).gap(8.0);
    for sess in candidates {
        list = list.child(render_peek_card(s, sess, k, t));
    }

    col()
        .key("peeks-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("peeks-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list)
                .pocket_scroll_bar(k),
        )
}

#[allow(clippy::too_many_arguments)]
fn peek_approval_button(
    key: String,
    icon: &'static Icon,
    icon_size: f32,
    label: &'static str,
    fg: Color,
    bg: Color,
    hover_bg: Color,
    border: Option<Color>,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut btn = row()
        .key(key)
        .px(9.0)
        .py(4.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(bg)
        .hover_fill(hover_bg)
        .cursor(Cursor::Pointer)
        .hit()
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(label)
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, fg))
        .child(text(label).font(k.ty.small_medium).color(fg));
    if let Some(bc) = border {
        btn = btn.border(1.0, bc);
    }
    btn
}

fn render_peek_card(s: &DesktopState, sess: &SessionListItem, k: &Kit, t: &PocketTokens) -> El {
    let sid = sess.id;
    let peek = s.app.peeks.get(&sid);
    let (dot_color, status_label) = status(sess, t);
    let approval = pending(sess, peek);

    let mut card = col()
        .key(format!("peek-card-{sid}"))
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if approval.is_some() {
                t.warn.alpha(0.50)
            } else {
                t.hair
            },
        )
        .child(
            row()
                .key(format!("peek-head-{sid}"))
                .w_full()
                .gap(6.0)
                .items_center()
                .child(el().size(8.0, 8.0).radius(t.r_round).fill(dot_color))
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .grow(1.0)
                        .fluid()
                        .truncate(),
                )
                .child(badge_pill(status_label, dot_color, t.card_raised, k, t)),
        );

    let mut meta = row()
        .key(format!("peek-meta-{sid}"))
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            text(sess.folder_basename())
                .key(format!("peek-folder-{sid}"))
                .font(k.ty.small)
                .color(t.muted)
                .fluid()
                .truncate(),
        );
    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        meta = meta
            .child(
                text("·")
                    .key(format!("peek-model-sep-{sid}"))
                    .font(k.ty.small)
                    .color(t.faint),
            )
            .child(
                text(model)
                    .key(format!("peek-model-{sid}"))
                    .font(k.ty.small)
                    .color(t.faint)
                    .fluid()
                    .truncate(),
            );
    }
    card = card.child(meta);

    if let Some(step) = sess.step.as_ref().filter(|st| !st.text.trim().is_empty()) {
        let preview = strip_markdown_preview(&step.text);
        if !preview.is_empty() {
            card = card.child(
                col()
                    .key(format!("peek-preview-{sid}"))
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(truncate_chars(&preview, 120))
                            .font(k.ty.small)
                            .color(t.body)
                            .flow(),
                    ),
            );
        }
    } else if let Some(pk) = peek
        && let Some((source, line_preview)) = pk.lines.last().and_then(peek_line_preview)
    {
        let preview = strip_markdown_preview(&line_preview);
        if !preview.is_empty() {
            let words = text(truncate_chars(&preview, 120))
                .key(format!("peek-preview-words-{sid}"))
                .font(k.ty.small)
                .color(t.muted);
            let body = match source {
                Some(source) => row()
                    .key(format!("peek-preview-line-{sid}"))
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .items_center()
                    .child(
                        text(source)
                            .key(format!("peek-preview-source-{sid}"))
                            .font(k.ty.small_medium)
                            .color(t.body)
                            .truncate()
                            .fluid(),
                    )
                    .child(words.truncate().grow(1.0).fluid()),
                None => words.flow(),
            };
            card = card.child(
                col()
                    .key(format!("peek-preview-{sid}"))
                    .w_full()
                    .min_w(0.0)
                    .child(body),
            );
        }
    }

    if let Some(agents) = render_peek_agents(s, sid, sess, peek, k, t) {
        card = card.child(agents);
    }

    let mut showed_approval_open = false;

    // Inline approval prompt (from SessionListItem or PeekSummary; rules match web `peeks.js`).
    if let Some(appr) = approval {
        let target_sid = if appr.conversation_id != 0 {
            appr.conversation_id
        } else {
            sid
        };
        let room_appr = s
            .app
            .rooms
            .get(&target_sid)
            .and_then(|r| r.approvals.iter().find(|a| a.id == appr.id));
        let is_form = appr.form == Some(true)
            || room_appr.is_some_and(|a| {
                a.form
                    .as_ref()
                    .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false))
            });
        let owner_blocked = room_appr.is_some_and(|a| a.owner_only == Some(true))
            && !s.app.user.role.eq_ignore_ascii_case("owner");
        let steer = can_steer(s);
        let whole = whole_on_tile(&appr.subject);
        let own_call = is_own_call(s, appr.requested_by.as_deref());

        let tool_label = if appr.tool.trim().is_empty() {
            "approval"
        } else {
            appr.tool.as_str()
        };

        let mut body = col()
            .key(format!("peek-approval-body-{sid}"))
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(
                row()
                    .key(format!("peek-approval-tool-{sid}"))
                    .w_full()
                    .gap(5.0)
                    .items_center()
                    .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                    .child(
                        text(tool_label)
                            .font(k.ty.mono)
                            .color(t.warn)
                            .fluid()
                            .truncate(),
                    ),
            );

        if !appr.subject.trim().is_empty() {
            let subject_text = if whole {
                appr.subject.clone()
            } else {
                truncate_chars(&appr.subject, 110)
            };
            body = body.child(
                text(subject_text)
                    .key(format!("peek-approval-subject-{sid}"))
                    .on_intersection(
                        rune::IntersectionSpec::new().threshold(0.9999),
                        move |st: &mut DesktopState, entry, _| {
                            st.peek_visibility
                                .subject(sid, entry.intersection_ratio >= 0.9999);
                        },
                    )
                    .on_unmount(move |st: &mut DesktopState, _| {
                        st.peek_visibility.subject(sid, false)
                    })
                    .font(k.ty.mono)
                    .color(t.text)
                    .flow(),
            );
        }

        if !appr.reason.trim().is_empty() {
            body = body.child(
                text(truncate_chars(&appr.reason, 160))
                    .key(format!("peek-approval-reason-{sid}"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }

        let mut appr_actions = row()
            .key(format!("peek-approval-actions-{sid}"))
            .w_full()
            .gap(6.0)
            .items_center();

        if !steer || owner_blocked {
            appr_actions = appr_actions.child(peek_approval_button(
                format!("peek-approval-open-{sid}"),
                &icons::ARROW_UP_RIGHT,
                12.0,
                "Open",
                t.ink_on(t.brand),
                t.brand,
                t.brand.alpha(0.88),
                None,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.select_session(target_sid);
                },
            ));
            showed_approval_open = true;
        } else if is_form {
            let decline_id = appr.id.clone();
            appr_actions = appr_actions
                .child(peek_approval_button(
                    format!("peek-decline-{sid}"),
                    &icons::CLOSE,
                    11.5,
                    "Decline",
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.22),
                    Some(t.err.alpha(0.45)),
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: decline_id.clone(),
                            allow: false,
                        });
                    },
                ))
                .child(peek_approval_button(
                    format!("peek-approval-open-{sid}"),
                    &icons::ARROW_UP_RIGHT,
                    12.0,
                    "Open",
                    t.ink_on(t.brand),
                    t.brand,
                    t.brand.alpha(0.88),
                    None,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.select_session(target_sid);
                    },
                ));
            showed_approval_open = true;
        } else if !whole || own_call || !s.peek_visibility.subject_visible(sid) {
            let deny_id = appr.id.clone();
            appr_actions = appr_actions
                .child(peek_approval_button(
                    format!("peek-deny-{sid}"),
                    &icons::CLOSE,
                    11.5,
                    "Deny",
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.22),
                    Some(t.err.alpha(0.45)),
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: deny_id.clone(),
                            allow: false,
                        });
                    },
                ))
                .child(peek_approval_button(
                    format!("peek-approval-open-{sid}"),
                    &icons::ARROW_UP_RIGHT,
                    12.0,
                    "Open",
                    t.ink_on(t.brand),
                    t.brand,
                    t.brand.alpha(0.88),
                    None,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.select_session(target_sid);
                    },
                ));
            showed_approval_open = true;
        } else {
            let allow_id = appr.id.clone();
            let deny_id = appr.id.clone();
            appr_actions = appr_actions
                .child(peek_approval_button(
                    format!("peek-allow-{sid}"),
                    &icons::CHECK,
                    12.0,
                    "Allow",
                    t.ink_on(t.ok),
                    t.ok,
                    t.ok.alpha(0.88),
                    None,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: allow_id.clone(),
                            allow: true,
                        });
                    },
                ))
                .child(peek_approval_button(
                    format!("peek-deny-{sid}"),
                    &icons::CLOSE,
                    11.5,
                    "Deny",
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.22),
                    Some(t.err.alpha(0.45)),
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: deny_id.clone(),
                            allow: false,
                        });
                    },
                ));
        }

        card = card.child(
            col()
                .key(format!("peek-approval-{sid}"))
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.35))
                .child(body)
                .child(appr_actions),
        );
    }

    if !showed_approval_open {
        let actions = row()
            .key(format!("peek-actions-{sid}"))
            .w_full()
            .gap(6.0)
            .items_center()
            .child(
                icon_small_button(
                    &icons::ARROW_UP_RIGHT,
                    "Open",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.select_session(sid);
                    },
                )
                .key(format!("peek-open-{sid}"))
                .role("button")
                .focusable(true)
                .press_on_return()
                .label("Open"),
            );
        card = card.child(actions);
    }

    PeekTarget::Tile(sid).watch(card)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{ConversationId, PeekSummary, SessionApprovalBrief, SessionListItem};

    use super::peek_candidate_ids;
    use pp_state::{AppAction, InspectorTab, RoomState};
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    const ACTIVE_ID: ConversationId = 100;
    const PEEK_ID: ConversationId = 201;

    fn run_app(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        rt
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(c) = rx.try_recv() {
            out.push(c);
        }
        out
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_named_in_card(rt: &Runtime<DesktopState>, card_key: &str, name: &str) -> bool {
        let all = rt.elements();
        let Some(root_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(card_key))
        else {
            return false;
        };
        for (idx, e) in all.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == root_idx {
                    inside = true;
                    break;
                }
                cur = all[i].parent;
            }
            if inside
                && (e.label.as_deref() == Some(name) || e.text.as_deref() == Some(name))
            {
                return true;
            }
        }
        false
    }

    fn peeks_state(
        approval: Option<SessionApprovalBrief>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_session = Some(ACTIVE_ID);
        st.app.inspector = InspectorTab::Peeks;
        st.app.server_meta.peeks = true;
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();

        let mut active_room = RoomState::default();
        active_room.header.id = ACTIVE_ID;
        active_room.header.title = "Active".into();
        st.app.rooms.insert(ACTIVE_ID, active_room);

        st.app.sessions.push(SessionListItem {
            id: ACTIVE_ID,
            title: Some("Active".into()),
            cwd: "/tmp/work".into(),
            updated_at: 1_765_970_000_000,
            ..Default::default()
        });

        let waiting = approval.is_some();
        st.app.sessions.push(SessionListItem {
            id: PEEK_ID,
            title: Some("Worker session".into()),
            cwd: "/tmp/work".into(),
            model: Some("claude-sonnet-4-6".into()),
            waiting,
            busy: true,
            approval,
            updated_at: 1_765_970_000_000,
            ..Default::default()
        });
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        (st, rx)
    }

    fn brief(
        id: &str,
        conv_id: ConversationId,
        tool: &str,
        subject: &str,
        form: Option<bool>,
        requested_by: Option<&str>,
    ) -> SessionApprovalBrief {
        SessionApprovalBrief {
            id: id.into(),
            conversation_id: conv_id,
            tool: tool.into(),
            subject: subject.into(),
            reason: "Needs confirmation".into(),
            requested_by: requested_by.map(str::to_string),
            form,
            at: 1_765_970_000_000,
            count: 1,
        }
    }

    #[test]
    fn b108e_p115_form_approval_shows_decline_and_open_never_allow() {
        let appr = brief("appr-form", 305, "ask", "Pick target", Some(true), None);
        let (st, mut rx) = peeks_state(Some(appr));
        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        let card_key = format!("peek-card-{PEEK_ID}");
        assert!(
            !has_named_in_card(&rt, &card_key, "Allow"),
            "form approval on a peek tile must never show Allow"
        );
        assert!(
            !has_key(&rt, &format!("peek-allow-{PEEK_ID}")),
            "form approval must not create peek-allow key"
        );
        assert!(
            has_named_in_card(&rt, &card_key, "Decline"),
            "form approval must show Decline"
        );
        assert!(
            has_named_in_card(&rt, &card_key, "Open"),
            "form approval must show Open"
        );
        assert_no_horizontal_overflow(&rt, "peeks-tab", "peek form approval");

        // Clicking Open navigates to approval.conversation_id (subagent or session).
        rt.click(&format!("peek-approval-open-{PEEK_ID}"));
        rt.frame(0.08);
        assert_eq!(
            rt.state.app.active_session,
            Some(305),
            "clicking Open on a form approval must open approval.conversation_id"
        );

        // Fresh render to verify Decline sends allow: false.
        let appr2 = brief("appr-form-2", PEEK_ID, "ask", "Pick target", Some(true), None);
        let (st2, mut rx2) = peeks_state(Some(appr2));
        let mut rt2 = run_app(st2, (1280.0, 900.0));
        drain_cmds(&mut rx2);
        rt2.click(&format!("peek-decline-{PEEK_ID}"));
        rt2.frame(0.1);
        let cmds = drain_cmds(&mut rx2);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RespondApproval {
                    approval_id,
                    allow: false,
                }) if approval_id == "appr-form-2"
            )),
            "clicking Decline must send allow: false; got {cmds:?}"
        );
    }

    #[test]
    fn b108e_p115_call_approval_whole_on_tile_rule() {
        // 300-character command -> no Allow; Deny and Open exist.
        let long_cmd = "x".repeat(300);
        let (st_long, _rx1) = peeks_state(Some(brief(
            "appr-long",
            PEEK_ID,
            "bash",
            &long_cmd,
            None,
            None,
        )));
        let rt_long = run_app(st_long, (1280.0, 900.0));
        let card_key = format!("peek-card-{PEEK_ID}");
        assert!(
            !has_named_in_card(&rt_long, &card_key, "Allow"),
            "300-char command must NOT show Allow on a peek tile"
        );
        assert!(
            has_named_in_card(&rt_long, &card_key, "Deny"),
            "300-char command must show Deny"
        );
        assert!(
            has_named_in_card(&rt_long, &card_key, "Open"),
            "300-char command must show Open"
        );
        assert_no_horizontal_overflow(&rt_long, "peeks-tab", "peek long call approval");

        // Multi-line short command -> no Allow; Deny and Open exist.
        let (st_multi, _rx2) = peeks_state(Some(brief(
            "appr-multi",
            PEEK_ID,
            "bash",
            "echo one\necho two",
            None,
            None,
        )));
        let rt_multi = run_app(st_multi, (1280.0, 900.0));
        assert!(
            !has_named_in_card(&rt_multi, &card_key, "Allow"),
            "multi-line command must NOT show Allow"
        );
        assert!(has_named_in_card(&rt_multi, &card_key, "Deny"));
        assert!(has_named_in_card(&rt_multi, &card_key, "Open"));

        // 20-character one-line command -> Allow and Deny exist.
        let short_cmd = "cargo test -p state!";
        assert_eq!(short_cmd.chars().count(), 20);
        let (st_short, mut rx3) = peeks_state(Some(brief(
            "appr-short",
            PEEK_ID,
            "bash",
            short_cmd,
            None,
            None,
        )));
        let mut rt_short = run_app(st_short, (1280.0, 900.0));
        drain_cmds(&mut rx3);
        assert!(
            has_named_in_card(&rt_short, &card_key, "Allow"),
            "20-char one-line command must show Allow"
        );
        assert!(has_named_in_card(&rt_short, &card_key, "Deny"));
        assert_no_horizontal_overflow(&rt_short, "peeks-tab", "peek short call approval");

        rt_short.click(&format!("peek-allow-{PEEK_ID}"));
        rt_short.frame(0.1);
        let cmds = drain_cmds(&mut rx3);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RespondApproval {
                    approval_id,
                    allow: true,
                }) if approval_id == "appr-short"
            )),
            "clicking Allow must send allow: true; got {cmds:?}"
        );

        // Exact 80-char boundary -> Allow; 81 chars -> no Allow, Deny + Open.
        let exact_80 = "a".repeat(80);
        let (st_80, _rx4) = peeks_state(Some(brief("appr-80", PEEK_ID, "bash", &exact_80, None, None)));
        let rt_80 = run_app(st_80, (1280.0, 900.0));
        assert!(has_named_in_card(&rt_80, &card_key, "Allow"));

        let over_81 = "a".repeat(81);
        let (st_81, _rx5) = peeks_state(Some(brief("appr-81", PEEK_ID, "bash", &over_81, None, None)));
        let rt_81 = run_app(st_81, (1280.0, 900.0));
        assert!(!has_named_in_card(&rt_81, &card_key, "Allow"));
        assert!(has_named_in_card(&rt_81, &card_key, "Deny"));
        assert!(has_named_in_card(&rt_81, &card_key, "Open"));
    }

    #[test]
    fn b108e_p115_own_call_with_rule_on_hides_allow() {
        let card_key = format!("peek-card-{PEEK_ID}");

        // Non-owner with approval_rule = "others" and own requested_by -> no Allow, Deny + Open exist.
        let (mut st, _rx) = peeks_state(Some(brief(
            "appr-own",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        )));
        st.app.server_meta.approval_rule = Some("others".into());
        st.app.user.id = "u-alice".into();
        st.app.user.role = "member".into();
        let rt = run_app(st, (1280.0, 900.0));
        assert!(
            !has_named_in_card(&rt, &card_key, "Allow"),
            "non-owner must NOT get Allow on own call when approval_rule = others"
        );
        assert!(has_named_in_card(&rt, &card_key, "Deny"));
        assert!(has_named_in_card(&rt, &card_key, "Open"));

        // Owner with approval_rule = "others" and own requested_by -> Allow exists.
        let (mut st_owner, _rx2) = peeks_state(Some(brief(
            "appr-own",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        )));
        st_owner.app.server_meta.approval_rule = Some("others".into());
        st_owner.app.user.id = "u-alice".into();
        st_owner.app.user.role = "owner".into();
        let rt_owner = run_app(st_owner, (1280.0, 900.0));
        assert!(
            has_named_in_card(&rt_owner, &card_key, "Allow"),
            "owner may still Allow own call even when approval_rule = others"
        );

        // Viewer -> no Allow, no Deny; Open exists.
        let (mut st_viewer, _rx3) = peeks_state(Some(brief(
            "appr-v",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            None,
        )));
        st_viewer.app.user.id = "u-bob".into();
        st_viewer.app.user.role = "viewer".into();
        let rt_viewer = run_app(st_viewer, (1280.0, 900.0));
        assert!(!has_named_in_card(&rt_viewer, &card_key, "Allow"));
        assert!(!has_named_in_card(&rt_viewer, &card_key, "Deny"));
        assert!(has_named_in_card(&rt_viewer, &card_key, "Open"));
    }

    #[test]
    fn b108e_x50_peek_card_children_are_keyed_across_data_loads() {
        let (st, _rx) = peeks_state(None);
        let mut rt = run_app(st, (1280.0, 900.0));

        // Load live peek lines into the card (the exact transition that triggered X-50).
        rt.state.app.sessions[1].waiting = true;
        rt.state.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "text": "Running cargo test" })],
                agents: Vec::new(),
                approvals: vec![brief(
                    "appr-live",
                    PEEK_ID,
                    "bash",
                    "cargo test",
                    None,
                    None,
                )],
            },
        );
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        rt.frame(0.2);
        rt.frame(0.25);

        let card_key = format!("peek-card-{PEEK_ID}");
        let all = rt.elements();
        let card_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(card_key.as_str()))
            .expect("peek card element");
        let direct_children: Vec<_> = all
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(card_idx))
            .collect();
        assert!(
            direct_children.len() >= 4,
            "expected header, meta, preview, approval (+ actions) under peek card"
        );
        for child in &direct_children {
            assert!(
                child.key.is_some(),
                "every direct child of {card_key} must carry a .key(..) to avoid unkeyed sibling shift; found unkeyed child at {}",
                child.path
            );
        }
        for parent_key in [
            format!("peek-meta-{PEEK_ID}"),
            format!("peek-approval-{PEEK_ID}"),
            format!("peek-approval-body-{PEEK_ID}"),
            format!("peek-approval-actions-{PEEK_ID}"),
            format!("peek-actions-{PEEK_ID}"),
        ] {
            let p_idx = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some(parent_key.as_str()))
                .unwrap_or_else(|| panic!("missing keyed container {parent_key}"));
            for child in all.iter().filter(|e| !e.exiting && e.parent == Some(p_idx)) {
                assert!(
                    child.key.is_some(),
                    "every direct child of {parent_key} must carry a .key(..); found unkeyed child at {}",
                    child.path
                );
            }
        }
        assert!(
            has_key(&rt, "peeks-list"),
            "peeks list container must be keyed"
        );
        assert_no_horizontal_overflow(&rt, "peeks-tab", "peek card after live peek load");
    }

    fn t57_has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn t57_peek_event(text: &str) -> crate::worker::BackendEvent {
        crate::worker::BackendEvent::Server(pp_protocol::ServerEvent::Peek(PeekSummary {
            conversation_id: PEEK_ID,
            lines: vec![json!({ "text": text })],
            agents: Vec::new(),
            approvals: Vec::new(),
        }))
    }

    /// X-130: a new peek line with the same number of peeks shows at once: the inspector memo
    /// reads a peeks revision, not the count.
    #[test]
    fn t57_x130_new_peek_line_with_the_same_count_redraws_peeks() {
        let (st, _rx) = peeks_state(None);
        let mut rt = run_app(st, (1280.0, 900.0));
        let first = t57_peek_event("Running cargo test");
        rt.update(move |s, _tx| s.take_backend_event(first));
        rt.frame(0.2);
        assert!(t57_has_text(&rt, "Running cargo test"));

        let second = t57_peek_event("Writing the report");
        rt.update(move |s, _tx| s.take_backend_event(second));
        rt.frame(0.3);
        assert_eq!(rt.state.app.peeks.len(), 1, "same count");
        assert!(
            t57_has_text(&rt, "Writing the report"),
            "the new peek line must show"
        );
        assert!(!t57_has_text(&rt, "Running cargo test"));
    }

    /// X-130: the approval rule changes who gets Allow in a peek card.
    #[test]
    fn t57_x130_approval_rule_change_redraws_peeks() {
        let (mut st, _rx) = peeks_state(Some(brief(
            "appr-own",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        )));
        st.app.user.id = "u-alice".into();
        st.app.user.role = "member".into();
        let card_key = format!("peek-card-{PEEK_ID}");
        let mut rt = run_app(st, (1280.0, 900.0));
        assert!(has_named_in_card(&rt, &card_key, "Allow"), "no rule: Allow");

        rt.update(|s, _tx| s.app.server_meta.approval_rule = Some("others".into()));
        rt.frame(0.2);
        assert!(
            !has_named_in_card(&rt, &card_key, "Allow"),
            "rule \"others\": a member must not get Allow on an own call"
        );
    }

    /// The words of the Peeks tile preview of worker `PEEK_ID` whose last peek line is a `user` line.
    #[inline(never)]
    fn own2_tile_preview(message: &str) -> String {
        let (mut st, _rx) = peeks_state(None);
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "kind": "user", "text": message })],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        let rt = run_app(st, (1280.0, 900.0));
        assert_no_horizontal_overflow(&rt, "peeks-tab", "peek tile with a user line");
        let key = format!("peek-preview-{PEEK_ID}");
        let all = rt.elements();
        let Some(root) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
        else {
            return String::new();
        };
        let mut parts = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            let mut cur = Some(idx);
            while let Some(i) = cur {
                if i == root {
                    if !e.exiting
                        && let Some(t) = &e.text
                    {
                        parts.push(t.clone());
                    }
                    break;
                }
                cur = all[i].parent;
            }
        }
        let shown = parts.join(" ");
        eprintln!("own2 tile: {shown:?}");
        shown
    }

    /// X-353: a `user` line in the Peeks tile shows its source and its words, never the relay marker.
    #[test]
    fn own2_x353_peek_tile_user_line_gist() {
        let cases: [(&str, &str, &str); 5] = [
            (
                "[via linked session session-1f4ed39c-78ed-40bb-acba-c46e70683231] Message from linked session session-1f4ed39c-78ed-40bb-acba-c46e70683231, written by another session's agent.\n<linked-session-message>\nFix the team bar.\n</linked-session-message>",
                "From a linked session",
                "Fix the team bar.",
            ),
            (
                "[via linked session session-abc] Message from linked session session-abc, written by another session's agent.\n<linked-session-message>\nA long message that the server cut",
                "From a linked session",
                "A long message that the server cut",
            ),
            ("[via PiP] Check the build.", "Via PiP", "Check the build."),
            (
                "[via relay discord-with-a-very-long-channel-name-that-keeps-going-on-and-on] Hello from the chat.",
                "Via relay discord",
                "Hello from the chat.",
            ),
            ("[scheduled] Run the nightly check.", "Scheduled", "Run the nightly check."),
        ];
        for (message, source, words) in cases {
            let got = own2_tile_preview(message);
            assert!(
                !got.contains("[via")
                    && !got.contains("[scheduled]")
                    && !got.contains("Message from linked session")
                    && !got.contains("linked-session-message"),
                "raw relay text in the tile: {got:?}"
            );
            assert!(got.contains(source), "source {source:?} missing: {got:?}");
            assert!(got.contains(words), "words {words:?} missing: {got:?}");
        }
    }

    /// CH-02: a Peeks tile whose last line is an `artifact` call shows its title, not its SVG.
    #[test]
    fn ch02_peek_tile_artifact_call_shows_its_title() {
        let (mut st, _rx) = peeks_state(None);
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "kind": "tool", "name": "artifact", "args": { "id": "flow", "title": "Server to Desktop Flow", "content": "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>" }, "status": "running" })],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        let rt = run_app(st, (1280.0, 900.0));
        let texts: Vec<String> = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text.clone())
            .collect();
        assert!(
            texts.iter().any(|t| t.contains("Artifact Server to Desktop Flow")),
            "{texts:?}"
        );
        assert!(!texts.iter().any(|t| t.contains("<svg")), "{texts:?}");
    }
    fn peek_lists(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<Vec<ConversationId>> {
        drain_cmds(rx)
            .into_iter()
            .filter_map(|cmd| match cmd {
                BackendCommand::App(AppAction::SubscribePeeks(ids)) => Some(ids),
                _ => None,
            })
            .collect()
    }

    fn bounds(rt: &Runtime<DesktopState>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|el| !el.exiting && el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
            .rect
    }

    fn check_peeks_layout(viewport: (f32, f32), wide: bool) {
        let (mut st, mut rx) = peeks_state(None);
        st.app.inspector = InspectorTab::None;
        st.app.connection_id = Some("test".into());
        st.toggle_peeks();
        for id in 202..=225 {
            st.app.sessions.push(SessionListItem {
                busy: true,
                ..selection_session(id)
            });
        }
        let mut rt = run_app(st, viewport);
        assert_eq!(has_key(&rt, "peeks-column"), wide);
        assert_eq!(has_key(&rt, "peeks-strip"), !wide);
        let main = bounds(&rt, "main-pane");
        let panel = bounds(&rt, if wide { "peeks-column" } else { "peeks-strip" });
        if wide {
            assert!(main[2] >= 400.0 && main[0] + main[2] <= panel[0] + 0.5);
        } else {
            assert!(panel[0] >= main[0] && panel[0] + panel[2] <= main[0] + main[2] + 0.5);
            assert!(panel[3] <= 110.0);
        }
        let visible = rt.state.wanted_peek_ids();
        assert!(
            visible.contains(&201) && !visible.contains(&225),
            "{visible:?}"
        );
        let clip = bounds(&rt, "peeks-scroll");
        for id in 201..=225 {
            let card = bounds(&rt, &format!("peek-card-{id}"));
            let intersects =
                (0..2).all(|i| card[i] < clip[i] + clip[i + 2] && card[i] + card[i + 2] > clip[i]);
            assert_eq!(
                visible.contains(&id),
                intersects,
                "{id} {card:?} in {clip:?}"
            );
        }
        // A call can start after its session has a stable slot far beyond the viewport.
        rt.update(|s, tx| {
            s.tick_peeks(0.20, tx);
            s.app.sessions[1].waiting = true;
            s.app.sessions.last_mut().unwrap().waiting = true;
            s.app.sessions_rev += 1;
        });
        assert!(peek_lists(&mut rx).is_empty());
        for _ in 0..3 {
            rt.frame(0.016);
        }
        assert!(has_key(&rt, "peeks-jump-after"));
        rt.click("peeks-jump-after");
        for _ in 0..6 {
            rt.frame(0.016);
        }
        assert!(has_key(&rt, "peeks-jump-before"));
        let after = rt.state.wanted_peek_ids();
        assert!(after.contains(&225) && !after.contains(&201), "{after:?}");
        assert!(peek_lists(&mut rx).is_empty());
        rt.update(|s, tx| s.tick_peeks(1.0, tx));
        assert_eq!(peek_lists(&mut rx), vec![after.clone()]);
        rt.update(|s, _| s.set_window_focused(false));
        assert_eq!(peek_lists(&mut rx), vec![Vec::<u64>::new()]);
        rt.update(|s, tx| {
            s.set_window_focused(true);
            s.tick_peeks(2.0, tx);
            s.tick_peeks(2.24, tx);
        });
        assert!(peek_lists(&mut rx).is_empty());
        rt.update(|s, tx| s.tick_peeks(2.26, tx));
        assert_eq!(peek_lists(&mut rx), vec![after]);

        rt.update(|s, _| s.open_inspector(InspectorTab::Files));
        // On narrow windows the strip moves above the top bar during this transition.
        for _ in 0..30 {
            rt.frame(0.016);
        }
        assert!(has_key(&rt, "peeks-strip") && !has_key(&rt, "peeks-column"));
        let strip = bounds(&rt, "peeks-strip");
        let files = bounds(&rt, "inspector-slot");
        assert!(
            strip[0] + strip[2] <= files[0] + 0.5 || strip[1] + strip[3] <= files[1] + 0.5,
            "strip {strip:?} covered by inspector {files:?}"
        );
        rt.click("peeks-hide");
        for _ in 0..4 {
            rt.frame(0.016);
        }
        assert!(!rt.state.peeks_enabled && !has_key(&rt, "peeks-strip"));
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        rt.update(|s, tx| s.tick_peeks(3.0, tx));
        assert_eq!(peek_lists(&mut rx), vec![Vec::<u64>::new()]);
    }

    #[test]
    fn peeks_narrow_strip_jumps_and_settles() {
        check_peeks_layout((800.0, 800.0), false);
    }

    #[test]
    fn peeks_wide_column_jumps_and_settles() {
        check_peeks_layout((1420.0, 840.0), true);
    }

    #[test]
    fn peeks_strip_shows_only_one_agent_and_opens_the_call_without_allowing_it() {
        let (mut st, _rx) = peeks_state(Some(brief("ask", 503, "bash", "ls", None, None)));
        st.app.inspector = InspectorTab::None;
        st.toggle_peeks();
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: Vec::new(),
                agents: vec![
                    json!({"conversationId": 501}),
                    json!({"conversationId": 503}),
                ],
                approvals: vec![brief("ask", 503, "bash", "ls", None, None)],
            },
        );
        let mut rt = run_app(st, (850.0, 820.0));
        assert!(has_key(&rt, "peek-agent-201-503"));
        assert!(!has_key(&rt, "peek-agent-201-501"));
        assert_eq!(rt.state.wanted_peek_ids(), vec![201, 503]);
        assert!(!has_key(&rt, "peek-allow-201"));
        rt.click("peek-open-201");
        rt.frame(0.016);
        assert_eq!(rt.state.app.active_session, Some(503));
    }

    #[test]
    fn peeks_folded_team_only_requests_the_worker_in_the_summary() {
        let (mut st, _) = peeks_state(None);
        st.app.inspector = InspectorTab::None;
        for id in 501..=502 {
            st.app.sessions.push(SessionListItem {
                busy: true,
                linked_from: Some(pp_protocol::types::LinkRef { id: ACTIVE_ID }),
                ..selection_session(id)
            });
        }
        let mut rt = run_app(st, (1280.0, 960.0));
        let folded = rt.state.wanted_peek_ids();
        assert_eq!(folded.len(), 1);
        assert!([501, 502].contains(&folded[0]));
        rt.update(|s, _| {
            s.team_bar_open.insert(ACTIVE_ID, true);
        });
        for _ in 0..30 {
            rt.frame(0.016);
        }
        let mut expanded = rt.state.wanted_peek_ids();
        expanded.sort_unstable();
        assert_eq!(
            expanded,
            vec![501, 502],
            "list {:?}, first {:?}, second {:?}",
            bounds(&rt, &format!("team-bar-list-{ACTIVE_ID}")),
            bounds(&rt, "team-peek-501"),
            bounds(&rt, "team-peek-502")
        );
        rt.update(|s, _| {
            s.team_bar_open.insert(ACTIVE_ID, false);
        });
        for _ in 0..30 {
            rt.frame(0.016);
        }
        assert_eq!(rt.state.wanted_peek_ids(), folded);
    }

    #[test]
    fn peeks_does_not_allow_a_cached_or_clipped_call() {
        let (mut st, _) = peeks_state(None);
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: Vec::new(),
                agents: Vec::new(),
                approvals: vec![brief("old", PEEK_ID, "bash", "ls", None, None)],
            },
        );
        let mut rt = run_app(st, (1280.0, 900.0));
        assert!(!has_key(&rt, "peek-allow-201"));
        rt.update(|s, _| {
            s.app.sessions[1].waiting = true;
            s.app.sessions_rev += 1;
        });
        for _ in 0..4 {
            rt.frame(0.016);
        }
        assert!(has_key(&rt, "peek-allow-201"));
        rt.update(|s, _| s.peek_visibility.subject(201, false));
        rt.frame(0.016);
        assert!(!has_key(&rt, "peek-allow-201"));
        assert!(has_key(&rt, "peek-approval-open-201"));
    }

    fn selection_session(id: ConversationId) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(format!("Session {id}")),
            cwd: "/tmp/work".into(),
            updated_at: 1_765_970_000_000,
            ..Default::default()
        }
    }

    /// P-114: the Peeks tab selects working, waiting, subagent-working, finished-unseen, pinned,
    /// and just-left sessions, never idle or archived ones, in web tile rank order.
    #[test]
    fn p114_peek_selection_matches_web_tile_rules() {
        let (mut st, _rx) = peeks_state(None);
        st.app.sessions.clear();
        st.app.active_session = Some(10);
        st.app.inspector = InspectorTab::None;
        st.app.seen_clock.since = Some(1);

        let mut idle = selection_session(20);
        idle.title = Some("Idle".into());
        st.app.sessions.push(idle);
        let mut pinned = selection_session(26);
        pinned.title = Some("Pinned".into());
        st.app.sessions.push(pinned);
        st.app.pinned_sessions.push(26);
        let mut sub_working = selection_session(24);
        sub_working.subagents = Some(HashMap::from([("working".to_string(), 2)]));
        st.app.sessions.push(sub_working);
        let mut busy = selection_session(21);
        busy.busy = true;
        st.app.sessions.push(busy);
        let mut waiting = selection_session(22);
        waiting.waiting = true;
        st.app.sessions.push(waiting);
        let mut sub_waiting = selection_session(23);
        sub_waiting.subagents = Some(HashMap::from([("waiting".to_string(), 1)]));
        st.app.sessions.push(sub_waiting);
        let mut unseen = selection_session(25);
        unseen.ended_at = Some(100);
        st.app.sessions.push(unseen);
        let mut archived = selection_session(27);
        archived.busy = true;
        archived.archived = Some(true);
        st.app.sessions.push(archived);
        let left = selection_session(10);
        st.app.sessions.push(left);

        st.dispatch(AppAction::SwitchSession(Some(20)));
        assert_eq!(st.app.active_session, Some(20));
        assert_eq!(st.last_left_session, Some(10));
        assert_eq!(
            peek_candidate_ids(&st),
            vec![22, 23, 24, 21, 25, 26, 10],
            "waiting, working, unseen, pinned, then just-left; no idle or archived"
        );

        // A newly opened session that was a tile leaves its slot to the session just left.
        let before: Vec<ConversationId> = peek_candidate_ids(&st);
        let pinned_at = before.iter().position(|id| *id == 26).unwrap();
        st.dispatch(AppAction::SwitchSession(Some(26)));
        let after = peek_candidate_ids(&st);
        assert_eq!(
            after[pinned_at], 20,
            "just-left session takes the opened tile's old slot"
        );
    }

    /// P-114: a tile lists up to three subagents at work, waiting calls first, each with what it
    /// does now; the rest are counted and open the Subagents board.
    #[test]
    fn p114_peek_tile_shows_subagent_rows_and_more() {
        let (mut st, _rx) = peeks_state(None);
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "kind": "text", "text": "Coordinating the work" })],
                agents: vec![
                    json!({ "name": "Researcher", "conversationId": 501, "asked": "Check API" }),
                    json!({ "name": "Writer", "conversationId": 502, "asked": "Draft report" }),
                    json!({ "name": "Tester", "conversationId": 503 }),
                    json!({ "name": "Reviewer", "conversationId": 504 }),
                ],
                approvals: vec![brief(
                    "appr-agent",
                    503,
                    "bash",
                    "cargo test",
                    None,
                    None,
                )],
            },
        );
        st.app.peeks.insert(
            501,
            PeekSummary {
                conversation_id: 501,
                lines: vec![json!({ "kind": "shell", "command": "cargo test -p api" })],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        st.app.peeks.insert(
            502,
            PeekSummary {
                conversation_id: 502,
                lines: vec![json!({ "kind": "text", "text": "Comparing results" })],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        assert!(st.wanted_peek_ids().is_empty(), "no layout yet");
        let mut rt = run_app(st, (1280.0, 960.0));
        assert_eq!(
            rt.state.wanted_peek_ids(),
            vec![PEEK_ID, 503, 501, 502],
            "tiles first, then visible agents only; not the fourth under More"
        );
        assert!(t57_has_text(&rt, "Tester"));
        assert!(t57_has_text(&rt, "needs approval"));
        assert!(t57_has_text(&rt, "bash cargo test"));
        assert!(t57_has_text(&rt, "Researcher"));
        assert!(t57_has_text(&rt, "$ cargo test -p api"));
        assert!(t57_has_text(&rt, "Comparing results"));
        assert!(!t57_has_text(&rt, "Reviewer"), "fourth agent is counted");
        assert!(t57_has_text(&rt, "1 more"));
        assert!(has_key(&rt, &format!("peek-agent-{PEEK_ID}-503")));
        assert!(has_key(&rt, &format!("peek-agents-more-{PEEK_ID}")));
        assert_no_horizontal_overflow(&rt, "peeks-tab", "peek tile subagent rows");

        rt.click(&format!("peek-agent-{PEEK_ID}-501"));
        rt.frame(0.08);
        assert_eq!(
            rt.state.app.active_session,
            Some(501),
            "clicking a subagent row opens its conversation"
        );
    }

    #[test]
    fn p114_more_subagents_opens_subagents_board_at_first_remaining() {
        let (mut st, _rx) = peeks_state(None);
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "kind": "text", "text": "Working" })],
                agents: vec![
                    json!({ "name": "One", "conversationId": 601 }),
                    json!({ "name": "Two", "conversationId": 602 }),
                    json!({ "name": "Three", "conversationId": 603 }),
                    json!({ "name": "Four", "conversationId": 604 }),
                    json!({ "name": "Five", "conversationId": 605 }),
                ],
                approvals: Vec::new(),
            },
        );
        let mut rt = run_app(st, (1280.0, 960.0));
        rt.click(&format!("peek-agents-more-{PEEK_ID}"));
        rt.frame(0.08);
        assert_eq!(rt.state.subagents_board_selected, Some(604));
        assert_eq!(
            rt.state.workspace_board,
            Some(crate::app_state::WorkspaceBoard::Subagents)
        );
    }

}
