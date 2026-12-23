use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, SessionApprovalBrief, SessionListItem};
use pp_state::family::{FamilyIndex, relative_age};
use pp_state::{
    AppAction, Need, Priority, RowStatus, SessionMark, Slot, failing_count, live_subagents,
};
use rune::{
    Color, Cursor, Drag, El, ElementInfo, Icon, Key, KeyEvent, KeyPlatform, Mods, Phase, TextStyle, Tx,
    col, el, row, text,
};
use rune_kit::{Kit, headless};

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{BADGE, KEYCAP, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

use super::{add_tag_to_filter, toggle_multi_select};

#[derive(Default)]
struct SelectionDrag {
    seq: u64,
    start_id: ConversationId,
    adding: bool,
    before: HashSet<ConversationId>,
    reached: Option<ConversationId>,
}

#[derive(Default)]
struct SelectionTrack {
    state_ptr: usize,
    last_rev: u64,
    last_now_secs: f64,
    last_selected_nonempty: bool,
    anchor: Option<ConversationId>,
    suppress_press: Option<ConversationId>,
    next_drag_seq: u64,
    active_drag: Option<SelectionDrag>,
}

thread_local! {
    static SELECTION_TRACK: RefCell<SelectionTrack> = RefCell::new(SelectionTrack::default());
}

pub(super) fn clear_selection_anchor() {
    SELECTION_TRACK.with(|cell| {
        let mut track = cell.borrow_mut();
        track.anchor = None;
        track.last_selected_nonempty = false;
        track.active_drag = None;
    });
}

fn sync_track(track: &mut SelectionTrack, st: &DesktopState) {
    let ptr = st as *const DesktopState as usize;
    if track.state_ptr != ptr
        || st.app.sessions_rev < track.last_rev
        || st.now_secs < track.last_now_secs
    {
        *track = SelectionTrack {
            state_ptr: ptr,
            last_rev: st.app.sessions_rev,
            last_now_secs: st.now_secs,
            ..SelectionTrack::default()
        };
    } else {
        if track.last_selected_nonempty && st.app.multi_selected.is_empty() {
            track.anchor = None;
            track.active_drag = None;
            track.last_selected_nonempty = false;
        }
        track.last_rev = st.app.sessions_rev;
        track.last_now_secs = st.now_secs;
    }
}

struct VisibleSidebarRows {
    rows: Vec<(ConversationId, [f32; 4])>,
    scroll_rect: Option<[f32; 4]>,
}

fn visible_sidebar_rows(elements: &[ElementInfo]) -> VisibleSidebarRows {
    let list_idx = elements
        .iter()
        .position(|e| !e.exiting && e.key.as_deref() == Some("sidebar-grouped-list"));
    let scroll_rect = elements
        .iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("sidebar-sessions-scroll"))
        .map(|e| e.rect);

    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for e in elements {
        if e.exiting {
            continue;
        }
        let Some(key) = e.key.as_deref() else {
            continue;
        };
        let Some(rest) = key.strip_prefix("sess-row-") else {
            continue;
        };
        if let Some(anc) = list_idx {
            let mut cur = e.parent;
            let mut under_list = false;
            while let Some(i) = cur {
                if i == anc {
                    under_list = true;
                    break;
                }
                cur = elements[i].parent;
            }
            if !under_list {
                continue;
            }
        }
        let Some(id_str) = rest.rsplit('-').next() else {
            continue;
        };
        let Ok(id) = id_str.parse::<ConversationId>() else {
            continue;
        };
        if seen.insert(id) {
            rows.push((id, e.rect));
        }
    }
    VisibleSidebarRows { rows, scroll_rect }
}

fn visible_span(
    rows: &[(ConversationId, [f32; 4])],
    from: ConversationId,
    to: ConversationId,
) -> Vec<ConversationId> {
    let a = rows.iter().position(|&(id, _)| id == from);
    let b = rows.iter().position(|&(id, _)| id == to);
    match (a, b) {
        (Some(i), Some(j)) => {
            let (lo, hi) = if i <= j { (i, j) } else { (j, i) };
            rows[lo..=hi].iter().map(|&(id, _)| id).collect()
        }
        _ => vec![to],
    }
}

fn row_at_window_y(
    rows: &[(ConversationId, [f32; 4])],
    scroll_rect: Option<[f32; 4]>,
    wy: f32,
) -> Option<ConversationId> {
    let first = rows.first()?;
    let last = rows.last()?;
    let clamped_y = match scroll_rect {
        Some([_, sy, _, sh]) if sh > 4.0 => wy.clamp(sy + 2.0, sy + sh - 2.0),
        _ => wy,
    };
    for &(id, [_, ry, _, rh]) in rows {
        if rh > 0.0 && clamped_y >= ry && clamped_y <= ry + rh {
            return Some(id);
        }
    }
    if clamped_y < first.1[1] {
        return Some(first.0);
    }
    if clamped_y > last.1[1] + last.1[3] {
        return Some(last.0);
    }
    None
}

fn select_range_to(st: &mut DesktopState, target_id: ConversationId, elements: &[ElementInfo]) {
    let VisibleSidebarRows { rows, .. } = visible_sidebar_rows(elements);
    let is_visible = |id: ConversationId| rows.iter().any(|&(rid, _)| rid == id);

    let anchor = SELECTION_TRACK.with(|cell| {
        let mut track = cell.borrow_mut();
        sync_track(&mut track, st);
        match track.anchor {
            Some(a) if is_visible(a) => a,
            _ => {
                let single_selected = if st.app.multi_selected.len() == 1 {
                    st.app
                        .multi_selected
                        .iter()
                        .copied()
                        .next()
                        .filter(|&id| is_visible(id))
                } else {
                    None
                };
                let chosen = single_selected
                    .or_else(|| st.app.active_session.filter(|&id| is_visible(id)))
                    .unwrap_or(target_id);
                track.anchor = Some(chosen);
                chosen
            }
        }
    });

    for id in visible_span(&rows, anchor, target_id) {
        st.app.multi_selected.insert(id);
    }
    st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
    SELECTION_TRACK.with(|cell| {
        let mut track = cell.borrow_mut();
        track.last_rev = st.app.sessions_rev;
        track.last_selected_nonempty = !st.app.multi_selected.is_empty();
    });
}

fn toggle_row_selection(st: &mut DesktopState, id: ConversationId) {
    toggle_multi_select(st, id);
    SELECTION_TRACK.with(|cell| {
        let mut track = cell.borrow_mut();
        sync_track(&mut track, st);
        track.anchor = Some(id);
        track.last_rev = st.app.sessions_rev;
        track.last_selected_nonempty = !st.app.multi_selected.is_empty();
    });
}

fn handle_row_plain_press(st: &mut DesktopState, sess_id: ConversationId) {
    let suppressed = SELECTION_TRACK.with(|cell| {
        let mut track = cell.borrow_mut();
        let hit = track.suppress_press == Some(sess_id);
        track.suppress_press = None;
        hit
    });
    if suppressed {
        return;
    }
    if !st.app.multi_selected.is_empty() {
        st.app.multi_selected.clear();
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
    }
    clear_selection_anchor();
    st.select_session(sess_id);
}

fn is_mod_drag(d: &Drag, platform: KeyPlatform) -> bool {
    let m = d.press_mods();
    crate::keys::mod_held(m, platform) && !m.alt && !m.shift && !d.touch()
}

fn is_mac_ctrl_click(d: &Drag, platform: KeyPlatform) -> bool {
    let m = d.press_mods();
    platform == KeyPlatform::Mac && m.ctrl && !m.cmd && !m.alt && !m.shift && !d.touch()
}

fn apply_mod_drag_at(st: &mut DesktopState, seq: u64, wy: f32, elements: &[ElementInfo]) {
    let VisibleSidebarRows { rows, scroll_rect } = visible_sidebar_rows(elements);
    let Some(target_id) = row_at_window_y(&rows, scroll_rect, wy) else {
        return;
    };
    let updated = SELECTION_TRACK.with(|cell| {
        let mut track = cell.borrow_mut();
        let drag = track.active_drag.as_mut()?;
        if drag.seq != seq || drag.reached == Some(target_id) {
            return None;
        }
        drag.reached = Some(target_id);
        let mut next = drag.before.clone();
        for id in visible_span(&rows, drag.start_id, target_id) {
            if drag.adding {
                next.insert(id);
            } else {
                next.remove(&id);
            }
        }
        Some(next)
    });
    if let Some(next) = updated {
        st.app.multi_selected = next;
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        SELECTION_TRACK.with(|cell| {
            let mut track = cell.borrow_mut();
            track.last_rev = st.app.sessions_rev;
            track.last_selected_nonempty = !st.app.multi_selected.is_empty();
        });
    }
}

fn handle_row_drag(st: &mut DesktopState, sess_id: ConversationId, d: &mut Drag, tx: &mut Tx) {
    let platform = tx.key_platform();
    if is_mac_ctrl_click(d, platform) {
        match d.phase {
            Phase::Down => {
                SELECTION_TRACK.with(|cell| {
                    cell.borrow_mut().suppress_press = Some(sess_id);
                });
            }
            Phase::Move => {}
            Phase::Up => {
                let moved_past_slop = d.dx.abs() > 4.0 || d.dy.abs() > 4.0;
                let inside = d.x >= 0.0 && d.x <= d.w && d.y >= 0.0 && d.y <= d.h;
                if !d.cancelled() && !moved_past_slop && inside {
                    st.open_overlay(Overlay::SessionActions {
                        session_id: sess_id,
                    });
                } else {
                    SELECTION_TRACK.with(|cell| {
                        cell.borrow_mut().suppress_press = None;
                    });
                }
            }
        }
        return;
    }

    if !is_mod_drag(d, platform) {
        if d.phase == Phase::Down {
            SELECTION_TRACK.with(|cell| {
                cell.borrow_mut().suppress_press = None;
            });
        }
        return;
    }

    match d.phase {
        Phase::Down => {
            let before = st.app.multi_selected.clone();
            let adding = !before.contains(&sess_id);
            if adding {
                st.app.multi_selected.insert(sess_id);
            } else {
                st.app.multi_selected.remove(&sess_id);
            }
            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
            SELECTION_TRACK.with(|cell| {
                let mut track = cell.borrow_mut();
                sync_track(&mut track, st);
                track.next_drag_seq = track.next_drag_seq.wrapping_add(1);
                let seq = track.next_drag_seq;
                track.anchor = Some(sess_id);
                track.suppress_press = Some(sess_id);
                track.last_rev = st.app.sessions_rev;
                track.last_selected_nonempty = !st.app.multi_selected.is_empty();
                track.active_drag = Some(SelectionDrag {
                    seq,
                    start_id: sess_id,
                    adding,
                    before,
                    reached: Some(sess_id),
                });
            });
        }
        Phase::Move => {
            let seq = SELECTION_TRACK.with(|cell| {
                cell.borrow()
                    .active_drag
                    .as_ref()
                    .filter(|drag| drag.start_id == sess_id)
                    .map(|drag| drag.seq)
            });
            if let Some(seq) = seq {
                let wy = d.window_point()[1];
                tx.read_elements(move |st: &mut DesktopState, elements: &[ElementInfo], _tx| {
                    apply_mod_drag_at(st, seq, wy, elements);
                });
            }
        }
        Phase::Up => {
            if d.cancelled() {
                let restore = SELECTION_TRACK.with(|cell| {
                    let mut track = cell.borrow_mut();
                    track.suppress_press = None;
                    track
                        .active_drag
                        .take_if(|drag| drag.start_id == sess_id)
                        .map(|drag| drag.before)
                });
                if let Some(before) = restore {
                    st.app.multi_selected = before;
                    st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                    SELECTION_TRACK.with(|cell| {
                        let mut track = cell.borrow_mut();
                        track.last_rev = st.app.sessions_rev;
                        track.last_selected_nonempty = !st.app.multi_selected.is_empty();
                    });
                }
                return;
            }

            let moved_past_slop = d.dx.abs() > 4.0 || d.dy.abs() > 4.0;
            let seq = SELECTION_TRACK.with(|cell| {
                let mut track = cell.borrow_mut();
                if moved_past_slop {
                    track.suppress_press = None;
                }
                track
                    .active_drag
                    .as_ref()
                    .filter(|drag| drag.start_id == sess_id)
                    .map(|drag| drag.seq)
            });
            if let Some(seq) = seq {
                let wy = d.window_point()[1];
                tx.read_elements(move |st: &mut DesktopState, elements: &[ElementInfo], _tx| {
                    apply_mod_drag_at(st, seq, wy, elements);
                    SELECTION_TRACK.with(|cell| {
                        let mut track = cell.borrow_mut();
                        if track
                            .active_drag
                            .as_ref()
                            .is_some_and(|drag| drag.seq == seq)
                        {
                            track.active_drag = None;
                        }
                    });
                });
            }
        }
    }
}

/// The smallest hit area of a row control (WCAG 2.5.8, AY-03).
const MIN_HIT: f32 = 24.0;
/// The column of the state mark: the title starts under the name in its group's head, so a row
/// with no mark does not look indented.
const MARK_W: f32 = 12.0;

fn row_action_button(
    content: El,
    label: impl Into<String>,
    help: &str,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content = kit_focus_ring(content.cursor(Cursor::Pointer).hit().help(help), k);
    headless::Button::new(content)
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

pub(super) fn can_steer(s: &DesktopState) -> bool {
    !s.app.user.role.eq_ignore_ascii_case("viewer")
}

/// Whether `sess`'s worktree is released or releasing (`web/store-state.js:363` `worktreeReleasedOf`).
fn is_released(s: &DesktopState, sess: &SessionListItem) -> bool {
    sess.worktree_released.is_some()
        || s.app
            .rooms
            .get(&sess.id)
            .is_some_and(|r| r.header.worktree_released.is_some())
}

/// Short local-draft marker for the session list (`web/session-draft.js:15-47, 74-140`), never
/// exposing the draft's words or filenames.
fn draft_label(s: &DesktopState, sess: &SessionListItem, released: bool) -> Option<String> {
    if released || !can_steer(s) {
        return None;
    }

    let untitled = sess.title.as_deref().is_none_or(|t| t.trim().is_empty());
    let draft = s.draft_for(sess.id).trim();
    if !draft.is_empty() {
        if !untitled || draft.chars().count() > 500 {
            return Some("Draft".to_string());
        }
        if draft.contains("[Pasted text #") {
            return Some("Draft · paste".to_string());
        }
        let words = draft.split_whitespace().count();
        return Some(format!(
            "Draft · {words} {}",
            if words == 1 { "word" } else { "words" }
        ));
    }

    if !s.pending_attachments.of(sess.id).is_empty() {
        return Some(if untitled {
            "Draft · file".to_string()
        } else {
            "Draft".to_string()
        });
    }

    None
}

/// The narrowest a row's title gets before the chips and the state word after it give way
/// (CB-01): about 5 characters of the 13.5 pt title and its ellipsis, enough to tell rows apart.
const TITLE_MIN: f32 = 48.0;
/// The gap between the items on a row's right side.
const SIDE_GAP: f32 = 6.0;
/// The gap between the parts of a row (its mark, its text, its right side).
const ROW_GAP: f32 = 7.0;
/// The icon, the gap and the count of a row's subagent and background chips.
const CHIP_ICON: f32 = 13.0;
const CHIP_GAP: f32 = 4.0;
const CHIP_FONT: TextStyle = TextStyle::new(11.0, 500.0).lh(14.0);
/// The count of a row's linked sessions (web `session-fold`).
const LINKED_FONT: TextStyle = TextStyle::new(11.0, 450.0).mono().lh(14.0);
/// A row's state word (web `session-status`).
const STATUS_FONT: TextStyle = TextStyle::new(12.0, 500.0).lh(15.0);
/// The button at the end of a needs-you row (web `quick-pill`).
const QUICK_FONT: TextStyle = TextStyle::new(12.0, 500.0).lh(15.0);
const QUICK_PAD: f32 = 10.0;
/// The corners of a state mark (web `--r-mark`).
const MARK_RADIUS: f32 = 1.5;
const META_FONT: TextStyle = TextStyle::new(12.0, 420.0).lh(15.0);
/// The unsent draft's mark before the title (web `session-draft`).
const DRAFT_FONT: TextStyle = TextStyle::new(12.0, 500.0).lh(15.0);
/// The title's line, as tall as the button at the end of a needs-you row.
const LINE_H: f32 = 26.0;

/// The height of a row of 1 line (web `--row-line`, `web/style.css:8589`).
fn row_line_h(density: pp_state::Density) -> f32 {
    24.0 + 12.0
        * match density {
            pp_state::Density::Comfortable => 1.0,
            pp_state::Density::Compact => 0.7,
            pp_state::Density::Tight => 0.45,
        }
}

fn text_w(s: &str, style: TextStyle) -> f32 {
    rune::text::measure(s, &[], style, None).0
}

/// The width of a subagent or background chip that shows `count`.
fn chip_w(count: u32, k: &Kit) -> f32 {
    CHIP_ICON + CHIP_GAP + text_w(&count.to_string(), k.text(CHIP_FONT))
}

/// Which items of a row's right side show (CB-01). When the title would get narrower than
/// [`TITLE_MIN`], the subagent chip goes first, then the background chip, then the state word (the
/// row's description still says the state).
fn side_fits(
    room: f32,
    status_w: Option<f32>,
    bg_w: Option<f32>,
    fork_w: Option<f32>,
) -> [bool; 3] {
    let mut left = room - TITLE_MIN;
    let mut take = |w: Option<f32>| match w {
        Some(w) if w + SIDE_GAP <= left => {
            left -= w + SIDE_GAP;
            true
        }
        _ => false,
    };
    let status = take(status_w);
    let bg = take(bg_w);
    let fork = take(fork_w);
    [status, bg, fork]
}

/// The Priority group a row is drawn in, from its section tag (`None` outside Priority).
/// The key of a row's unread dot: `section_tag` is the row's group tag (`ready`, `needs-kid-7`).
pub(super) fn unread_dot_key(section_tag: &str, sess_id: ConversationId) -> String {
    format!("sess-unread-dot-{section_tag}-{sess_id}")
}

fn slot_of_tag(section_tag: &str) -> Option<Slot> {
    let head = section_tag.split('-').next().unwrap_or("");
    match head {
        "needs" => Some(Slot::Needs),
        "ready" => Some(Slot::Ready),
        "working" => Some(Slot::Working),
        "quiet" => Some(Slot::Quiet),
        _ => None,
    }
}

/// What a row's subagent chip says on hover (web `subagentsTip`, `web/sessions.js:898-904`).
fn subagents_tip(sess: &SessionListItem) -> String {
    let counts = sess.subagents.as_ref();
    let get = |kind: &str| counts.and_then(|c| c.get(kind)).copied().unwrap_or(0);
    let kinds = [
        ("working", get("working")),
        ("waiting", get("waiting")),
        ("failed", failing_count(sess)),
    ];
    let shown: Vec<String> = kinds
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(kind, n)| format!("{n} {kind}"))
        .collect();
    let total: u32 = kinds.iter().map(|(_, n)| n).sum();
    format!("{} subagent{}", shown.join(" · "), if total == 1 { "" } else { "s" })
}

/// The state mark at the start of a row (web `state-mark`, as the Pocket theme draws it): a 10 pt
/// shape in the state's own color. A session that is read has
/// nothing to tell: its column stays empty.
fn row_state_mark(mark: SessionMark, key: &str, t: &PocketTokens) -> El {
    el().size(MARK_W, 16.0)
        .center()
        .child(state_mark_shape(mark, key, crate::ui::sidebar_surface(t), t))
}

/// The shape alone, on `surface`. The chat's top bar draws the same one.
pub(crate) fn state_mark_shape(
    mark: SessionMark,
    key: &str,
    surface: Color,
    t: &PocketTokens,
) -> El {
    let square = |fill: Color| el().size(10.0, 10.0).radius(MARK_RADIUS).fill(fill);
    match mark {
        SessionMark::Waiting => row()
            .gap(2.0)
            .child(el().size(4.0, 10.0).fill(t.warn))
            .child(el().size(4.0, 10.0).fill(t.warn)),
        SessionMark::Limited => square(Color::TRANSPARENT)
            .border(1.5, t.warn)
            .center()
            .child(el().size(3.0, 3.0).radius(t.r_round).fill(t.warn)),
        // OWN-1c: the web's working square, 1 lit quadrant stepping clockwise, so a working row
        // never reads as "not read".
        SessionMark::Working => crate::ui::working_mark::working_mark(
            crate::ui::working_mark::WorkingKind::Quadrant,
            10.0,
            t.brand,
            key,
            t,
        ),
        // Not read yet: the cross is cut out of the square. Read: the cross alone.
        SessionMark::Failed => square(t.err).center().child(icons::svg(
            &icons::CLOSE,
            20.0,
            surface,
        )),
        SessionMark::FailedSeen => icons::svg(&icons::CLOSE, 20.0, t.err),
        SessionMark::Fresh => square(t.brand),
        SessionMark::Seen => el(),
    }
}

/// The open row's fill: the list's surface with some accent. An accent as dark as the surface
/// (a black palette with a grey accent) does not show, so the text's color takes its place.
pub(crate) fn open_row_fill(surface: Color, t: &PocketTokens) -> Color {
    let fill = crate::theme_kit::mix(surface, t.brand, 0.133);
    if t.is_light || crate::theme_kit::contrast_ratio(fill, surface) >= 1.12 {
        return fill;
    }
    crate::theme_kit::mix(surface, t.text, 0.22)
}

/// Quiet text on the open row, whose fill is lighter than the list (web `--mute` + 12%).
pub(crate) fn open_row_muted(t: &PocketTokens) -> Color {
    crate::theme_kit::mix(t.muted, t.body, 0.5)
}

/// The accent for small text on `fill`: with more of the text's colour where it needs that for 4.5:1.
pub(crate) fn accent_text(fill: Color, t: &PocketTokens) -> Color {
    let mixes = (0..=10).map(|i| crate::theme_kit::mix(t.brand, t.text, i as f32 * 0.1));
    mixes
        .into_iter()
        .find(|ink| crate::theme_kit::contrast_ratio(*ink, fill) >= 4.5)
        .unwrap_or(t.text)
}

/// An icon with its count on a row's right side (web `session-fork`, `session-background`).
fn count_chip(
    key: String,
    count_key: String,
    icon: &'static Icon,
    count: u32,
    color: Color,
    k: &Kit,
) -> El {
    row()
        .key(key)
        .gap(CHIP_GAP)
        .items_center()
        .child(icons::svg(icon, CHIP_ICON, color).a11y_hidden())
        .child(
            text(count.to_string())
                .key(count_key)
                .font(k.text(CHIP_FONT))
                .color(color),
        )
}

/// Opens the Family Board of `root_id` with `filter`.
fn open_family(st: &mut DesktopState, root_id: ConversationId, filter: &str) {
    st.open_workspace_board(WorkspaceBoard::Family {
        root_id,
        filter: filter.to_string(),
        page: 0,
    });
}

/// A row's linked-session button (web `familyButton`, `web/sessions.js:1046-1080`): it folds and
/// opens the family inline where the list does that (`inline`: Recent and Folders, web
/// `expandConfig`), and opens the Family Board elsewhere (Priority, Archived, Activity), on the
/// archived links when the family has only those.
#[allow(clippy::too_many_arguments)]
fn render_family_pill(
    sess_id: ConversationId,
    kids: usize,
    trouble: usize,
    failed: bool,
    inline: bool,
    is_expanded: bool,
    section_tag: &str,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let fg = if inline && is_expanded { t.text } else { t.muted };
    let mut fam_pill = row().px(2.0).gap(3.0).items_center();
    if trouble > 0 {
        fam_pill = fam_pill.child(
            el().key(format!("sess-fam-att-{section_tag}-{sess_id}"))
                .size(5.5, 5.5)
                .radius(t.r_round)
                .fill(if failed { t.err } else { t.warn }),
        );
    }
    fam_pill = fam_pill
        .child(icons::svg(&icons::LINKED, 11.0, fg).a11y_hidden())
        .child(
            text(kids.to_string())
                .key(format!("sess-fam-count-{section_tag}-{sess_id}"))
                .font(k.text(LINKED_FONT))
                .color(fg),
        );
    if inline {
        let chevron = if is_expanded {
            &icons::CHEVRON_DOWN
        } else {
            &icons::CHEVRON_RIGHT
        };
        fam_pill = fam_pill.child(icons::svg(chevron, 10.0, fg).a11y_hidden());
    }

    let hit = row()
        .key(format!("sess-fam-pill-{section_tag}-{sess_id}"))
        .min_w(MIN_HIT)
        .min_h(MIN_HIT)
        .center()
        .radius(t.r_row)
        .hover_fill(t.card_raised)
        .child(fam_pill);

    let board = move |st: &mut DesktopState| open_family(st, sess_id, "");
    if !inline {
        let need = if trouble > 0 {
            format!(", {trouble} need attention")
        } else {
            String::new()
        };
        // The web says "Browse N linked sessions"; the name starts with the count the pill shows
        // here, as the audit's label-in-name rule asks (WCAG 2.5.3), and the tooltip says it all.
        let (label, help) = if kids == 0 {
            (
                "0 linked sessions, browse archived links".to_string(),
                "Archived links only".to_string(),
            )
        } else {
            (
                format!(
                    "{kids} linked {}{need}, browse",
                    if kids == 1 { "session" } else { "sessions" }
                ),
                format!("{kids} linked{need}"),
            )
        };
        let filter = if kids == 0 { "archived" } else { "all" };
        let content = kit_focus_ring(hit.cursor(Cursor::Pointer).hit().help(&help), k);
        return headless::Button::new(content)
            .label(label)
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState| open_family(st, sess_id, filter))
            .build()
            .on_press_with(Mods::SHIFT, board)
            .on_press_with(Mods::ALT, board);
    }

    // AY-03 (web `session-fold`): a keyboard button whose name starts with the count it
    // shows; the pill keeps its size inside a 24 pt hit area.
    let mut fam_name = format!(
        "{kids} linked {}",
        if kids == 1 { "session" } else { "sessions" }
    );
    if trouble > 0 {
        fam_name.push_str(&format!(", {trouble} need attention"));
    }
    headless::Button::new(kit_focus_ring(
        hit.cursor(Cursor::Pointer)
            .hit()
            .help("Toggle linked sessions (Shift+Click for Family Board)"),
        k,
    ))
    .label(fam_name)
    .expanded(is_expanded)
    .press_on_return(true)
    .on_press(move |st: &mut DesktopState| {
        if !st.app.expanded_families.remove(&sess_id) {
            st.app.expanded_families.insert(sess_id);
        }
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
    })
    .build()
    .on_press_with(Mods::SHIFT, board)
    .on_press_with(Mods::ALT, board)
}

/// A family's lead in a Priority group that holds only some of its sessions (web `LeadRow`,
/// `web/sessions.js:1100-1133`): quieter than the rows under it, it opens the lead's session.
pub(super) fn render_lead_row(
    lead: &SessionListItem,
    priority: &Priority<'_>,
    family: &FamilyIndex,
    section_tag: &str,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let lead_id = lead.id;
    let fam_att = family.family_attention(lead_id);
    let title = lead.display_title().to_string();
    let open = row()
        .key(format!("sess-lead-main-{section_tag}-{lead_id}"))
        .grow(1.0)
        .min_w(0.0)
        .min_h(MIN_HIT)
        .gap(7.0)
        .items_center()
        .radius(t.r_row)
        .child(
            row_state_mark(
                priority.session_mark(lead),
                &format!("lead-working-{section_tag}-{lead_id}"),
                t,
            )
            .opacity(0.45)
                .a11y_hidden(),
        )
        .child(
            text(&title)
                .font(k.ty.ui)
                .color(t.muted)
                .truncate()
                .fluid(),
        );
    let open = row_action_button(open, title.clone(), &title, k, move |st: &mut DesktopState| {
        st.switch_to_session(lead_id);
    });
    let mut line = row()
        .key(format!("sess-lead-{section_tag}-{lead_id}"))
        .w_full()
        .px(8.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .child(open);
    if !family.children_of(lead_id).is_empty() {
        line = line.child(render_family_pill(
            lead_id,
            family.active_kids(lead_id),
            fam_att.waiting + fam_att.failed,
            fam_att.failed > 0,
            false,
            false,
            &format!("lead-{section_tag}"),
            t,
            k,
        ));
    }
    line
}

/// What a lead has past the few a Priority group shows (web `MoreRow`, `web/sessions.js:1139-1166`):
/// "+N more" opens the lead's family on the Family Board, with the group's filter.
pub(super) fn render_family_more_row(
    lead: &SessionListItem,
    count: usize,
    filter: pp_state::IndexFilter,
    section_tag: &str,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let lead_id = lead.id;
    // The name starts with the text the button shows (label-in-name, CO-01).
    let label = format!("+{count} more linked sessions of {}", lead.display_title());
    let visual = row()
        .key(format!("sess-fam-more-{section_tag}-{lead_id}"))
        .w_full()
        .min_h(MIN_HIT)
        .pl(25.0)
        .pr(10.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(crate::ui::row_hover(t))
        .child(
            text(format!("+{count} more"))
                .font(k.text(KEYCAP))
                .color(t.muted)
                .truncate()
                .fluid(),
        );
    let more = row_action_button(visual, label.clone(), &label, k, move |st: &mut DesktopState| {
        open_family(st, lead_id, filter.as_str());
    });
    row()
        .key(format!("sess-fam-more-wrap-{section_tag}-{lead_id}"))
        .w_full()
        .pl(14.0)
        .child(more)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_session_row_with_family(
    s: &DesktopState,
    sess: &SessionListItem,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &SessionListItem>,
    ref_now_ms: u64,
    section_tag: &str,
    needs_you: bool,
    show_unarchive: bool,
    allow_inline_expand: bool,
    is_child_row: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let priority = Priority::new(&s.app);
    render_session_row_with_priority(
        s,
        sess,
        &priority,
        family,
        by_id,
        ref_now_ms,
        section_tag,
        "",
        needs_you,
        show_unarchive,
        allow_inline_expand,
        is_child_row,
        t,
        k,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_session_row_with_priority(
    s: &DesktopState,
    sess: &SessionListItem,
    priority: &Priority<'_>,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &SessionListItem>,
    ref_now_ms: u64,
    section_tag: &str,
    crumb: &str,
    needs_you: bool,
    show_unarchive: bool,
    allow_inline_expand: bool,
    is_child_row: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let row_el = render_session_row(
        s,
        sess,
        priority,
        family,
        ref_now_ms,
        section_tag,
        crumb,
        needs_you,
        show_unarchive,
        is_child_row,
        allow_inline_expand,
        t,
        k,
    );

    if !allow_inline_expand {
        return row_el;
    }

    let sess_id = sess.id;
    let is_expanded = s.app.expanded_families.contains(&sess_id);
    let direct_children: Vec<&SessionListItem> = family
        .children_of(sess_id)
        .iter()
        .filter_map(|cid| by_id.get(cid).copied())
        .filter(|child| !child.is_archived())
        .collect();

    if direct_children.is_empty() {
        return row_el;
    }

    // AY-03: a row with linked children always sits in its wrapper, so the family pill keeps
    // keyboard focus when Return or Space folds or opens the family.
    let gap = if s.app.session_details { 2.0 } else { 0.0 };
    let mut wrapper = col()
        .key(format!("sess-fam-wrap-{section_tag}-{sess_id}"))
        .w_full()
        .gap(gap)
        .child(row_el);
    if !is_expanded {
        return wrapper;
    }

    let total_linked = family.active_kids(sess_id).max(direct_children.len());
    const MAX_INLINE_KIDS: usize = 10;
    let shown_kids = direct_children.len().min(MAX_INLINE_KIDS);

    let mut kids_col = col()
        .key(format!("sess-fam-kids-{section_tag}-{sess_id}"))
        .grow(1.0)
        .min_w(0.0)
        .pl(10.0)
        .gap(gap)
        .border_sides([0.0, 0.0, 0.0, 1.5], t.hair_strong);

    for child in direct_children.iter().take(shown_kids) {
        kids_col = kids_col.child(render_session_row(
            s,
            child,
            priority,
            family,
            ref_now_ms,
            &format!("{section_tag}-kid-{sess_id}"),
            "",
            false,
            false,
            true,
            false,
            t,
            k,
        ));
    }

    let footer_label = format!("All {total_linked} linked");
    let footer = row()
        .key(format!("sess-fam-all-{section_tag}-{sess_id}"))
        .w_full()
        .min_h(24.0)
        .px(8.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(crate::ui::row_hover(t))
        .child(text(&footer_label).font(k.ty.small_medium).color(t.link))
        .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link).a11y_hidden());
    kids_col = kids_col.child(row_action_button(
        footer,
        footer_label,
        "Open the Family Board",
        k,
        move |st: &mut DesktopState| {
            st.open_workspace_board(WorkspaceBoard::Family {
                root_id: sess_id,
                filter: String::new(),
                page: 0,
            });
        },
    ));

    wrapper = wrapper.child(row().w_full().pl(14.0).child(kids_col));
    wrapper
}

/// What a row in a needs-you list says is wrong or asked (web `why`, `web/sessions.js:1373-1386`).
fn need_reason(sess: &SessionListItem, need: Option<Need>) -> Option<String> {
    match need? {
        Need::Ask => {
            let ask = sess.approval.as_ref()?;
            let subject = [&ask.subject, &ask.reason]
                .into_iter()
                .find(|each| !each.trim().is_empty());
            Some(if is_pi_question(ask) {
                ask.reason.clone()
            } else {
                match subject {
                    Some(subject) => format!("{} · {subject}", ask.tool),
                    None => format!("Approval required: {}", ask.tool),
                }
            })
        }
        Need::Failed => Some(match sess.failure.as_deref().map(str::trim) {
            Some(failure) if !failure.is_empty() => format!("Run failed: {failure}"),
            _ => "Run failed".to_string(),
        }),
        Need::Agents => {
            let agents = sess.failed_agents.as_deref().unwrap_or(&[]);
            let failed = failing_count(sess).max(agents.len() as u32);
            Some(match agents.first() {
                Some(first) if failed == 1 && !first.name.trim().is_empty() => {
                    format!("Subagent {} failed", first.name)
                }
                _ if failed > 1 => format!("{failed} subagents failed"),
                _ => "Subagent failed".to_string(),
            })
        }
    }
}

/// Pi's own question has a generic title: its reason is the question.
fn is_pi_question(ask: &SessionApprovalBrief) -> bool {
    ask.form == Some(true)
        && ask.tool == "ask"
        && ask.subject == "Pi asks"
        && !ask.reason.trim().is_empty()
}

/// A small outlined button at the end of a needs-you row (web `quick-pill`).
fn quick_pill(key: String, label: &str, on: bool, t: &PocketTokens, k: &Kit) -> El {
    el().key(key)
        .min_h(26.0)
        .px(QUICK_PAD)
        .center()
        .radius(t.r_control)
        .fill(if on { t.card_raised } else { Color::TRANSPARENT })
        .border(1.0, if on { t.text } else { t.hair_strong })
        .hover_fill(t.card_raised)
        .child(text(label).font(k.text(QUICK_FONT)).color(t.text))
}

/// The call a needs-you row waits on, opened with Review (web `NeedAsk`). It can deny, not allow
/// (X-14): Open shows the whole call where it waits.
fn render_review(
    sess: &SessionListItem,
    ask: &SessionApprovalBrief,
    section_tag: &str,
    age: Option<String>,
    steers: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let sess_id = sess.id;
    let is_form = ask.form == Some(true);
    let mut panel = col()
        .key(format!("sess-approval-{section_tag}-{sess_id}-{}", ask.id))
        .w_full()
        .pl(23.0)
        .gap(8.0);

    if is_pi_question(ask) {
        panel = panel.child(
            text(&ask.reason)
                .font(k.text(TextStyle::new(13.0, 450.0).lh(18.0)))
                .color(t.text)
                .max_lines(4),
        );
    } else {
        panel = panel.child(
            row()
                .w_full()
                .px(8.0)
                .py(4.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(text(&ask.tool).font(k.text(KEYCAP)).color(t.warn))
                .child(
                    text(&ask.subject)
                        .font(k.text(KEYCAP))
                        .color(t.text)
                        .max_lines(2)
                        .fluid(),
                ),
        );
        if !ask.reason.trim().is_empty() {
            panel = panel.child(
                text(&ask.reason)
                    .font(k.text(META_FONT))
                    .color(t.muted)
                    .max_lines(3),
            );
        }
    }

    let place = [Some(sess.folder_basename().to_string()), age]
        .into_iter()
        .flatten()
        .filter(|each| !each.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let mut foot = row().w_full().gap(6.0).items_center().child(
        text(place)
            .font(k.text(META_FONT))
            .color(t.muted)
            .grow(1.0)
            .truncate()
            .fluid(),
    );

    if steers {
        let (label, help) = if is_form {
            ("Decline", "Decline it from here; answer it where it waits")
        } else {
            ("Deny", "Deny from the list; open the session to review and allow")
        };
        let approval_id = ask.id.clone();
        foot = foot.child(row_action_button(
            quick_pill(
                format!("sess-decline-{section_tag}-{sess_id}-{}", ask.id),
                label,
                false,
                t,
                k,
            ),
            label,
            help,
            k,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::RespondApproval {
                    approval_id: approval_id.clone(),
                    allow: false,
                });
            },
        ));
    }

    let open = el()
        .key(format!("sess-approval-open-{section_tag}-{sess_id}-{}", ask.id))
        .min_h(26.0)
        .px(12.0)
        .center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(text("Open").font(k.text(QUICK_FONT)).color(t.brand_fill_ink));
    panel.child(foot.child(row_action_button(
        open,
        "Open",
        if is_form {
            "Open session to answer the question"
        } else {
            "Open session to see the full command"
        },
        k,
        move |st: &mut DesktopState| {
            st.select_session(sess_id);
        },
    )))
}

/// One session as a row (web `SessionRow`): 1 line with its state mark, its title, and 1 quiet
/// item at the right: a word when the person must act or something failed or ended, else its time.
/// The rest is in the row's tooltip and in the session's menu. With **Session details** on
/// (Appearance), the folder and the tags show under the title.
///
/// `crumb`: the path from the lead to a deeper linked session, for the tooltip. `needs_you`: the row is in a needs-you list, so it has Review, Open or Dismiss.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_session_row(
    s: &DesktopState,
    sess: &SessionListItem,
    priority: &Priority<'_>,
    family: &FamilyIndex,
    ref_now_ms: u64,
    section_tag: &str,
    crumb: &str,
    needs_you: bool,
    show_unarchive: bool,
    is_child_row: bool,
    inline_fold: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let sess_id = sess.id;
    let is_active = s.app.active_session == Some(sess_id);
    let is_multi_mode = !s.app.multi_selected.is_empty();
    let is_selected = s.app.multi_selected.contains(&sess_id);

    let is_unread = priority.unread(sess);
    let need = if needs_you { priority.need_of(sess) } else { None };
    let steers = can_steer(s);
    let released = is_released(s, sess);
    let details = s.app.session_details;
    let draft = draft_label(s, sess, released);

    let mark = priority.session_mark(sess);
    // OWN-1b (web `sessionStatus`, `rowStatus`, `web/sessions.js:1346-1390`): the state in words,
    // and what it says to assistive technology.
    let slot = slot_of_tag(section_tag);
    let marked = priority.marked(sess);
    let limit = slot == Some(Slot::Working) && sess.limited.is_some();
    let status: Option<RowStatus> = if limit {
        None
    } else {
        priority.row_status(sess, slot, released)
    };
    let state_label = status.map_or_else(|| priority.mark_label(sess), |st| st.label());
    // The mark or the command count says Working (web `.session-status.indicated`); the row's
    // description keeps the word. While rows are selected, the checkbox has the mark's place.
    let status_word = status.filter(|st| !st.indicated || is_multi_mode);
    let live = live_subagents(sess);
    let failed_agents = failing_count(sess);
    let agents_said = failed_agents > 0
        && !(sess.is_failed() && (priority.finished_unseen(sess) || marked))
        && !limit;
    let fork = !sess.waiting && (live > 0 || (failed_agents > 0 && !agents_said));
    let fork_count = if live > 0 { live } else { failed_agents };
    let background = sess.background.unwrap_or(0);

    // OWN-1a: the count is the family's sessions that are not archived (web `descendantCount`,
    // `web/session-tree.js:79`), as the topbar's "N linked"; archived links alone show 0.
    let linked_count = family.active_kids(sess_id);
    let has_pill = !is_child_row && !family.children_of(sess_id).is_empty();
    let fam_att = family.family_attention(sess_id);
    let trouble = fam_att.waiting + fam_att.failed;
    let inline = inline_fold && linked_count > 0;

    let surface = crate::ui::sidebar_surface(t);
    let (base_fill, hover_fill) = if is_selected {
        (t.brand_soft, t.brand.alpha(0.20))
    } else if is_active {
        let active = open_row_fill(surface, t);
        (active, active)
    } else {
        (Color::TRANSPARENT, crate::ui::row_hover(t))
    };

    let quiet_ink = if is_active { open_row_muted(t) } else { t.muted };
    let draft_ink = if is_active {
        accent_text(open_row_fill(surface, t), t)
    } else {
        t.brand
    };
    let shows_dot = (priority.chat_unread(sess) || marked)
        && !is_active
        && !needs_you
        && !status.is_some_and(|st| st.shows_unread);
    let age =
        (sess.updated_at > 0 && ref_now_ms > 0).then(|| relative_age(sess.updated_at, ref_now_ms));
    let list_w = s.sidebar_pane.width() - 16.0;
    // Web `showAge` (`web/sessions.js:1389-1391`), and no time beside a state, in words or by its
    // mark, on a list of 335 pt or less (`web/style.css:9168-9172`).
    let stated = if details { status_word } else { status };
    let show_age = !limit
        && !has_pill
        && (stated.is_none()
            || (!fork
                && background == 0
                && list_w > 335.0
                && age.as_ref().is_none_or(|a| a.chars().count() <= 3)));
    let alt_num = s
        .alt_held
        .then(|| {
            s.app
                .ordered_sessions_for_shortcuts()
                .iter()
                .take(9)
                .position(|each| each.id == sess_id)
        })
        .flatten()
        .map(|pos| pos + 1);

    // What a needs-you row can do at its end, and what it says in the tooltip.
    let reason = need_reason(sess, need);
    let quick = match need {
        Some(Need::Ask) if sess.approval.is_some() => {
            Some(if steers { "Review" } else { "View" })
        }
        Some(Need::Ask) if sess.card.is_some() => Some("Open"),
        Some(Need::Failed) => Some("Dismiss"),
        Some(Need::Agents) if steers && sess.has_failed_agents() => Some("Dismiss"),
        _ => None,
    };

    // CB-01: what the right side holds, worked out from the sidebar's width, so the title keeps
    // [`TITLE_MIN`] at the narrowest sidebar.
    let pill_w = if has_pill {
        let count_w = text_w(&linked_count.to_string(), k.text(LINKED_FONT));
        (4.0 + 11.0 + 3.0 + count_w
            + if trouble > 0 { 8.5 } else { 0.0 }
            + if inline { 13.0 } else { 0.0 })
        .max(MIN_HIT)
            + ROW_GAP
    } else {
        0.0
    };
    let quick_w = quick.map_or(0.0, |label| {
        text_w(label, k.text(QUICK_FONT)) + 2.0 * QUICK_PAD + 2.0 + ROW_GAP
    });
    let time_w = if alt_num.is_some() {
        16.0 + SIDE_GAP
    } else if let Some(age) = age.as_deref().filter(|_| show_age) {
        text_w(age, META_FONT) + SIDE_GAP
    } else {
        0.0
    };
    let indent = if section_tag.contains("-kid-") { 25.5 } else { 0.0 };
    let title_room = list_w
        - indent
        - 20.0
        - MARK_W
        - 2.0 * ROW_GAP
        - pill_w
        - quick_w
        - time_w
        - if shows_dot { 7.0 + SIDE_GAP } else { 0.0 };
    let draft_w = |mark: &str| text_w(mark, DRAFT_FONT) + ROW_GAP;
    // "Draft · 12 words" says it in 1 word where the title would get too narrow.
    let line_draft = draft.as_deref().filter(|_| !details).map(|mark| {
        if title_room - draft_w(mark) < TITLE_MIN {
            "Draft"
        } else {
            mark
        }
    });
    let line_room = title_room - line_draft.map_or(0.0, draft_w);
    let [status_on, bg_on, fork_on] = side_fits(
        line_room,
        status_word.map(|st| text_w(st.text, k.text(STATUS_FONT))),
        (background > 0).then(|| chip_w(background, k)),
        fork.then(|| chip_w(fork_count, k)),
    );

    let emphasized = is_unread
        || matches!(
            mark,
            SessionMark::Waiting | SessionMark::Failed | SessionMark::FailedSeen
        );
    let title_weight = if is_active {
        650.0
    } else if emphasized {
        600.0
    } else {
        500.0
    };
    // No key on this line: a keyed one is a group, and would keep the title out of the row's
    // accessible name.
    let mut title_line = row().w_full().gap(ROW_GAP).items_center();
    if let Some(draft) = line_draft {
        // Out of the row's name, as on the web; the description says it.
        title_line = title_line.child(
            text(draft)
                .key(format!("sess-draft-{section_tag}-{sess_id}"))
                .font(DRAFT_FONT)
                .color(draft_ink)
                .a11y_hidden(),
        );
    }
    let mut text_col = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(
            title_line.child(
                super::search::render_highlighted_title(
                    sess.display_title(),
                    &s.app.sidebar_search,
                    TextStyle::new(13.5, title_weight).lh(17.0),
                    if is_active || emphasized { t.text } else { t.body },
                    t,
                )
                .key(format!("sess-title-{section_tag}-{sess_id}")),
            ),
        );

    // With the details on, the quiet line under the title: the unsent draft's mark and the folder's
    // name. A folder's group and a needs-you group leave the folder out, as the web does.
    let folder = sess.folder_basename();
    let show_folder = details && section_tag != "folder" && slot != Some(Slot::Needs);
    if show_folder || (details && draft.is_some()) {
        let mut sub_row = row().w_full().gap(5.0).items_center();
        if let Some(draft) = draft.as_deref() {
            sub_row = sub_row.child(
                text(draft)
                    .key(format!("sess-draft-{section_tag}-{sess_id}"))
                    .font(TextStyle {
                        weight: 600.0,
                        ..META_FONT
                    })
                    .color(draft_ink)
                    .help("Unsent draft"),
            );
            if show_folder {
                sub_row = sub_row.child(text("·").font(META_FONT).color(quiet_ink).a11y_hidden());
            }
        }
        if show_folder {
            sub_row = sub_row.child(
                text(if folder.is_empty() {
                    format!("#{sess_id}")
                } else {
                    folder.to_string()
                })
                .key(format!("sess-folder-{section_tag}-{sess_id}"))
                .font(META_FONT)
                .color(quiet_ink)
                .truncate()
                .fluid(),
            );
        }
        text_col = text_col.child(sub_row);
    }

    let tags = s
        .app
        .session_tags
        .get(&sess_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let tags_row = if !details || tags.is_empty() {
        None
    } else {
        let mut chip_row = row()
            .key(format!("sess-tags-{section_tag}-{sess_id}"))
            .w_full()
            .pl(MARK_W + ROW_GAP)
            .gap(4.0)
            .flex_wrap()
            .items_center();

        for (t_idx, tag) in tags.iter().enumerate() {
            let tag_clone = tag.clone();
            let active_tag = s
                .app
                .tag_filter
                .iter()
                .any(|f| f.eq_ignore_ascii_case(tag));
            // AY-03: the chip keeps its web size; the button around it is the 24 pt hit area.
            let chip = el()
                .fluid()
                .px(5.0)
                .py(0.5)
                .radius(t.r_pill)
                .fill(if active_tag { t.brand_soft } else { t.well })
                .border(
                    1.0,
                    if active_tag {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair
                    },
                )
                .group_fill(t.card_raised)
                .child(
                    text(tag)
                        .font(k.text(BADGE))
                        .color(if active_tag { t.brand } else { t.muted })
                        .truncate()
                        .fluid(),
                );
            let hit = row()
                .key(format!("sess-tag-{section_tag}-{sess_id}-{t_idx}"))
                .max_w(140.0)
                .shrink()
                .min_w(MIN_HIT)
                .min_h(MIN_HIT)
                .center()
                .radius(t.r_pill)
                .hover_group()
                .child(chip);
            chip_row = chip_row.child(row_action_button(
                hit,
                tag.clone(),
                "Click to filter by tag",
                k,
                move |st: &mut DesktopState| {
                    add_tag_to_filter(st, &tag_clone);
                },
            ));
        }

        Some(chip_row)
    };

    // The right side (web `session-side`). The row's buttons take its place on hover.
    let mut side = row()
        .gap(SIDE_GAP)
        .items_center()
        .group_opacity(1.0, 0.0);
    if fork && fork_on {
        side = side.child(
            count_chip(
                format!("sess-fork-{section_tag}-{sess_id}"),
                format!("sess-fork-count-{section_tag}-{sess_id}"),
                &icons::FORK,
                fork_count,
                if live > 0 { t.brand } else { t.err },
                k,
            )
            .help(subagents_tip(sess)),
        );
    }
    if background > 0 && bg_on {
        side = side.child(
            count_chip(
                format!("sess-bg-{section_tag}-{sess_id}"),
                format!("sess-bg-count-{section_tag}-{sess_id}"),
                &icons::TERMINAL,
                background,
                t.body,
                k,
            )
            .help(if background == 1 {
                "1 command runs in the background".to_string()
            } else {
                format!("{background} commands run in the background")
            }),
        );
    }
    // Web `unread-dot` (`web/sessions.js:1484-1494`): a new chat or Mark unread, where the state
    // word does not say it already; a run that ended unseen says "Run ended" instead.
    if shows_dot {
        side = side.child(
            el().key(unread_dot_key(section_tag, sess_id))
                .size(7.0, 7.0)
                .radius(t.r_round)
                .fill(t.brand)
                .outline(2.0, 0.0, t.brand_soft),
        );
    }
    if let Some(st) = status_word.filter(|_| status_on) {
        let color = if st.alert {
            t.err
        } else if mark == SessionMark::Waiting {
            t.warn
        } else if st.shows_unread || mark == SessionMark::Fresh {
            t.text
        } else {
            quiet_ink
        };
        side = side.child(
            text(st.text)
                .key(format!("sess-status-{section_tag}-{sess_id}"))
                .font(k.text(STATUS_FONT))
                .color(color),
        );
    }
    if let Some(num) = alt_num {
        side = side.child(
            el().key(format!("sess-alt-num-{section_tag}-{sess_id}"))
                .min_w(16.0)
                .min_h(16.0)
                .px(4.0)
                .center()
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair_strong)
                .child(
                    text(num.to_string())
                        .font(k.text(BADGE.mono()))
                        .color(t.text),
                ),
        );
    } else if let Some(age) = age.as_deref().filter(|_| show_age) {
        side = side.child(
            text(age)
                .key(format!("sess-age-{section_tag}-{sess_id}"))
                .font(META_FONT)
                .color(quiet_ink),
        );
    }

    // The row's buttons lie over its right side and show on hover and while one has focus (AY-03,
    // SM-02), so a row at rest gives them no room.
    let action_fill = if is_active { base_fill } else { hover_fill };
    let action = |key: String, w: Option<f32>| {
        let shape = el().key(key.clone());
        match w {
            Some(w) => shape.size(w, MIN_HIT),
            None => shape.min_h(MIN_HIT).px(7.0),
        }
        .center()
        .radius(t.r_row)
        .fill(action_fill)
        .hover_fill(t.card_raised)
        .group_opacity(0.0, 1.0)
        .group_focus_within(key)
    };
    let mut actions = row().gap(2.0).items_center();
    if !needs_you {
        for ext in crate::ext_ui::slots::session_row_actions(s, sess, slot) {
            let kind = ext.kind;
            actions = actions.child(row_action_button(
                action(
                    format!("sess-ext-act-{}-{section_tag}-{sess_id}", ext.key),
                    Some(MIN_HIT),
                )
                .child(icons::svg(ext.icon, 13.0, t.muted).a11y_hidden()),
                ext.title,
                ext.title,
                k,
                move |st: &mut DesktopState| {
                    crate::ext_ui::slots::run_session_ext_action(st, kind, vec![sess_id]);
                },
            ));
        }
    }
    if show_unarchive {
        actions = actions.child(row_action_button(
            action(format!("sess-unarchive-{section_tag}-{sess_id}"), None)
                .child(text("Unarchive").font(k.ty.small_medium).color(t.text)),
            "Unarchive",
            "Restore session from archive",
            k,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::UpdateSession {
                    id: sess_id,
                    title: None,
                    archived: Some(false),
                });
            },
        ));
    } else {
        // Scale `icons::MORE` stroke above Rune's 1px hairline threshold so its three `h.01` dots
        // rasterize with round caps at 1x DPI instead of sub-pixel hairline alpha.
        actions = actions.child(row_action_button(
            action(format!("sess-more-{section_tag}-{sess_id}"), Some(MIN_HIT)).child(
                icons::svg(&icons::MORE, 14.0, t.muted)
                    .icon_stroke_scale(1.75)
                    .a11y_hidden(),
            ),
            "Session actions",
            "Session actions",
            k,
            move |st: &mut DesktopState| {
                st.open_overlay(Overlay::SessionActions {
                    session_id: sess_id,
                });
            },
        ));
    }

    // The row is named from its visible content (title first) rather than an explicit label that
    // would hide the title from AccessKit's label-in-name check (SK-01). Its description says what
    // the row leaves out or shows without words: the folder, the state, and the pin.
    let home = s.app.server_meta.home.as_deref();
    let mut path = pp_state::paths::short_path(&sess.cwd, home);
    if path.is_empty() {
        path = format!("#{sess_id}");
    }
    let is_pinned = s.app.pinned_sessions.contains(&sess_id);
    // What a row of 1 line leaves out.
    let tag_note = if details || tags.is_empty() {
        String::new()
    } else {
        format!("Tags: {}", tags.join(", "))
    };
    let description = [
        if show_folder && (is_pinned || !state_label.is_empty()) {
            ""
        } else {
            path.as_str()
        },
        state_label,
        if is_pinned { "pinned" } else { "" },
        if draft.is_some() && !details { "unsent draft" } else { "" },
        if details { "" } else { crumb },
        tag_note.as_str(),
    ]
    .into_iter()
    .filter(|each| !each.is_empty())
    .collect::<Vec<_>>()
    .join(", ");
    // The tooltip has what the row leaves out (web `tip`, `web/sessions.js:1392-1394`).
    let branch = sess
        .worktree
        .as_ref()
        .filter(|wt| !released && !wt.branch.is_empty())
        .map(|wt| format!("{path} ⎇ {}", wt.branch));
    let step = sess
        .step
        .as_ref()
        .filter(|_| mark == SessionMark::Working)
        .map(|step| step.text.trim());
    let tip = [
        Some(sess.display_title()),
        reason.as_deref().or(status.map(|st| st.text)),
        step,
        Some(branch.as_deref().unwrap_or(&path)),
        sess.model.as_deref(),
        is_pinned.then_some("Pinned"),
        (!details).then_some(crumb),
        Some(&tag_note),
    ]
    .into_iter()
    .flatten()
    .filter(|each| !each.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");

    // With the details on, a folder's group keeps the room of 2 lines.
    let two_lines = show_folder || (details && section_tag == "folder");
    let main_h = if two_lines { 35.0 } else { LINE_H };
    let main_base = row()
        .key(format!("sess-main-{section_tag}-{sess_id}"))
        .w_full()
        .min_h(main_h)
        .pr(2.0)
        .gap(ROW_GAP)
        .items_center()
        .radius(t.r_row)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .description(description)
        .help(tip);
    let mut main_row = kit_focus_ring(
        main_base
            .on_press(move |st: &mut DesktopState| {
                handle_row_plain_press(st, sess_id);
            })
            .on_press_with(Mods::SHIFT, move |_st: &mut DesktopState, tx: &mut Tx| {
                tx.read_elements(move |st: &mut DesktopState, elements: &[ElementInfo], _tx| {
                    select_range_to(st, sess_id, elements);
                });
            })
            .on_drag(move |st: &mut DesktopState, d: &mut Drag, tx: &mut Tx| {
                handle_row_drag(st, sess_id, d, tx);
            })
            .on_secondary_press(move |st: &mut DesktopState, _pt, _tx| {
                st.open_overlay(Overlay::SessionActions {
                    session_id: sess_id,
                });
            })
            .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                // AY-03: a key of a focused control inside the row (checkbox, family pill,
                // More) is that control's own; the row acts only on its own keys.
                if ev.mods.alt || !tx.key_on_focused() {
                    return false;
                }
                let is_activate = matches!(&ev.key, Key::Enter)
                    || matches!(&ev.key, Key::Text(ch) if ch == " ");
                if !is_activate {
                    return false;
                }
                if ev.mods.shift {
                    tx.read_elements(move |st: &mut DesktopState, elements: &[ElementInfo], _tx| {
                        select_range_to(st, sess_id, elements);
                    });
                    return true;
                }
                if crate::keys::mod_held(ev.mods, tx.key_platform()) {
                    toggle_row_selection(st, sess_id);
                    return true;
                }
                if tx.key_platform() == KeyPlatform::Mac && ev.mods.ctrl {
                    return false;
                }
                handle_row_plain_press(st, sess_id);
                true
            }),
        k,
    );

    if is_multi_mode {
        // AY-03: a named checkbox with its checked state; the 15 pt box sits in a 24 pt hit
        // area, and Space and Return toggle it. It takes the mark's column, so no title moves.
        let check_box = el()
            .size(15.0, 15.0)
            .center()
            .radius(t.r_row)
            .fill(if is_selected { t.brand_fill } else { t.well })
            .border(1.0, if is_selected { t.brand_fill } else { t.hair_strong })
            .child(if is_selected {
                icons::svg(&icons::CHECK, 10.0, t.brand_fill_ink).a11y_hidden()
            } else {
                el()
            });
        let hit = row()
            .key(format!("sess-chk-{section_tag}-{sess_id}"))
            .size(MIN_HIT, MIN_HIT)
            .items_center()
            .radius(t.r_row)
            .cursor(Cursor::Pointer)
            .hit()
            .child(check_box);
        let checkbox = headless::Checkbox::new(is_selected, kit_focus_ring(hit, k))
            .label(format!("Select {}", sess.display_title()))
            .on_toggle(move |st: &mut DesktopState| {
                toggle_row_selection(st, sess_id);
            })
            .build()
            .press_on_return()
            .on_press_with(Mods::SHIFT, move |_st: &mut DesktopState, tx: &mut Tx| {
                tx.read_elements(move |st: &mut DesktopState, elements: &[ElementInfo], _tx| {
                    select_range_to(st, sess_id, elements);
                });
            });
        main_row = main_row
            .child(checkbox.pin(Some(0.0), Some((main_h - MIN_HIT) / 2.0), None, None))
            .child(el().size(MARK_W, 16.0));
    } else {
        let state_mark =
            row_state_mark(mark, &format!("row-working-{section_tag}-{sess_id}"), t);
        main_row = main_row.child(if is_active {
            state_mark.key(format!("sess-active-mark-{section_tag}-{sess_id}"))
        } else {
            state_mark
        });
    }

    main_row = main_row
        .child(text_col)
        .child(side);
    if has_pill {
        main_row = main_row.child(render_family_pill(
            sess_id,
            linked_count,
            trouble,
            fam_att.failed > 0,
            inline,
            s.app.expanded_families.contains(&sess_id),
            section_tag,
            t,
            k,
        ));
    }

    let reviewed = sess
        .approval
        .as_ref()
        .filter(|ask| need == Some(Need::Ask) && s.reviewing.as_deref() == Some(ask.id.as_str()));
    if let Some(label) = quick {
        let help = reason.clone().unwrap_or_default();
        let (key, name) = match label {
            "Dismiss" => ("sess-dismiss", format!("Dismiss: {help}")),
            "Open" => ("sess-card-open", "Open the card Pi waits on".to_string()),
            _ => ("sess-review", format!("{label}: {}", sess.display_title())),
        };
        let pill = quick_pill(
            format!("{key}-{section_tag}-{sess_id}"),
            label,
            reviewed.is_some(),
            t,
            k,
        );
        let ask_id = sess.approval.as_ref().map(|ask| ask.id.clone());
        let opens = ask_id.is_some();
        let mut button = headless::Button::new(kit_focus_ring(
            pill.cursor(Cursor::Pointer).hit().help(name.clone()),
            k,
        ))
        .label(name)
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState| match label {
            "Dismiss" => st.dismiss_session_failure(sess_id),
            "Open" => st.select_session(sess_id),
            _ => st.reviewing = ask_id.clone().filter(|id| st.reviewing.as_ref() != Some(id)),
        });
        if opens {
            button = button.expanded(reviewed.is_some());
        }
        main_row = main_row.child(button.build());
    }

    // AY-03: the 24 pt hit areas of the tag chips take the 5 pt gap above them and the bottom
    // padding below them, so a row with tags keeps its height (5 + 13 + 6.5 = 24 + 0.5).
    let pad = if two_lines {
        6.5
    } else if details {
        5.0
    } else {
        (row_line_h(s.app.density) - LINE_H) / 2.0
    };
    let pad_bottom = match (reviewed.is_some(), tags_row.is_some()) {
        (true, _) => 8.0,
        (false, true) => 0.5,
        (false, false) => pad,
    };
    // The buttons come after the row and before its tags in the Tab order.
    let head = col()
        .w_full()
        .child(main_row)
        .child(actions.pin(
            None,
            Some((main_h - MIN_HIT) / 2.0),
            Some(2.0 + pill_w + quick_w),
            None,
        ))
        .children(tags_row);
    let mut card = col()
        .key(format!("sess-row-{section_tag}-{sess_id}"))
        .w_full()
        .px(8.0)
        .pt(pad)
        .pb(pad_bottom)
        .gap(5.0)
        .radius(t.r_row)
        .fill(if reviewed.is_some() { t.card } else { base_fill })
        .motion(crate::ui::motion::control())
        .border(
            1.0,
            if is_selected {
                t.brand.alpha(0.45)
            } else if reviewed.is_some() {
                t.warn.alpha(0.38)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(hover_fill)
        .hover_group()
        .child(head);
    if let Some(ask) = reviewed {
        card = card
            .on_key(|st: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
                ev.key == Key::Escape && st.reviewing.take().is_some()
            })
            .child(render_review(sess, ask, section_tag, age, steers, t, k));
    }

    card
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        FailedSubagentBrief, SessionApprovalBrief, SessionListItem, SessionWorktree,
        WorktreeReleased,
    };
    use pp_state::{AppAction, Priority, SidebarTab};
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, PhysicalInput, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn descendant_texts(rt: &Runtime<DesktopState>, ancestor_key: &str) -> Vec<String> {
        let all = rt.elements();
        let anc_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(ancestor_key))
            .unwrap_or_else(|| panic!("no ancestor element with key `{ancestor_key}`"));

        let mut out = Vec::new();
        for e in &all {
            if e.exiting {
                continue;
            }
            let Some(txt) = e.text.as_ref() else {
                continue;
            };
            let mut cur = e.parent;
            while let Some(i) = cur {
                if i == anc_idx {
                    out.push(txt.clone());
                    break;
                }
                cur = all[i].parent;
            }
        }
        out
    }

    fn descendant_text_rect(
        rt: &Runtime<DesktopState>,
        ancestor_key: &str,
        needle: &str,
    ) -> [f32; 4] {
        let all = rt.elements();
        let anc_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(ancestor_key))
            .unwrap_or_else(|| panic!("no ancestor element with key `{ancestor_key}`"));

        for e in &all {
            if e.exiting || e.text.as_deref() != Some(needle) {
                continue;
            }
            let mut cur = e.parent;
            while let Some(i) = cur {
                if i == anc_idx {
                    return e.rect;
                }
                cur = all[i].parent;
            }
        }
        panic!("no descendant text `{needle}` under `{ancestor_key}`");
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn drain_commands(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        cmds
    }

    /// P-007: Dismissing a failed top-level session marks it seen (sends `MarkSeen`) and clears
    /// any Mark unread flag — never `POST /api/c/:id/dismiss` with `at: 0`. Failed subagents are
    /// dismissed with each subagent's own `conversation_id` and `at` (and only when steering).
    #[test]
    fn b326a_p007_dismiss_failed_top_level_session_uses_failures_path_not_subagent_at_zero() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![
            // Top-level failed session (no failed subagents).
            SessionListItem {
                id: 501,
                title: Some("Deploy pipeline".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 5_000,
                updated_at: now - 1_000,
                ended_at: Some(now - 1_000),
                failed: Some(true),
                failure: Some("exit code 1".into()),
                ..SessionListItem::default()
            },
            // Top-level session with a failed subagent (must dismiss subagent 901 with at 555_000).
            SessionListItem {
                id: 502,
                title: Some("Lead with failed subagent".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 6_000,
                updated_at: now - 2_000,
                ended_at: Some(now - 2_000),
                failed_agents: Some(vec![FailedSubagentBrief {
                    name: "helper".into(),
                    conversation_id: 901,
                    at: 555_000,
                }]),
                ..SessionListItem::default()
            },
        ];
        st.app.seen_at.clear();
        st.app.seen_clock.set_unread(501, true);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = run(st, (1280.0, 800.0));
        let _ = drain_commands(&mut rx);

        // Dismiss button is a proper accessible button with focus ring and Return/Space support.
        let dismiss_el = find_el(&rt, "sess-dismiss-needs-501");
        assert_eq!(dismiss_el.role, "button", "Dismiss must have role button");
        assert!(dismiss_el.focusable, "Dismiss must be Tab-focusable");
        assert!(
            dismiss_el
                .accessible_name
                .as_deref()
                .or(dismiss_el.label.as_deref())
                .is_some_and(|n| !n.is_empty()),
            "Dismiss must have an accessible name"
        );
        let dismiss_a11y: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("sess-dismiss-needs-501"))
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            dismiss_a11y.is_empty(),
            "Dismiss button must have zero a11y issues: {dismiss_a11y:?}"
        );

        let mut clock = 2.5;
        let mut focused_dismiss = false;
        for _ in 0..80 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("sess-dismiss-needs-501") {
                focused_dismiss = true;
                break;
            }
        }
        assert!(focused_dismiss, "Tab must reach sess-dismiss-needs-501");
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "Tab-focused Dismiss must paint the kit focus ring"
        );

        // Activate via Return on the top-level failed session.
        key_press(&mut rt, Key::Enter, &mut clock);
        let cmds = drain_commands(&mut rx);

        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::DismissSubagent { .. })),
            "P-007: dismissing a failed top-level session must NOT send DismissSubagent: {cmds:?}"
        );
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::MarkSeen { items }
                    if items.iter().any(|&(id, ts)| id == 501 && ts >= now - 1_000)
            )),
            "P-007: dismissing a failed top-level session must send MarkSeen for 501: {cmds:?}"
        );
        assert!(
            !rt.state.app.seen_clock.is_unread(501),
            "P-007: dismissing a marked failed session must clear its Mark unread flag"
        );
        let s501 = rt.state.app.session_by_id(501).expect("session 501");
        assert!(
            Priority::new(&rt.state.app).need_of(s501).is_none(),
            "P-007: dismissed top-level failed session must leave Needs you"
        );
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Dismissed")),
            "P-007: dismissing a failure must show a confirmation notice"
        );

        // Now dismiss session 502 (failed subagent 901 with at = 555_000).
        rt.click("sess-dismiss-needs-502");
        clock += 0.25;
        rt.frame(clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::DismissSubagent {
                    conv_id: 901,
                    at: 555_000,
                }
            )),
            "P-007: dismissing failed subagents must use each subagent's conversation_id and at: {cmds:?}"
        );
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                BackendCommand::DismissSubagent {
                    conv_id: 502,
                    ..
                }
            )),
            "P-007: must never send DismissSubagent for parent session 502: {cmds:?}"
        );

        // Viewer cannot dismiss failed subagents (button hidden for Need::Agents).
        rt.state.app.user.role = "viewer".into();
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        clock += 0.25;
        rt.frame(clock);
        assert!(
            !has_key(&rt, "sess-dismiss-needs-502"),
            "P-007: viewer must not see Dismiss on a failed-subagents-only row"
        );
    }

    /// P-006: Released worktree sessions show "Released" status text and hide stale worktree branch.
    #[test]
    fn b326a_p006_released_worktree_row_shows_released_status_and_no_branch() {
        for sb_w in [220.0, 320.0] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("home");
            st.app.sidebar_folded = false;
            st.app.sidebar_tab = SidebarTab::Priority;
            st.quiet_expanded = true;
            st.sidebar_pane.set_width(sb_w);

            let now = 1_700_000_000_000u64;
            st.app.sessions = vec![
                SessionListItem {
                    id: 601,
                    title: Some("Accepted worktree task".into()),
                    cwd: "/work/shop-web".into(),
                    created_at: now - 5_000,
                    updated_at: now - 1_000,
                    ended_at: Some(now - 1_000),
                    worktree: Some(SessionWorktree {
                        path: None,
                        branch: "pocket/w-601".into(),
                        source: "/work/shop-web".into(),
                    }),
                    worktree_released: Some(WorktreeReleased {
                        branch: "pocket/w-601".into(),
                        source: Some("/work/shop-web".into()),
                        at: now,
                        state: "released".into(),
                    }),
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 602,
                    title: Some("Active worktree task".into()),
                    cwd: "/work/shop-web".into(),
                    created_at: now - 5_000,
                    updated_at: now - 2_000,
                    ended_at: Some(now - 2_000),
                    worktree: Some(SessionWorktree {
                        path: None,
                        branch: "pocket/w-602".into(),
                        source: "/work/shop-web".into(),
                    }),
                    ..SessionListItem::default()
                },
            ];
            st.app.seen_at.insert(601, now);
            st.app.seen_at.insert(602, now);
            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

            let rt = run(st, (1280.0, 800.0));
            let released_rect = rect_of(&rt, "sess-status-quiet-601");
            assert!(
                released_rect[2] > 20.0 && released_rect[3] > 8.0,
                "P-006 sb={sb_w}: Released word must have non-zero rect: {released_rect:?}"
            );
            let texts_601 = descendant_texts(&rt, "sess-row-quiet-601");
            assert!(
                texts_601.iter().any(|t| t == "Released"),
                "P-006 sb={sb_w}: released session row must show \"Released\", got {texts_601:?}"
            );
            assert!(
                !has_key(&rt, "sess-status-quiet-602"),
                "P-006 sb={sb_w}: non-released session must not show Released"
            );
            // The branch is in the tooltip only, and a released worktree's stale one is nowhere.
            let tip = |id: u64| {
                find_el(&rt, &format!("sess-main-quiet-{id}")).help.unwrap_or_default()
            };
            assert!(!tip(601).contains("pocket/w-601"), "P-006 sb={sb_w}: {}", tip(601));
            assert!(tip(602).contains("⎇ pocket/w-602"), "P-006 sb={sb_w}: {}", tip(602));
            assert!(
                !descendant_texts(&rt, "sess-row-quiet-602").iter().any(|t| t.contains("w-602")),
                "P-006 sb={sb_w}: the row itself does not show the branch"
            );
            assert_no_horizontal_overflow(&rt, "sidebar-panel", &format!("p006-released-{sb_w}"));
        }
    }

    /// P-141: Sessions with a local draft show a Draft mark (never the draft text itself), hide
    /// it for released worktrees and viewers, and update when the draft is cleared.
    #[test]
    fn b326a_p141_draft_mark_shows_for_session_with_draft_and_hides_for_released_or_viewer() {
        for sb_w in [220.0, 320.0] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("home");
            st.app.user.role = "owner".into();
            st.app.sidebar_folded = false;
            st.app.sidebar_tab = SidebarTab::Priority;
            st.quiet_expanded = true;
            st.sidebar_pane.set_width(sb_w);

            let now = 1_700_000_000_000u64;
            st.app.sessions = vec![
                SessionListItem {
                    id: 701,
                    title: Some("Release checklist".into()),
                    cwd: "/work/shop-web".into(),
                    created_at: now - 5_000,
                    updated_at: now - 1_000,
                    ended_at: Some(now - 1_000),
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 702,
                    title: None,
                    cwd: "/work/shop-web".into(),
                    created_at: now - 5_000,
                    updated_at: now - 2_000,
                    ended_at: Some(now - 2_000),
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 703,
                    title: Some("Released with draft".into()),
                    cwd: "/work/shop-web".into(),
                    created_at: now - 5_000,
                    updated_at: now - 3_000,
                    ended_at: Some(now - 3_000),
                    worktree_released: Some(WorktreeReleased {
                        branch: "pocket/w-703".into(),
                        source: Some("/work/shop-web".into()),
                        at: now,
                        state: "released".into(),
                    }),
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 704,
                    title: Some("Whitespace only".into()),
                    cwd: "/work/shop-web".into(),
                    created_at: now - 5_000,
                    updated_at: now - 4_000,
                    ended_at: Some(now - 4_000),
                    ..SessionListItem::default()
                },
            ];
            for id in [701, 702, 703, 704] {
                st.app.seen_at.insert(id, now);
            }
            st.set_draft_for(701, "secret draft words".into());
            st.set_draft_for(702, "check this bug".into());
            st.set_draft_for(703, "draft on released".into());
            st.set_draft_for(704, "   \n\t ".into());
            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

            let mut rt = run(st, (1280.0, 800.0));
            let r701 = rect_of(&rt, "sess-draft-quiet-701");
            assert!(r701[2] > 16.0 && r701[3] > 8.0);
            let texts_701 = descendant_texts(&rt, "sess-row-quiet-701");
            assert!(
                texts_701.iter().any(|t| t == "Draft"),
                "P-141 sb={sb_w}: titled session with draft must show \"Draft\", got {texts_701:?}"
            );
            assert!(
                !texts_701.iter().any(|t| t.contains("secret draft words")),
                "P-141: row must never expose draft contents"
            );

            let _ = rect_of(&rt, "sess-draft-quiet-702");
            let texts_702 = descendant_texts(&rt, "sess-row-quiet-702");
            assert!(
                texts_702
                    .iter()
                    .any(|t| t == if sb_w > 250.0 { "Draft · 3 words" } else { "Draft" }),
                "P-141 sb={sb_w}: an untitled session's draft shows its words where they fit, got {texts_702:?}"
            );
            assert!(
                !has_key(&rt, "sess-draft-quiet-703"),
                "P-141: released worktree row must not show draft mark"
            );
            assert!(
                !has_key(&rt, "sess-draft-quiet-704"),
                "P-141: whitespace-only draft must not show draft mark"
            );
            assert_no_horizontal_overflow(&rt, "sidebar-panel", &format!("p141-draft-{sb_w}"));

            // Clearing the draft via set_draft_for must bump sidebar_memo_version and hide the mark.
            let ver_before = crate::ui::sidebar_memo_version(&rt.state);
            rt.state.set_draft_for(701, String::new());
            assert_ne!(
                crate::ui::sidebar_memo_version(&rt.state),
                ver_before,
                "P-141: clearing draft must invalidate sidebar_memo_version"
            );
            rt.invalidate();
            rt.frame(2.5);
            assert!(
                !has_key(&rt, "sess-draft-quiet-701"),
                "P-141: clearing draft must hide the draft mark immediately"
            );

            // Viewer must never see draft marks.
            rt.state.app.user.role = "viewer".into();
            rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
            rt.invalidate();
            rt.frame(3.0);
            assert!(
                !has_key(&rt, "sess-draft-quiet-702"),
                "P-141: viewer must not see draft mark"
            );
        }
    }

    /// A lead with a tag and a draft, its linked child, a waiting session, and a plain one.
    fn detail_rows(details: bool) -> DesktopState {
        let now = 1_700_000_000_000u64;
        let session = |id: u64, title: &str| SessionListItem {
            id,
            title: Some(title.into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - id,
            ended_at: Some(now - id),
            ..SessionListItem::default()
        };
        let mut st = make_selection_test_state(&[]);
        st.app.user.role = "owner".into();
        st.app.session_details = details;
        let mut child = session(872, "Linked child");
        child.linked_from = Some(pp_protocol::types::LinkRef { id: 871 });
        let mut waits = session(873, "Waits for a person");
        waits.waiting = true;
        let mut gone = session(875, "In the archive");
        gone.archived = Some(true);
        st.app.sessions = vec![
            session(871, "Lead session with a title that is too long for the width of the list"),
            child,
            waits,
            session(874, "Pinned"),
            gone,
        ];
        for id in 871..=875 {
            st.app.seen_at.insert(id, now);
            st.app.session_tags.insert(id, vec!["design".into(), "later".into()]);
        }
        st.app.pinned_sessions = vec![874];
        st.app.expanded_families.insert(871);
        st.set_draft_for(871, "words".into());
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st
    }

    fn described(node: &serde_json::Value, key: &str) -> Option<String> {
        if node["key"].as_str() == Some(key) {
            return node["description"].as_str().map(str::to_owned);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|child| described(child, key))
    }

    fn row_keys(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .filter(|key| key.starts_with("sess-row-"))
            .collect()
    }

    #[test]
    fn session_rows_are_one_line_by_default_in_each_list_and_density() {
        use pp_state::Density;
        for (density, want) in [
            (Density::Comfortable, 36.0),
            (Density::Compact, 32.4),
            (Density::Tight, 29.4),
        ] {
            for (tab, search, count) in [
                (SidebarTab::Priority, "", 4),
                (SidebarTab::Recent, "", 4),
                (SidebarTab::Folders, "", 4),
                (SidebarTab::Archived, "", 1),
                (SidebarTab::Recent, "shop", 4),
            ] {
                let mut st = detail_rows(DesktopState::default().app.session_details);
                st.app.density = density;
                st.app.sidebar_tab = tab;
                st.app.sidebar_search = search.into();
                let rt = run(st, (1280.0, 900.0));
                let at = format!("{density:?} {tab:?} search={search:?}");
                let rows = row_keys(&rt);
                assert!(rows.len() >= count, "{at}: {rows:?}");
                for key in rows {
                    let height = rect_of(&rt, &key)[3];
                    assert!((height - want).abs() < 0.1, "{at}: {key} is {height}, not {want}");
                    let texts = descendant_texts(&rt, &key);
                    for hidden in ["shop-web", "design", "later"] {
                        assert!(!texts.iter().any(|t| t == hidden), "{at}: {key} shows {texts:?}");
                    }
                }
                assert_no_horizontal_overflow(&rt, "sidebar-panel", &at);
            }
        }
    }

    #[test]
    fn a_row_of_one_line_keeps_the_details_in_reach() {
        let mut st = detail_rows(false);
        st.app.sidebar_tab = SidebarTab::Recent;
        let mut rt = run(st, (1280.0, 900.0));
        let main = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.key)
            .find(|key| key.starts_with("sess-main-") && key.ends_with("-871"))
            .unwrap();
        let tag = main.trim_start_matches("sess-main-").to_string();
        let draft = rect_of(&rt, &format!("sess-draft-{tag}"));
        let title = rect_of(&rt, &format!("sess-title-{tag}"));
        assert!(draft[0] + draft[2] <= title[0], "the draft's mark is before the title");
        assert!(
            (draft[1] + draft[3] / 2.0 - title[1] - title[3] / 2.0).abs() < 1.5,
            "the draft's mark is on the title's line"
        );
        let tree: serde_json::Value =
            serde_json::from_str(&rt.accessibility_json().to_string()).unwrap();
        let said = described(&tree, &main).unwrap_or_default();
        for part in ["/work/shop-web", "unsent draft", "Tags: design, later"] {
            assert!(said.contains(part), "{part}: {said:?}");
        }
        rt.pointer_move(title[0] + 5.0, title[1] + 5.0);
        for step in 1..=20 {
            rt.frame(2.5 + f64::from(step) * 0.1);
        }
        let (tip, _) = rt.help_tooltip().expect("the row's tooltip shows on hover");
        assert!(tip.ends_with("/work/shop-web · Tags: design, later"), "{tip}");

        // The tag filter still narrows the list.
        rt.state.app.session_tags.insert(874, vec!["other".into()]);
        rt.state.app.tag_filter.push("other".into());
        rt.state.app.sessions_rev += 1;
        rt.invalidate();
        rt.frame(6.0);
        let rows = row_keys(&rt);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0].ends_with("-874"));
    }

    #[test]
    fn only_a_state_draws_a_mark_and_no_title_moves() {
        let mut st = detail_rows(false);
        st.app.sidebar_tab = SidebarTab::Recent;
        st.app.sessions.retain(|s| [871, 873, 874].contains(&s.id));
        st.app.pinned_sessions.clear();
        st.set_draft_for(871, String::new());
        let mut rt = run(st, (1280.0, 900.0));
        let marks = |rt: &Runtime<DesktopState>, id: u64| {
            let all = rt.elements();
            let title = rect_of(rt, &format!("sess-title-recent-today-{id}"));
            let row = rect_of(rt, &format!("sess-main-recent-today-{id}"));
            all.iter()
                .filter(|e| {
                    !e.exiting
                        && e.rect[0] >= row[0]
                        && e.rect[0] + e.rect[2] <= title[0]
                        && e.rect[1] >= row[1]
                        && e.rect[1] < row[1] + row[3]
                        && e.fill.a > 0.0
                })
                .count()
        };
        let title_x =
            |rt: &Runtime<DesktopState>, id: u64| rect_of(rt, &format!("sess-title-recent-today-{id}"))[0];
        assert_eq!((marks(&rt, 871), marks(&rt, 874)), (0, 0), "read sessions have no mark");
        assert_eq!(marks(&rt, 873), 2, "a waiting session has its 2 bars");
        let x = title_x(&rt, 871);
        assert_eq!((title_x(&rt, 873), title_x(&rt, 874)), (x, x));
        let head = descendant_text_rect(&rt, "sec-date-today", "TODAY");
        assert!((head[0] - x).abs() < 0.6, "a title starts under its head: {} {x}", head[0]);

        // The open row, and the rows while one is selected: the checkbox has the mark's place.
        rt.state.app.active_session = Some(874);
        rt.state.app.multi_selected.insert(871);
        rt.state.app.sessions_rev += 1;
        rt.invalidate();
        rt.frame(4.0);
        for id in [871, 873, 874] {
            assert_eq!(title_x(&rt, id), x, "{id}");
            let check = rect_of(&rt, &format!("sess-chk-recent-today-{id}"));
            assert_eq!((check[2], check[3]), (24.0, 24.0));
            assert!(check[0] + 15.0 < x, "{id}: the box is clear of the title");
        }
    }

    #[test]
    fn session_details_switch_works_at_once() {
        let mut st = detail_rows(true);
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        let mut rt = run(st, (1280.0, 900.0));
        let folder = "sess-folder-quiet-871";
        let tags = "sess-tags-quiet-871";
        assert!(has_key(&rt, folder) && has_key(&rt, tags));
        assert!(rect_of(&rt, "sess-row-quiet-871")[3] > 60.0);
        let before = crate::ui::sidebar_memo_version(&rt.state);
        rt.state.app.session_details = false;
        assert_ne!(crate::ui::sidebar_memo_version(&rt.state), before);
        rt.invalidate();
        rt.frame(3.0);
        assert!(!has_key(&rt, folder) && !has_key(&rt, tags));
        assert_eq!(rect_of(&rt, "sess-row-quiet-871")[3], 36.0);
    }

    /// X-14: Sidebar approval rows never offer Allow (only Decline + Open, or Open-only for
    /// viewers), and the row action buttons support role, name, Tab focus ring, Return & Space.
    #[test]
    fn b326a_x14_approval_row_is_decline_only_with_no_allow_and_accessible_controls() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.sidebar_pane.set_width(240.0);
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![SessionListItem {
            id: 801,
            title: Some("Run migration".into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            waiting: true,
            approval: Some(SessionApprovalBrief {
                id: "appr-801".into(),
                conversation_id: 801,
                tool: "bash".into(),
                subject: "rm -rf /var/data && echo done".into(),
                reason: "Clean old files".into(),
                requested_by: None,
                form: None,
                at: now - 1_000,
                count: 1,
            }),
            ..SessionListItem::default()
        }];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = run(st, (1280.0, 800.0));
        let _ = drain_commands(&mut rx);

        // The row is 1 line with Review, as on the web: the call shows after a press.
        assert!(!has_key(&rt, "sess-decline-needs-801-appr-801"), "the call is folded at first");
        let review = find_el(&rt, "sess-review-needs-801");
        assert_eq!(review.accessible_name.or(review.label).as_deref(), Some("Review: Run migration"));
        rt.click("sess-review-needs-801");
        rt.frame(2.25);

        // No Allow button or text anywhere under the approval row.
        assert!(
            !has_key(&rt, "sess-allow-needs-801-appr-801"),
            "X-14: sidebar approval row must not render Allow button"
        );
        let texts = descendant_texts(&rt, "sess-row-needs-801");
        assert!(
            !texts.iter().any(|t| t == "Allow"),
            "X-14: sidebar approval row must not contain \"Allow\" text: {texts:?}"
        );

        let decline_el = find_el(&rt, "sess-decline-needs-801-appr-801");
        assert_eq!(decline_el.role, "button", "X-14: Deny must have role button");
        assert!(decline_el.focusable, "X-14: Deny must be Tab-focusable");
        assert_eq!(
            decline_el
                .accessible_name
                .as_deref()
                .or(decline_el.label.as_deref()),
            Some("Deny"),
            "X-14/X-288: tool approval button must have accessible name \"Deny\""
        );

        let open_el = find_el(&rt, "sess-approval-open-needs-801-appr-801");
        assert_eq!(open_el.role, "button", "X-14: Open must have role button");
        assert!(open_el.focusable, "X-14: Open must be Tab-focusable");
        assert_eq!(
            open_el
                .accessible_name
                .as_deref()
                .or(open_el.label.as_deref()),
            Some("Open"),
            "X-14: Open must have accessible name \"Open\""
        );
        let appr_a11y: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.key.as_deref(),
                    Some("sess-decline-needs-801-appr-801" | "sess-approval-open-needs-801-appr-801")
                )
            })
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            appr_a11y.is_empty(),
            "X-14: Decline and Open buttons must have zero a11y issues: {appr_a11y:?}"
        );
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "x14-approval-row");

        // Tab to Decline, verify kit focus ring, then Tab to Open and press Space -> selects 801.
        let mut clock = 2.5;
        let mut reached_decline = false;
        for _ in 0..80 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("sess-decline-needs-801-appr-801") {
                reached_decline = true;
                break;
            }
        }
        assert!(reached_decline, "X-14: Tab must reach Decline button");
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "X-14: Tab-focused Decline must paint the kit focus ring"
        );

        // Tab to Open and activate via Space -> selects session 801 while approval remains visible.
        key_press(&mut rt, Key::Tab, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("sess-approval-open-needs-801-appr-801"),
            "Tab after Decline must move to Open"
        );
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(801),
            "Space on Open must select session 801"
        );

        // Viewer sees Open only (no Decline, no Allow) while approval is still pending.
        rt.state.app.user.role = "viewer".into();
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        clock += 0.25;
        rt.frame(clock);
        assert!(
            !has_key(&rt, "sess-decline-needs-801-appr-801"),
            "X-14: viewer must not see Decline on approval row"
        );
        let _ = rect_of(&rt, "sess-approval-open-needs-801-appr-801");

        // Switch back to owner, Tab to Decline, press Return -> RespondApproval { allow: false }.
        rt.state.app.user.role = "owner".into();
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        clock += 0.25;
        rt.frame(clock);
        let _ = drain_commands(&mut rx);

        let mut reached_decline_again = false;
        for _ in 0..80 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("sess-decline-needs-801-appr-801") {
                reached_decline_again = true;
                break;
            }
        }
        assert!(reached_decline_again, "X-14: Tab must reach Decline again");

        key_press(&mut rt, Key::Enter, &mut clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RespondApproval {
                    approval_id,
                    allow: false,
                }) if approval_id == "appr-801"
            )),
            "X-14: Return on Decline must dispatch RespondApproval(allow: false): {cmds:?}"
        );
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RespondApproval { allow: true, .. })
            )),
            "X-14: sidebar must never dispatch RespondApproval(allow: true): {cmds:?}"
        );
    }

    /// 10 tags keep the folder name visible and truncate tags cleanly without horizontal
    /// overflow at narrow (220 pt) and standard (320 pt) sidebar widths, even when active +
    /// multi-select + draft.
    #[test]
    fn b326a_shell_ten_tags_keep_folder_visible_and_truncate_tags_first() {
        let wide_st = {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("home");
            st.app.session_details = true;
            st.app.sidebar_folded = false;
            st.app.sidebar_tab = SidebarTab::Priority;
            st.quiet_expanded = true;
            st.sidebar_pane.set_width(480.0);
            let now = 1_700_000_000_000u64;
            st.app.sessions = vec![SessionListItem {
                id: 901,
                title: Some("Tagged session".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 1_000,
                updated_at: now - 1_000,
                ended_at: Some(now - 1_000),
                ..SessionListItem::default()
            }];
            st.app.seen_at.insert(901, now);
            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
            st
        };
        let wide_rt = run(wide_st, (1280.0, 800.0));
        let natural_folder_w = descendant_text_rect(&wide_rt, "sess-row-quiet-901", "shop-web")[2];

        for (sb_w, multi_active) in [(220.0, false), (220.0, true), (320.0, false)] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("home");
            st.app.session_details = true;
            st.app.user.role = "owner".into();
            st.app.sidebar_folded = false;
            st.app.sidebar_tab = SidebarTab::Priority;
            st.quiet_expanded = true;
            st.sidebar_pane.set_width(sb_w);

            let now = 1_700_000_000_000u64;
            st.app.sessions = vec![SessionListItem {
                id: 901,
                title: Some("Tagged session".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 1_000,
                updated_at: now - 1_000,
                ended_at: Some(now - 1_000),
                ..SessionListItem::default()
            }];
            st.app.seen_at.insert(901, now);
            st.app.session_tags.insert(
                901,
                vec![
                    "extremely-long-priority-tag-one-without-breaks".into(),
                    "second-super-long-category-tag-name".into(),
                    "third-long-workspace-tag-label".into(),
                    "review".into(),
                    "docs".into(),
                    "design".into(),
                    "urgent".into(),
                    "follow-up".into(),
                    "blocked".into(),
                    "tenth".into(),
                ],
            );
            st.set_draft_for(901, "draft note".into());
            if multi_active {
                st.app.active_session = Some(901);
                st.app.multi_selected.insert(901);
            }
            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

            let rt = run(st, (1280.0, 800.0));
            assert_no_horizontal_overflow(
                &rt,
                "sidebar-panel",
                &format!("b326a-10tags-sb{sb_w}-multi{multi_active}"),
            );

            let row_rect = rect_of(&rt, "sess-row-quiet-901");
            let folder_rect = descendant_text_rect(&rt, "sess-row-quiet-901", "shop-web");
            assert!(
                folder_rect[2] > 20.0 && folder_rect[3] > 8.0,
                "sb={sb_w} multi={multi_active}: folder must stay visible: {folder_rect:?}"
            );
            if !multi_active {
                assert!(
                    folder_rect[2] >= natural_folder_w - 0.5,
                    "sb={sb_w}: folder `shop-web` must stay whole with 3 long tags: got {:.1} < natural {:.1}",
                    folder_rect[2],
                    natural_folder_w
                );
            }

            for t_idx in 0..10 {
                let pill_key = format!("sess-tag-quiet-901-{t_idx}");
                let pill_rect = rect_of(&rt, &pill_key);
                assert!(
                    pill_rect[0] + pill_rect[2] <= row_rect[0] + row_rect[2] + 0.5,
                    "sb={sb_w} multi={multi_active}: tag {t_idx} must stay inside row: pill={pill_rect:?} row={row_rect:?}"
                );
                assert!(
                    pill_rect[1] >= folder_rect[1] + folder_rect[3] - 0.5,
                    "sb={sb_w} multi={multi_active}: tag {t_idx} must stay below folder line"
                );
            }
        }
    }

    fn make_selection_test_state(ids_and_slots: &[(u64, &str)]) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        st.app.active_session = None;
        st.app.seen_at.clear();
        st.app.multi_selected.clear();

        let now = 1_700_000_000_000u64;
        let mut sessions = Vec::new();
        for (idx, &(id, slot)) in ids_and_slots.iter().enumerate() {
            let ts = now - (idx as u64 + 1) * 1_000;
            let mut item = SessionListItem {
                id,
                title: Some(format!("Session {id}")),
                cwd: "/work/shop-web".into(),
                created_at: ts - 500,
                updated_at: ts,
                ended_at: Some(ts),
                ..SessionListItem::default()
            };
            match slot {
                "needs" => {
                    item.waiting = true;
                }
                "ready" => {}
                "working" => {
                    item.busy = true;
                    item.ended_at = None;
                }
                "quiet" => {
                    st.app.seen_at.insert(id, now);
                }
                other => panic!("unknown slot {other}"),
            }
            sessions.push(item);
        }
        st.app.sessions = sessions;
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st
    }

    fn click_key_with_mods(rt: &mut Runtime<DesktopState>, key: &str, mods: Mods, clock: &mut f64) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("expected element `{key}`"));
        rt.physical_input(PhysicalInput::Modifiers(mods));
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        *clock += 0.05;
        rt.frame(*clock);
        rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    }

    #[test]
    fn conversation_size_keeps_sidebar_shortcuts_fixed() {
        let keycap = |size| {
            let mut st = make_selection_test_state(&[(824, "working")]);
            st.app.font_size = size;
            st.alt_held = true;
            let rt = run(st, (1280.0, 800.0));
            find_el(&rt, "sess-alt-num-working-824").rect
        };
        assert_eq!(keycap(10.0), keycap(32.0));
    }

    #[test]
    fn web_sidebar_keeps_the_title_column_aligned_and_controls_in_reach() {
        let mut st = make_selection_test_state(&[(840, "quiet"), (841, "quiet")]);
        st.app.active_session = Some(840);
        let rt = run(st, (1920.0, 1080.0));
        let rect = |key| rect_of(&rt, key);
        assert_eq!(rect("nav-window")[2], 376.0);
        assert_eq!(rect("sidebar-new-session")[3], 32.0);
        assert_eq!(rect("sidebar-search-field")[3], 34.0);
        assert_eq!(rect("sidebar-tabs-segmented")[3], 33.0);
        assert_eq!(rect("sec-quiet-toggle")[3], 32.0);
        assert_eq!(rect("sess-row-quiet-840")[3], 36.0);
        assert_eq!(rect("sess-title-quiet-840")[0], rect("sess-title-quiet-841")[0]);
        assert_ne!(find_el(&rt, "sess-row-quiet-840").fill, find_el(&rt, "sess-row-quiet-841").fill);
        let archive = find_el(&rt, "sidebar-tab-Archived");
        assert_eq!(archive.role, "tab");
        assert_eq!(archive.label.as_deref(), Some("Archived"));
        assert!(archive.rect[2] >= 24.0);
        assert_no_horizontal_overflow(&rt, "sidebar-sessions-page", "default web sidebar");
    }

    #[test]
    fn compact_tabs_follow_the_displayed_width_not_the_saved_width() {
        let mut st = make_selection_test_state(&[(843, "quiet")]);
        st.app.tiling = true;
        st.sidebar_pane.set_width(312.0);
        let rt = run(st, (640.0, 800.0));
        assert!(rect_of(&rt, "sidebar-slot")[2] < 264.0);
        assert_eq!(rt.state.sidebar_pane.width(), 312.0);
        assert_eq!(rect_of(&rt, "sidebar-tab-Archived")[2], 26.0);
        assert_no_horizontal_overflow(&rt, "sidebar-sessions-page", "narrow window");
    }

    #[test]
    fn active_session_metadata_contrasts_with_the_raised_row() {
        let mut st = make_selection_test_state(&[(824, "working")]);
        st.app.active_session = Some(824);
        st.app.session_details = true;
        let session = &mut st.app.sessions[0];
        session.worktree = Some(SessionWorktree {
            path: None,
            branch: "pocket/w-824".into(),
            source: session.cwd.clone(),
        });
        session.step = Some(pp_protocol::types::SessionStep {
            text: "Checking files".into(),
            at: session.updated_at,
            eta: None,
        });
        let rt = run(st, (1280.0, 800.0));
        let fill = find_el(&rt, "sess-row-working-824").fill;
        for part in ["folder", "age"] {
            let text = find_el(&rt, &format!("sess-{part}-working-824"));
            assert!(
                crate::theme_kit::contrast_ratio(text.text_color.unwrap(), fill) >= 4.5,
                "{part}"
            );
        }
    }

    #[inline(never)]
    fn shift_click_across_groups_scenario() {
        let st = make_selection_test_state(&[
            (101, "needs"),
            (102, "ready"),
            (103, "ready"),
            (104, "working"),
            (105, "quiet"),
            (106, "quiet"),
        ]);
        let mut rt = run(st, (1280.0, 900.0));
        let mut clock = 2.5;

        // Mod+Click 101 (Needs you) to anchor selection, then Shift+Click 105 (Quiet).
        click_key_with_mods(&mut rt, "sess-main-needs-101", Mods::CMD, &mut clock);
        assert_eq!(rt.state.app.multi_selected.len(), 1);
        assert!(rt.state.app.multi_selected.contains(&101));

        click_key_with_mods(&mut rt, "sess-main-quiet-105", Mods::SHIFT, &mut clock);
        let expected: std::collections::HashSet<u64> = [101, 102, 103, 104, 105].into_iter().collect();
        assert_eq!(
            rt.state.app.multi_selected, expected,
            "P-011: Shift+Click across groups must select every shown row in range"
        );
        assert_eq!(
            rt.state.app.active_session, None,
            "P-011: Shift+Click must not open the clicked session"
        );

        // Clear, then select in reverse (anchor 105 -> Shift+Click 102).
        rt.click("select-bar-clear");
        clock += 0.05;
        rt.frame(clock);
        assert!(rt.state.app.multi_selected.is_empty());

        click_key_with_mods(&mut rt, "sess-main-quiet-105", Mods::CMD, &mut clock);
        click_key_with_mods(&mut rt, "sess-main-ready-102", Mods::SHIFT, &mut clock);
        let expected_rev: std::collections::HashSet<u64> = [102, 103, 104, 105].into_iter().collect();
        assert_eq!(
            rt.state.app.multi_selected, expected_rev,
            "P-011: reverse Shift+Click must select every shown row between anchor and target"
        );
    }

    #[inline(never)]
    fn shift_click_from_open_session_scenario() {
        let st = make_selection_test_state(&[
            (111, "needs"),
            (112, "ready"),
            (113, "ready"),
            (114, "working"),
            (115, "quiet"),
        ]);
        let mut rt = run(st, (1280.0, 900.0));
        let mut clock = 2.5;

        // Plain click opens 112 (no selection yet), then Shift+Click 114 selects 112..=114.
        rt.click("sess-main-ready-112");
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(rt.state.app.active_session, Some(112));
        assert!(rt.state.app.multi_selected.is_empty());

        click_key_with_mods(&mut rt, "sess-main-working-114", Mods::SHIFT, &mut clock);
        let expected: std::collections::HashSet<u64> = [112, 113, 114].into_iter().collect();
        assert_eq!(
            rt.state.app.multi_selected, expected,
            "P-011: Shift+Click with no prior selection must anchor at the open session"
        );

        // Plain click clears selection and opens 115.
        rt.click("sess-main-quiet-115");
        clock += 0.05;
        rt.frame(clock);
        assert!(
            rt.state.app.multi_selected.is_empty(),
            "plain click on a session row must clear multi_selected"
        );
        assert_eq!(rt.state.app.active_session, Some(115));
    }

    /// P-011: Shift+Click selects the range from the last selected row (or open session) to the
    /// clicked row in the shown order, across groups.
    #[test]
    fn b326d_p011_shift_click_selects_range() {
        shift_click_across_groups_scenario();
        shift_click_from_open_session_scenario();
    }

    /// P-010: Mod+drag adds every row the pointer passes (across groups), shrinks when dragged
    /// back, unselects a run when started on an already-selected row, and keeps plain Mod+Click
    /// and subsequent plain clicks working.
    #[test]
    fn b326d_p010_mod_drag_selects_run() {
        let st = make_selection_test_state(&[
            (201, "needs"),
            (202, "ready"),
            (203, "ready"),
            (204, "working"),
            (205, "quiet"),
        ]);
        let mut rt = run(st, (1280.0, 900.0));
        let mut clock = 2.5;

        let p201 = rt.find("sess-main-needs-201").expect("row 201");
        let p202 = rt.find("sess-main-ready-202").expect("row 202");
        let p203 = rt.find("sess-main-ready-203").expect("row 203");
        let p204 = rt.find("sess-main-working-204").expect("row 204");

        // Mod+drag from 201 down to 204 across Needs -> Ready -> Working.
        rt.physical_input(PhysicalInput::Modifiers(Mods::CMD));
        rt.pointer_move(p201.0, p201.1);
        rt.pointer_down(p201.0, p201.1);
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.multi_selected,
            [201].into_iter().collect(),
            "P-010: Mod+press must select the starting row on pointer down"
        );

        rt.pointer_move(p202.0, p202.1);
        clock += 0.05;
        rt.frame(clock);
        rt.pointer_move(p203.0, p203.1);
        clock += 0.05;
        rt.frame(clock);
        rt.pointer_move(p204.0, p204.1);
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.multi_selected,
            [201, 202, 203, 204].into_iter().collect(),
            "P-010: Mod+drag must select every row passed across groups"
        );

        // Drag back up to 202 shrinks the drag span cleanly to 201..=202, then back to 204.
        rt.pointer_move(p202.0, p202.1);
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.multi_selected,
            [201, 202].into_iter().collect(),
            "P-010: dragging back up must shrink the dragged span"
        );

        rt.pointer_move(p204.0, p204.1);
        rt.pointer_up(p204.0, p204.1);
        clock += 0.05;
        rt.frame(clock);
        rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
        assert_eq!(
            rt.state.app.multi_selected,
            [201, 202, 203, 204].into_iter().collect(),
            "P-010: releasing Mod+drag must keep the selected run"
        );
        assert_eq!(
            rt.state.app.active_session, None,
            "P-010: Mod+drag must not open any session"
        );

        // Mod+drag starting on an already-selected row (202 -> 203) unselects that run.
        let p202 = rt.find("sess-main-ready-202").expect("row 202");
        let p203 = rt.find("sess-main-ready-203").expect("row 203");
        rt.physical_input(PhysicalInput::Modifiers(Mods::CMD));
        rt.pointer_move(p202.0, p202.1);
        rt.pointer_down(p202.0, p202.1);
        rt.pointer_move(p203.0, p203.1);
        rt.pointer_up(p203.0, p203.1);
        clock += 0.05;
        rt.frame(clock);
        rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
        assert_eq!(
            rt.state.app.multi_selected,
            [201, 204].into_iter().collect(),
            "P-010: Mod+drag from a selected row must unselect the dragged run"
        );

        // Plain Mod+Click (no movement) on 205 still toggles 205 without opening it.
        click_key_with_mods(&mut rt, "sess-main-quiet-205", Mods::CMD, &mut clock);
        assert_eq!(
            rt.state.app.multi_selected,
            [201, 204, 205].into_iter().collect(),
            "P-010: plain Mod+Click must still toggle selection"
        );
        assert_eq!(rt.state.app.active_session, None);

        // Subsequent plain click on 201 opens 201 and clears selection.
        rt.click("sess-main-needs-201");
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(rt.state.app.active_session, Some(201));
        assert!(rt.state.app.multi_selected.is_empty());
    }

    #[inline(never)]
    fn check_t112_sidebar_rows_a11y(sidebar_w: f32, label: &str) {
        use pp_protocol::types::SessionStep;
        use rune::A11yAuditRule;

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.sidebar_pane.set_width(sidebar_w);
        st.app.active_session = None;
        st.app.seen_at.clear();
        st.app.pinned_sessions.clear();
        st.app.pin_session(306);

        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![
            SessionListItem {
                id: 306,
                title: Some("Guard Approval Check".into()),
                cwd: "/work/analytics-api".into(),
                created_at: now - 5_000,
                updated_at: now - 1_000,
                waiting: true,
                worktree: Some(SessionWorktree {
                    path: None,
                    branch: "pocket/w-306".into(),
                    source: "/work/analytics-api".into(),
                }),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 3,
                title: Some("Pi Pocket Polish Audit & Layout Stress".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 6_000,
                updated_at: now - 1_000,
                ended_at: Some(now - 1_000),
                chat_at: Some(now - 500),
                chat_by: Some("teammate".into()),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 324,
                title: Some("Live Job Check".into()),
                cwd: "/work/analytics-api".into(),
                created_at: now - 7_000,
                updated_at: now - 1_000,
                busy: true,
                step: Some(SessionStep {
                    text: "Running cargo test".into(),
                    at: now - 1_000,
                    eta: None,
                }),
                ..SessionListItem::default()
            },
        ];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let rt = run(st, (1280.0, 800.0));
        let expected_rows = [
            ("sess-main-needs-306", "Guard Approval Check", true),
            ("sess-main-ready-3", "Pi Pocket Polish Audit & Layout Stress", false),
            ("sess-main-working-324", "Live Job Check", false),
        ];

        let issues = rt.a11y_audit();
        let mismatches: Vec<String> = issues
            .iter()
            .filter(|i| {
                i.rule == A11yAuditRule::LabelInNameMismatch
                    && i.key.as_deref().is_some_and(|k| k.starts_with("sess-main-"))
            })
            .map(|i| format!("{:?} on {:?} ({}): {}", i.rule, i.key, i.role, i.detail))
            .collect();
        assert!(
            mismatches.is_empty(),
            "SK-01 ({label}): sidebar rows must have zero LabelInNameMismatch issues:\n{}",
            mismatches.join("\n")
        );

        let row_other_issues: Vec<String> = issues
            .iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl | A11yAuditRule::FocusRoleMismatch
                ) && i.key.as_deref().is_some_and(|k| k.starts_with("sess-main-"))
            })
            .map(|i| format!("{:?} on {:?} ({}): {}", i.rule, i.key, i.role, i.detail))
            .collect();
        assert!(
            row_other_issues.is_empty(),
            "SK-01 ({label}): sidebar rows must have zero UnnamedControl/FocusRoleMismatch:\n{}",
            row_other_issues.join("\n")
        );

        for (key, title, is_pinned) in expected_rows {
            let row_el = find_el(&rt, key);
            assert_eq!(row_el.role, "button", "SK-01 ({label}): {key} keeps button role");
            assert!(row_el.focusable, "SK-01 ({label}): {key} stays focusable");
            let name = row_el
                .accessible_name
                .or(row_el.label)
                .unwrap_or_default();
            assert!(
                name.starts_with(title),
                "SK-01 ({label}): {key} accessible name {name:?} must start with title {title:?}"
            );
            let said = row_el.description.unwrap_or_default();
            assert_eq!(
                said.contains("pinned"),
                is_pinned,
                "SK-01 ({label}): {key} says pinned only when it is, got {said:?}"
            );
        }
    }

    /// SK-01: Sidebar session row buttons (`sess-main-*`) must not trigger `LabelInNameMismatch`,
    /// must keep `role="button"` + `focusable(true)`, start their accessible name with the visible
    /// title, and say pinned in their description.
    #[test]
    fn t112_sk01_sidebar_rows_have_no_label_in_name_mismatch() {
        check_t112_sidebar_rows_a11y(300.0, "standard-300");
        check_t112_sidebar_rows_a11y(220.0, "narrow-220-truncated");
    }

    #[inline(never)]
    fn t129_check_approval_button(
        form: Option<bool>,
        approval_id: &str,
        expected_label: &str,
        forbidden_label: &str,
        expected_help: Option<&str>,
    ) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.sidebar_pane.set_width(240.0);

        let now = 1_700_000_000_000u64;
        let is_form = form == Some(true);
        st.app.sessions = vec![SessionListItem {
            id: 811,
            title: Some("Approval Label Check".into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            waiting: true,
            approval: Some(SessionApprovalBrief {
                id: approval_id.into(),
                conversation_id: 811,
                tool: if is_form { "ask".into() } else { "bash".into() },
                subject: if is_form {
                    "Pi asks".into()
                } else {
                    "ls -l ./pocket.sqlite".into()
                },
                reason: "Confirm next step".into(),
                requested_by: None,
                form,
                at: now - 1_000,
                count: 1,
            }),
            ..SessionListItem::default()
        }];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = run(st, (1280.0, 800.0));
        let _ = drain_commands(&mut rx);

        rt.click("sess-review-needs-811");
        rt.frame(2.1);
        let btn_key = format!("sess-decline-needs-811-{approval_id}");
        let btn_el = find_el(&rt, &btn_key);
        assert_eq!(
            btn_el.accessible_name.as_deref().or(btn_el.label.as_deref()),
            Some(expected_label),
            "X-288 (form={form:?}): accessible name must be {expected_label:?}"
        );
        let btn_texts = descendant_texts(&rt, &btn_key);
        assert!(
            btn_texts.iter().any(|t| t == expected_label),
            "X-288 (form={form:?}): button text must contain {expected_label:?}, got {btn_texts:?}"
        );
        assert!(
            !btn_texts.iter().any(|t| t == forbidden_label),
            "X-288 (form={form:?}): button text must not contain {forbidden_label:?}, got {btn_texts:?}"
        );
        if let Some(help) = expected_help {
            assert_eq!(
                btn_el.help.as_deref(),
                Some(help),
                "X-288 (form={form:?}): tooltip must match web title hint"
            );
        }

        let row_texts = descendant_texts(&rt, "sess-row-needs-811");
        assert!(
            !row_texts.iter().any(|t| t == "Allow"),
            "X-288 (form={form:?}): sidebar approval row must never show Allow: {row_texts:?}"
        );

        rt.click(&btn_key);
        rt.frame(2.2);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RespondApproval {
                    approval_id: id,
                    allow: false,
                }) if id == approval_id
            )),
            "X-288 (form={form:?}): clicking {expected_label} must dispatch RespondApproval(allow: false): {cmds:?}"
        );
    }

    #[test]
    fn t129_x288_tool_approval_says_deny() {
        t129_check_approval_button(None, "appr-tool-none", "Deny", "Decline", None);
        t129_check_approval_button(Some(false), "appr-tool-false", "Deny", "Decline", None);
        t129_check_approval_button(
            Some(true),
            "appr-form-true",
            "Decline",
            "Deny",
            Some("Decline it from here; answer it where it waits"),
        );
    }
}


/// A11Y-3 (AY-03): the select checkboxes and the inner controls of a sidebar row are named
/// keyboard controls with a hit area of at least 24x24 pt.
#[cfg(test)]
mod a11y3_tests {
    use pp_protocol::types::{LinkRef, SessionListItem};
    use pp_state::SidebarTab;
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::Value;

    use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

    const NOW: u64 = 1_700_000_000_000;

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn quiet_session(id: u64, title: &str, age: u64) -> SessionListItem {
        let ts = NOW - age;
        SessionListItem {
            id,
            title: Some(title.into()),
            cwd: "/work/shop-web".into(),
            created_at: ts - 500,
            updated_at: ts,
            ended_at: Some(ts),
            ..SessionListItem::default()
        }
    }

    fn base_state(sessions: Vec<SessionListItem>) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        st.app.active_session = None;
        st.app.pinned_sessions.clear();
        st.app.multi_selected.clear();
        st.app.seen_at.clear();
        for sess in &sessions {
            st.app.seen_at.insert(sess.id, NOW);
        }
        st.app.sessions = sessions;
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st
    }

    fn el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element `{key}`"))
    }

    fn name_of(e: &rune::ElementInfo) -> String {
        e.accessible_name
            .clone()
            .or_else(|| e.label.clone())
            .unwrap_or_default()
    }

    fn issues_of(rt: &Runtime<DesktopState>, prefix: &str) -> Vec<String> {
        rt.a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with(prefix)))
            .map(|i| format!("{:?} on {:?}: {}", i.rule, i.key, i.detail))
            .collect()
    }

    fn a11y_node<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
        if node.get("key").and_then(Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")
            .and_then(Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| a11y_node(c, key)))
    }

    fn reports_checked(rt: &Runtime<DesktopState>, key: &str) -> bool {
        let tree: Value =
            serde_json::from_str(&rt.accessibility_json().to_string()).expect("a11y json");
        let node = a11y_node(&tree, key).unwrap_or_else(|| panic!("`{key}` in the a11y tree"));
        node["states"]
            .as_array()
            .is_some_and(|s| s.iter().any(|v| v.as_str() == Some("checked")))
    }

    fn press(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        rt.key(KeyEvent { key, mods });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn focus(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let key = key.to_string();
        rt.update(move |_, tx| tx.focus(key, true));
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn space() -> Key {
        Key::Text(" ".into())
    }

    fn close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn paints_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline { width, offset, color, .. }
                    if (*width - 2.0).abs() < 0.05
                        && (*offset - 2.0).abs() < 0.05
                        && close(*color, ring)
            )
        })
    }

    /// A keyboard button or checkbox: the role, a name that starts with `name`, a Tab stop, and
    /// a hit area of at least 24x24 pt.
    fn assert_control(rt: &Runtime<DesktopState>, key: &str, role: &str, name: &str) {
        let e = el(rt, key);
        assert_eq!(e.role, role, "AY-03: `{key}` must have role {role}");
        assert!(e.focusable, "AY-03: `{key}` must be a Tab stop");
        let got = name_of(&e);
        assert!(
            got.starts_with(name),
            "AY-03: `{key}` name {got:?} must start with {name:?}"
        );
        assert!(
            e.rect[2] >= 23.9 && e.rect[3] >= 23.9,
            "AY-03: `{key}` hit area {:?} must be at least 24x24 pt",
            e.rect
        );
    }

    #[inline(never)]
    fn select_mode_checkboxes() {
        let mut st = base_state(vec![
            quiet_session(301, "Fix the parser", 1_000),
            quiet_session(302, "Write release notes", 2_000),
            quiet_session(303, "Tidy the sidebar", 3_000),
        ]);
        st.app.multi_selected.insert(301);
        let ring = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st);

        for (id, title, checked) in [
            (301, "Fix the parser", true),
            (302, "Write release notes", false),
            (303, "Tidy the sidebar", false),
        ] {
            let key = format!("sess-chk-quiet-{id}");
            assert_control(&rt, &key, "checkbox", &format!("Select {title}"));
            assert_eq!(
                reports_checked(&rt, &key),
                checked,
                "AY-03: `{key}` must report checked = {checked}"
            );
        }
        let issues = issues_of(&rt, "sess-chk-");
        assert!(issues.is_empty(), "AY-03: select checkboxes must have no a11y issue: {issues:?}");

        // Tab goes from a row to its checkbox; Space and Return toggle it and open nothing.
        let mut clock = 2.5;
        focus(&mut rt, "sess-main-quiet-302", &mut clock);
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("sess-chk-quiet-302"));
        assert!(paints_ring(&mut rt, clock, ring), "AY-03: a focused checkbox paints the kit ring");
        press(&mut rt, space(), Mods::NONE, &mut clock);
        assert!(rt.state.app.multi_selected.contains(&302), "Space must check 302");
        assert!(reports_checked(&rt, "sess-chk-quiet-302"));
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert!(!rt.state.app.multi_selected.contains(&302), "Return must uncheck 302");
        assert_eq!(rt.state.app.active_session, None, "a checkbox key opens no session");
        assert!(rt.state.app.multi_selected.contains(&301), "301 stays selected");
    }

    #[test]
    fn a11y3_select_checkboxes_named() {
        select_mode_checkboxes();
        let got = measure_prefixes(View::SidebarSelect, (1280.0, 800.0), &["sess-chk-"]);
        assert_eq!(got, Counts::default(), "AY-03: select view `sess-chk-*` counts");
    }

    fn family_state() -> DesktopState {
        let mut tagged = quiet_session(401, "Ship the parser", 1_000);
        tagged.cwd = "/work/parser".into();
        let mut child = quiet_session(402, "Parser helper", 2_000);
        child.cwd = "/work/parser".into();
        child.linked_from = Some(LinkRef { id: 401 });
        let mut st = base_state(vec![tagged, child, quiet_session(403, "Next row", 3_000)]);
        st.app.session_details = true;
        st.app
            .session_tags
            .insert(401, vec!["alpha".into(), "b".into()]);
        st
    }

    #[inline(never)]
    fn row_inner_controls() {
        let st = family_state();
        let ring = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st);

        // OWN-1a: in Priority the family button browses the family (web `familyButton` with no
        // `onToggle`, `web/sessions.js:1065-1080`; Priority has no inline fold, `:2437-2450`).
        assert_control(&rt, "sess-fam-pill-quiet-401", "button", "1 linked session, browse");
        assert_eq!(el(&rt, "sess-fam-pill-quiet-401").expanded, None);
        assert_control(&rt, "sess-more-quiet-401", "button", "Session actions");
        assert_control(&rt, "sess-tag-quiet-401-0", "button", "alpha");
        assert_control(&rt, "sess-tag-quiet-401-1", "button", "b");
        for prefix in ["sess-fam-", "sess-more-", "sess-tag-"] {
            let issues = issues_of(&rt, prefix);
            assert!(issues.is_empty(), "AY-03: `{prefix}*` must have no a11y issue: {issues:?}");
        }

        // The Tab order: the row, then its inner controls, then the next row.
        let mut clock = 2.5;
        focus(&mut rt, "sess-main-quiet-401", &mut clock);
        for want in [
            "sess-fam-pill-quiet-401",
            "sess-more-quiet-401",
            "sess-tag-quiet-401-0",
            "sess-tag-quiet-401-1",
            "sess-main-quiet-kid-401-402",
            "sess-more-quiet-kid-401-402",
            "sess-main-quiet-403",
        ] {
            press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
            assert_eq!(rt.presented_focus_key(), Some(want), "AY-03: Tab order of a row");
        }

        // Return on the family pill opens the family on the Family Board. No session opens.
        focus(&mut rt, "sess-fam-pill-quiet-401", &mut clock);
        assert!(paints_ring(&mut rt, clock, ring), "AY-03: the family pill paints the kit ring");
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.workspace_board,
            Some(WorkspaceBoard::Family {
                root_id: 401,
                filter: "all".into(),
                page: 0,
            }),
            "Return on the family pill opens the family"
        );
        assert!(!rt.state.app.expanded_families.contains(&401), "Priority does not fold");
        assert_eq!(rt.state.app.active_session, None, "the pill opens no session");
        rt.state.workspace_board = None;
        rt.invalidate();
        clock += 0.1;
        rt.frame(clock);

        // The More button shows while it has focus, and Return opens the row menu.
        focus(&mut rt, "sess-more-quiet-401", &mut clock);
        for _ in 0..6 {
            clock += 0.1;
            rt.frame(clock);
        }
        let more = el(&rt, "sess-more-quiet-401");
        assert!(more.opacity > 0.9, "AY-03: a focused More button must show: {}", more.opacity);
        assert!(paints_ring(&mut rt, clock, ring), "AY-03: More paints the kit ring");
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions { session_id: 401 }),
            "Return on More opens the row menu"
        );
        assert_eq!(rt.state.app.active_session, None, "More opens no session");
        rt.state.overlay = None;
        rt.invalidate();
        clock += 0.1;
        rt.frame(clock);

        // Space on a tag chip filters by the tag.
        focus(&mut rt, "sess-tag-quiet-401-0", &mut clock);
        assert!(paints_ring(&mut rt, clock, ring), "AY-03: a tag chip paints the kit ring");
        press(&mut rt, space(), Mods::NONE, &mut clock);
        assert!(
            rt.state.app.tag_filter.iter().any(|t| t == "alpha"),
            "Space on a tag chip filters by it"
        );
        assert_eq!(rt.state.app.active_session, None, "a tag chip opens no session");
    }

    #[inline(never)]
    fn archived_unarchive_button() {
        let mut gone = quiet_session(501, "Old work", 1_000);
        gone.archived = Some(true);
        let mut st = base_state(vec![gone]);
        st.app.sidebar_tab = SidebarTab::Archived;
        let rt = run(st);
        assert_control(&rt, "sess-unarchive-archived-501", "button", "Unarchive");
    }

    #[test]
    fn a11y3_row_inner_controls_are_tab_stops() {
        row_inner_controls();
        archived_unarchive_button();
        let prefixes = ["sess-more-", "sess-fam-", "sess-tag-"];
        for (view, size) in [
            (View::Home, (1280.0, 800.0)),
            (View::Home, (800.0, 600.0)),
            (View::Session, (1280.0, 800.0)),
            (View::TeamBar, (1280.0, 800.0)),
        ] {
            let got = measure_prefixes(view, size, &prefixes);
            assert_eq!(got, Counts::default(), "AY-03: {view:?} {size:?} row control counts");
        }
    }

    #[inline(never)]
    fn check_sm02_row_more_icon_visible_on_focus() {
        const TAB_BOUND: usize = 400;
        let st = family_state();
        let ring = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st);
        let mut clock = 2.5;

        // Park pointer away from the sidebar and leave so there is zero pointer hover.
        rt.pointer_move(1100.0, 700.0);
        rt.pointer_leave();
        for _ in 0..4 {
            clock += 0.05;
            rt.frame(clock);
        }

        let target = "sess-more-quiet-401";
        let at_rest = el(&rt, target);
        assert!(
            at_rest.opacity < 0.01,
            "SM-02: `{target}` should rest hidden without hover/focus, got opacity={}",
            at_rest.opacity
        );

        let mut tabs = None;
        for count in 1..=TAB_BOUND {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some(target) {
                eprintln!("swfix1 sm02 tab_to({target:?}): {count} tabs");
                tabs = Some(count);
                break;
            }
        }
        assert!(
            tabs.is_some(),
            "SM-02: Tab must reach `{target}` within {TAB_BOUND} tabs"
        );
        for _ in 0..6 {
            clock += 0.05;
            rt.frame(clock);
        }

        let focused_more = el(&rt, target);
        assert!(
            focused_more.opacity > 0.99,
            "SM-02: `{target}` opacity must be 1.0 while keyboard-focused without pointer hover, got {}",
            focused_more.opacity
        );

        // Verify the rasterized `⋯` icon inside `sess-more-*` actually paints visible dots
        // (not 1/255 hairline coverage) at 1x scale. Check instances BEFORE `frame_snapshot`
        // (which runs snapshot mode rather than GPU-instance mode).
        let r = focused_more.rect;
        let bufs = rt.paint_buffers_mut();
        let mut peak_alpha: u8 = 0;
        let mut visible_pixels: usize = 0;
        let mut matched_glyph = false;
        let mut nearby = Vec::new();
        const ATLAS_STRIDE: usize = 2048;

        for inst in bufs.instances {
            let cx = inst.rect[0] + inst.rect[2] * 0.5;
            let cy = inst.rect[1] + inst.rect[3] * 0.5;
            let inside = cx >= r[0] && cx <= r[0] + r[2] && cy >= r[1] && cy <= r[1] + r[3];
            if inside {
                nearby.push((inst.rect, inst.params, inst.fill, inst.uv));
            }
            let is_glyph = (inst.params[1] - 2.0).abs() < 0.01;
            if inside && is_glyph && inst.fill[3] > 0.01 {
                matched_glyph = true;
                let page = inst.params[2].round() as usize;
                let data: &[u8] = if page == 0 {
                    &bufs.atlas.data
                } else {
                    bufs.atlas
                        .pages
                        .get(page - 1)
                        .map(|p| p.data.as_slice())
                        .unwrap_or(&[])
                };
                let u0 = inst.uv[0].max(0.0).floor() as usize;
                let v0 = inst.uv[1].max(0.0).floor() as usize;
                let gw = if inst.uv[2] > 0.0 {
                    inst.uv[2].ceil() as usize
                } else {
                    inst.rect[2].ceil() as usize
                };
                let gh = if inst.uv[3] > 0.0 {
                    inst.uv[3].ceil() as usize
                } else {
                    inst.rect[3].ceil() as usize
                };
                for y in v0..(v0 + gh) {
                    for x in u0..(u0 + gw) {
                        if let Some(&a) = data.get(y * ATLAS_STRIDE + x) {
                            peak_alpha = peak_alpha.max(a);
                            if a >= 100 {
                                visible_pixels += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(
            matched_glyph,
            "SM-02: focused `{target}` must emit an icon glyph instance inside {:?}; nearby={nearby:?}",
            r
        );
        assert!(
            peak_alpha >= 160 && visible_pixels >= 3,
            "SM-02: `⋯` icon inside `{target}` must paint visible dots at 1x scale \
             (peak_alpha={peak_alpha}, visible_pixels={visible_pixels})"
        );
        assert!(
            paints_ring(&mut rt, clock, ring),
            "SM-02: focused `{target}` must paint kit focus ring"
        );
    }

    #[test]
    fn swfix1_sm02_row_more_icon_visible_on_keyboard_focus() {
        check_sm02_row_more_icon_visible_on_focus();
    }
}

#[cfg(test)]
mod a11y17_ring_tests {
    use std::collections::HashMap;

    use pp_protocol::types::{SessionListItem, SurfaceView};
    use pp_state::{SeenClock, SidebarTab, palette_by_id};
    use rune::{Color, Cx, El, Env, PaintCommand, Runtime, col};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};

    const NOW: u64 = 1_800_000_000_000;

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn is_descendant_of(all: &[rune::ElementInfo], mut idx: usize, anc: usize) -> bool {
        if idx == anc {
            return true;
        }
        while let Some(p) = all[idx].parent {
            if p == anc {
                return true;
            }
            idx = p;
        }
        false
    }

    fn find_idx(all: &[rune::ElementInfo], key: &str) -> usize {
        all.iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element keyed `{key}`"))
    }

    #[inline(never)]
    fn check_unread_dot_ring(palette_id: &str) {
        let mut st = DesktopState::default();
        let (pal_idx, _) = palette_by_id(palette_id).expect("built-in palette");
        st.app.palette_index = pal_idx;
        st.theme_id = palette_id.into();
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();

        // The web draws the unread dot only where the state word does not say "unread" already
        // (`unread-dot`, `web/sessions.js:1484-1494`; OWN-1b `row_status`): "Run ended", "Unread"
        // and "New chat" say it. A session at work that is marked unread is in Ready to read
        // (`slot_of`: unread before at work), says "Working", and draws the dot.
        let unread = SessionListItem {
            id: 910,
            title: Some("Unread work".into()),
            cwd: "/work/pocket-app".into(),
            busy: true,
            updated_at: NOW - 5_000,
            ..SessionListItem::default()
        };
        st.app.sessions = vec![unread];
        st.app.seen_clock = SeenClock {
            since: Some(NOW - 40_000),
            offset_ms: Some(NOW as i64 - pp_state::priority::local_now_ms() as i64),
            unread: std::collections::HashSet::from([910]),
        };
        st.app.active_session = None;
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(!t.is_light, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        let all = rt.elements();
        let dot_key = super::unread_dot_key("ready", 910);
        let dot_idx = find_idx(&all, &dot_key);
        let snap = rt.frame_snapshot(2.0);
        let has_brand_fill = snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Fill {
                    element_index: Some(idx),
                    color,
                    ..
                } if *idx == dot_idx && color_close(*color, t.brand)
            )
        });
        let has_soft_ring = snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    element_index: Some(idx),
                    width,
                    offset,
                    color,
                    ..
                } if *idx == dot_idx
                    && (*width - 2.0).abs() < 0.05
                    && offset.abs() < 0.05
                    && color_close(*color, t.brand_soft)
            )
        });
        assert!(
            has_brand_fill,
            "X-125 ({palette_id}): sess-unread-dot-ready-910 must fill with t.brand"
        );
        assert!(
            has_soft_ring,
            "X-125 ({palette_id}): sess-unread-dot-ready-910 must paint a 2 pt t.brand_soft ring"
        );
    }

    #[inline(never)]
    fn check_surface_dots_soft_ring(palette_id: &str) {
        let mut st = DesktopState::default();
        let (pal_idx, _) = palette_by_id(palette_id).expect("built-in palette");
        st.app.palette_index = pal_idx;
        st.theme_id = palette_id.into();
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();

        let mut components = HashMap::new();
        components.insert(
            "root".into(),
            json!({
                "type": "Column",
                "children": ["st1"]
            }),
        );
        components.insert(
            "st1".into(),
            json!({
                "type": "Status",
                "state": "running",
                "label": "Deploying"
            }),
        );
        let surface = SurfaceView {
            id: "surf-ring-1".into(),
            title: "Deploy card".into(),
            status: "open".into(),
            waiting: true,
            root: "root".into(),
            components,
            ..SurfaceView::default()
        };
        let mut room = pp_state::RoomState::default();
        room.surfaces.insert("surf-ring-1".into(), surface);
        st.app.rooms.insert(1, room);

        fn surface_view(s: &DesktopState, _cx: &mut Cx<DesktopState>) -> El {
            let k = build_kit_cached_for_state(s);
            let surface = s
                .app
                .rooms
                .get(&1)
                .and_then(|r| r.surfaces.get("surf-ring-1"))
                .expect("test surface");
            col()
                .w(600.0)
                .padding(16.0)
                .child(crate::ui::surfaces::render_surface_card(
                    s,
                    1,
                    surface,
                    "t",
                    &k,
                ))
        }

        let mut rt = Runtime::new(st, surface_view, (640.0, 480.0), Env::new(!t.is_light, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        let all = rt.elements();
        let head_idx = find_idx(&all, "t-surf-surf-ring-1-head");
        let status_idx = find_idx(&all, "t-surf-surf-ring-1-st1-status");
        let snap = rt.frame_snapshot(2.0);

        let waiting_ring = snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    element_index: Some(idx),
                    width,
                    offset,
                    color,
                    ..
                } if *idx < all.len()
                    && !all[*idx].exiting
                    && is_descendant_of(&all, *idx, head_idx)
                    && (*width - 3.0).abs() < 0.05
                    && offset.abs() < 0.05
                    && color_close(*color, t.brand_soft)
            )
        });
        assert!(
            waiting_ring,
            "X-125 ({palette_id}): surface waiting dot in header must paint a 3 pt t.brand_soft ring"
        );

        let running_ring = snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    element_index: Some(idx),
                    width,
                    offset,
                    color,
                    ..
                } if *idx < all.len()
                    && !all[*idx].exiting
                    && is_descendant_of(&all, *idx, status_idx)
                    && (*width - 3.0).abs() < 0.05
                    && offset.abs() < 0.05
                    && color_close(*color, t.brand_soft)
            )
        });
        assert!(
            running_ring,
            "X-125 ({palette_id}): surface running status dot must paint a 3 pt t.brand_soft ring"
        );
    }

    #[test]
    fn a11y17_x125_unread_dot_has_soft_ring() {
        for palette_id in ["pocket-dark", "pocket-light"] {
            check_unread_dot_ring(palette_id);
            check_surface_dots_soft_ring(palette_id);
        }
    }
}

#[cfg(test)]
mod t143_tests {
    use pp_protocol::types::{SessionApprovalBrief, SessionListItem};
    use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, PhysicalInput, Runtime};

    use crate::app_state::{DesktopState, Overlay};

    fn make_state() -> DesktopState {
        let mut st = DesktopState::default();
        st.app.sidebar_folded = false;
        st.app.sessions = vec![
            SessionListItem {
                id: 101,
                title: Some("Session 101".into()),
                cwd: "/tmp/proj".into(),
                updated_at: 2_000,
                waiting: true,
                approval: Some(SessionApprovalBrief {
                    id: "appr-101".into(),
                    conversation_id: 101,
                    tool: "bash".into(),
                    subject: "run".into(),
                    reason: String::new(),
                    requested_by: None,
                    form: None,
                    at: 1_900,
                    count: 1,
                }),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 102,
                title: Some("Session 102".into()),
                cwd: "/tmp/proj".into(),
                updated_at: 1_900,
                ended_at: Some(1_900),
                ..SessionListItem::default()
            },
        ];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st
    }

    fn run_rt(st: DesktopState, platform: KeyPlatform) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.set_key_platform(platform);
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn click_key_with_mods(rt: &mut Runtime<DesktopState>, key: &str, mods: Mods, clock: &mut f64) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("expected element `{key}`"));
        rt.physical_input(PhysicalInput::Modifiers(mods));
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        *clock += 0.05;
        rt.frame(*clock);
        rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    }

    fn press(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        rt.key(KeyEvent { key, mods });
        *clock += 0.05;
        rt.frame(*clock);
    }

    #[inline(never)]
    fn check_macos_ctrl_click_opens_menu_not_toggle() {
        let mut rt = run_rt(make_state(), KeyPlatform::Mac);
        let mut clock = 2.5;

        // Control+click on macOS must open the row menu (SessionActions) and NOT toggle multi-selection.
        click_key_with_mods(&mut rt, "sess-main-needs-101", Mods::CTRL, &mut clock);
        assert!(
            rt.state.app.multi_selected.is_empty(),
            "X-345: macOS Control+click must not toggle multi-selection; got {:?}",
            rt.state.app.multi_selected
        );
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions { session_id: 101 }),
            "X-345: macOS Control+click must open SessionActions menu for row 101"
        );
        assert_eq!(
            rt.state.app.active_session, None,
            "X-345: macOS Control+click must not switch active session"
        );

        // Close overlay and verify Cmd+click on macOS STILL toggles multi-selection.
        rt.state.overlay = None;
        clock += 0.05;
        rt.frame(clock);
        click_key_with_mods(&mut rt, "sess-main-needs-101", Mods::CMD, &mut clock);
        assert!(
            rt.state.app.multi_selected.contains(&101),
            "X-345: macOS Cmd+click must toggle multi-selection"
        );
        assert_eq!(
            rt.state.overlay, None,
            "X-345: macOS Cmd+click must not open SessionActions"
        );

        // Keyboard Control+Enter on macOS must NOT toggle multi-selection, while Cmd+Enter DOES.
        rt.update(|_, tx| tx.focus("sess-main-ready-102", true));
        clock += 0.05;
        rt.frame(clock);
        press(&mut rt, Key::Enter, Mods::CTRL, &mut clock);
        assert!(
            !rt.state.app.multi_selected.contains(&102),
            "X-345: macOS Control+Enter must not toggle multi-selection"
        );
        press(&mut rt, Key::Enter, Mods::CMD, &mut clock);
        assert!(
            rt.state.app.multi_selected.contains(&102),
            "X-345: macOS Cmd+Enter must toggle multi-selection"
        );
    }

    #[inline(never)]
    fn check_non_mac_ctrl_click_toggles_selection(platform: KeyPlatform) {
        let mut rt = run_rt(make_state(), platform);
        let mut clock = 2.5;

        click_key_with_mods(&mut rt, "sess-main-needs-101", Mods::CTRL, &mut clock);
        assert!(
            rt.state.app.multi_selected.contains(&101),
            "X-345 ({platform:?}): Ctrl+click must toggle multi-selection"
        );
        assert_eq!(
            rt.state.overlay, None,
            "X-345 ({platform:?}): Ctrl+click must not open SessionActions"
        );

        // Keyboard Ctrl+Enter must also toggle on Linux and Windows.
        rt.update(|_, tx| tx.focus("sess-main-ready-102", true));
        clock += 0.05;
        rt.frame(clock);
        press(&mut rt, Key::Enter, Mods::CTRL, &mut clock);
        assert!(
            rt.state.app.multi_selected.contains(&102),
            "X-345 ({platform:?}): Ctrl+Enter must toggle multi-selection"
        );
    }

    #[test]
    fn t143_x345_macos_ctrl_click_is_context_not_toggle() {
        check_macos_ctrl_click_opens_menu_not_toggle();
        check_non_mac_ctrl_click_toggles_selection(KeyPlatform::Linux);
        check_non_mac_ctrl_click_toggles_selection(KeyPlatform::Windows);
    }
}
