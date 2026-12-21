use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{FamilyIndex, LocalDateBucket};
use pp_state::{
    Priority, PriorityItem, SidebarTab, Slot, family_items, filter_sessions, first_items,
    folder_color_hex, group_sessions_priority, priority_rows, row_count,
};
use rune::{El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::boards::local_date_bucket;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::cmd_schedules::{TzData, local_tz};

use super::row::{render_family_more_row, render_lead_row, render_session_row_with_priority};
use super::{
    group_head_button, matches_tag_filter, render_date_bucket_header, render_empty_list,
    render_foldable_section_header, render_section_header, render_show_more_btn,
    toggle_sidebar_group, working_head_mark,
};

/// Tracks which Priority slot held the open session before it was opened, matching web
/// `priorityGroups` (`web/sessions.js:547-565`, `:2346-2368`): reading the open session keeps it
/// in its slot until another session opens, unless a new need promotes it to Needs you.
#[derive(Default)]
struct PriorityHold {
    last_rev: u64,
    last_now_secs: f64,
    id: Option<ConversationId>,
    slot: Option<Slot>,
    asked: bool,
    slots_shown: HashMap<ConversationId, Slot>,
}

/// Snapshot of one session's seen mark before a bulk "Mark all read" action, matching web
/// `seenSnapshot` / `restoreSeen` (`web/sessions.js:857-895`).
#[derive(Clone, Debug)]
struct SeenBefore {
    id: ConversationId,
    prev_seen: Option<u64>,
    written_seen: u64,
    /// The session had a Mark unread mark, which this cleared (X-84).
    was_marked: bool,
}

thread_local! {
    static PRIORITY_HOLD: RefCell<PriorityHold> = RefCell::new(PriorityHold::default());
    static UNDO_MARK_READ: RefCell<Vec<SeenBefore>> = const { RefCell::new(Vec::new()) };
}

static RECENT_LOCAL_TZ: OnceLock<&'static TzData> = OnceLock::new();
static RECENT_TZ_STARTED: AtomicBool = AtomicBool::new(false);
static RECENT_UTC_FALLBACK: OnceLock<TzData> = OnceLock::new();

/// Warms the local system time zone off the UI thread so Recent bucketing never stalls launch.
pub(super) fn prefetch_local_tz() {
    if RECENT_LOCAL_TZ.get().is_some() {
        return;
    }
    if !RECENT_TZ_STARTED.swap(true, Ordering::AcqRel) {
        let _ = std::thread::Builder::new()
            .name("pp-tz-load".into())
            .spawn(|| {
                let _ = RECENT_LOCAL_TZ.set(local_tz());
            });
    }
}

/// Returns the time zone for Recent date buckets without doing blocking file IO on the UI thread.
fn recent_local_tz(s: &DesktopState) -> &TzData {
    #[cfg(test)]
    if let Some(tz) = s
        .session_index
        .as_deref()
        .and_then(|idx| idx.test_tz.as_ref())
    {
        return tz;
    }
    #[cfg(not(test))]
    let _ = s;

    prefetch_local_tz();
    RECENT_LOCAL_TZ
        .get()
        .copied()
        .unwrap_or_else(|| RECENT_UTC_FALLBACK.get_or_init(|| TzData::from_fixed_offset(0)))
}

/// Whether a bulk "Mark all read" Undo snapshot is currently available.
pub(crate) fn has_undo_mark_read() -> bool {
    UNDO_MARK_READ.with(|cell| !cell.borrow().is_empty())
}

/// Clears any stored "Mark all read" Undo snapshot (called when its notice is dismissed).
pub(crate) fn clear_undo_mark_read() {
    UNDO_MARK_READ.with(|cell| cell.borrow_mut().clear());
}

/// Restores seen marks changed by the last "Mark all read", leaving alone any session whose
/// seen mark moved forward since then (web `restoreSeen`). Returns how many sessions were
/// restored.
pub(crate) fn undo_mark_all_read(st: &mut DesktopState) -> usize {
    let entries = UNDO_MARK_READ.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    let mut restored = 0usize;
    for entry in entries {
        let current = st.app.seen_at.get(&entry.id).copied().unwrap_or(0);
        if current == entry.written_seen {
            if entry.written_seen != entry.prev_seen.unwrap_or(0) {
                match entry.prev_seen {
                    Some(prev) => {
                        st.app.seen_at.insert(entry.id, prev);
                    }
                    None => {
                        st.app.seen_at.remove(&entry.id);
                    }
                }
            }
            if entry.was_marked {
                st.app.seen_clock.set_unread(entry.id, true);
            }
            restored += 1;
        }
    }
    if restored > 0 {
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
    }
    restored
}

/// Marks every unread session in a group seen, records an Undo snapshot, and pushes one Undo
/// notice (`web/sessions.js:857-895`).
pub(super) fn mark_group_all_read(st: &mut DesktopState, ids: &[ConversationId]) {
    if ids.is_empty() {
        return;
    }
    let mut snapshots = Vec::with_capacity(ids.len());
    let mut marked = 0usize;
    for &id in ids {
        let prev_seen = st.app.seen_at.get(&id).copied();
        st.maybe_mark_seen(id);
        let was_marked = st.app.seen_clock.set_unread(id, false);
        let written_seen = st.app.seen_at.get(&id).copied().unwrap_or(0);
        if written_seen > prev_seen.unwrap_or(0) || was_marked {
            snapshots.push(SeenBefore {
                id,
                prev_seen,
                written_seen,
                was_marked,
            });
            marked += 1;
        }
    }
    if marked == 0 {
        return;
    }
    UNDO_MARK_READ.with(|cell| {
        *cell.borrow_mut() = snapshots;
    });
    st.app
        .push_action_notice("info", format!("Marked {marked} read."), "Undo");
}

const PINNED_COLLAPSE_KEY: &str = "sb-group:pinned";
const READY_COLLAPSE_KEY: &str = "sb-group:ready";
const WORKING_COLLAPSE_KEY: &str = "sb-group:working";

/// Filters `items` to top-level rows, folding linked children consistently across Priority,
/// Recent, and Folders.
///
/// A linked child is omitted at top level (and revealed inline when its parent is expanded) when:
/// - we are not searching or filtering by tags,
/// - `keep_pinned` is false or the child is not pinned,
/// - its parent is non-archived and present in `items`, and
/// - it is not the active session hidden inside a collapsed parent.
fn fold_linked_children<'a>(
    items: Vec<&'a SessionListItem>,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &'a SessionListItem>,
    s: &DesktopState,
    searching: bool,
    filtering_tags: bool,
    keep_pinned: bool,
) -> Vec<&'a SessionListItem> {
    if searching || filtering_tags {
        return items;
    }
    let in_scope: HashSet<ConversationId> = items.iter().map(|sess| sess.id).collect();
    items
        .into_iter()
        .filter(|sess| {
            if keep_pinned && s.app.pinned_sessions.contains(&sess.id) {
                return true;
            }
            let Some(pid) = family.parent_of(sess.id) else {
                return true;
            };
            if !in_scope.contains(&pid) || by_id.get(&pid).is_none_or(|p| p.is_archived()) {
                return true;
            }
            if s.app.active_session == Some(sess.id) {
                // `render_session_row_with_priority` expands direct children of top-level rows
                // only: keep the active session top-level unless its parent is a top-level row
                // in this scope and currently expanded.
                let parent_is_top = family
                    .parent_of(pid)
                    .is_none_or(|gp| !in_scope.contains(&gp));
                let shown_inline = parent_is_top && s.app.expanded_families.contains(&pid);
                return !shown_inline;
            }
            false
        })
        .collect()
}

/// What a Priority row needs besides itself.
struct PriorityView<'p, 'a> {
    s: &'p DesktopState,
    priority: &'p Priority<'a>,
    family: &'p FamilyIndex,
    by_id: &'p HashMap<ConversationId, &'a SessionListItem>,
    ref_now_ms: u64,
}

/// The items of one Priority group (web `familyItems`), or its plain rows while a search or a tag
/// filter narrows the list.
fn priority_items<'a>(
    list: &[&'a SessionListItem],
    slot: Slot,
    shown: &HashSet<ConversationId>,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &'a SessionListItem>,
    flat: bool,
) -> Vec<PriorityItem<'a>> {
    let rows = priority_rows(list, shown, family, by_id);
    if flat {
        return rows
            .into_iter()
            .map(|mut row| {
                row.lead = None;
                row.crumb.clear();
                PriorityItem::Row { row, depth: 0 }
            })
            .collect();
    }
    family_items(rows, slot)
}

/// Draws a Priority group's `items`: rows, a family's sessions one step in under its lead (with
/// the path to a deeper one), quiet lead rows, and "+N more" (web `sessions.js:3530-3560`).
#[allow(clippy::too_many_arguments)]
fn render_priority_items(
    mut list: El,
    items: &[PriorityItem<'_>],
    slot_tag: &str,
    needs_wash: bool,
    note_first: &mut impl FnMut(ConversationId, &str),
    view: &PriorityView<'_, '_>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let PriorityView {
        s,
        priority,
        family,
        by_id,
        ref_now_ms,
    } = *view;
    for item in items {
        match item {
            PriorityItem::Row { row: entry, depth: 0 } => {
                note_first(entry.session.id, slot_tag);
                list = list.child(render_session_row_with_priority(
                    s,
                    entry.session,
                    priority,
                    family,
                    by_id,
                    ref_now_ms,
                    slot_tag,
                    needs_wash,
                    false,
                    false,
                    false,
                    t,
                    k,
                ));
            }
            PriorityItem::Row { row: entry, .. } => {
                let lead = entry.lead.map_or(0, |lead| lead.id);
                let tag = format!("{slot_tag}-kid-{lead}");
                let id = entry.session.id;
                note_first(id, &tag);
                let mut kid = col()
                    .grow(1.0)
                    .min_w(0.0)
                    .pl(10.0)
                    .gap(1.0)
                    .border_sides([0.0, 0.0, 0.0, 1.5], t.hair_strong)
                    .child(render_session_row_with_priority(
                        s,
                        entry.session,
                        priority,
                        family,
                        by_id,
                        ref_now_ms,
                        &tag,
                        needs_wash,
                        false,
                        false,
                        false,
                        t,
                        k,
                    ));
                if !entry.crumb.is_empty() {
                    kid = kid.child(
                        text(&entry.crumb)
                            .key(format!("sess-crumb-{tag}-{id}"))
                            .font(k.ty.small)
                            .color(t.faint)
                            .truncate()
                            .fluid()
                            .pl(31.0)
                            .pb(3.0),
                    );
                }
                list = list.child(
                    row()
                        .key(format!("sess-kid-wrap-{tag}-{id}"))
                        .w_full()
                        .pl(14.0)
                        .child(kid),
                );
            }
            PriorityItem::Lead(lead) => {
                list = list.child(render_lead_row(lead, priority, family, slot_tag, t, k));
            }
            PriorityItem::More {
                lead,
                count,
                filter,
            } => {
                list = list.child(render_family_more_row(lead, *count, *filter, slot_tag, t, k));
            }
        }
    }
    list
}

/// Splits `items` into `(pinned, rest)`, where `pinned` follows `pinned_order` (matching web
/// `groupsOf` in `web/sessions.js:1861-1870`) and `rest` excludes every pinned session.
fn split_pinned_in_order<'a>(
    items: Vec<&'a SessionListItem>,
    pinned_order: &[ConversationId],
) -> (Vec<&'a SessionListItem>, Vec<&'a SessionListItem>) {
    if pinned_order.is_empty() {
        return (Vec::new(), items);
    }
    let pinned_set: HashSet<ConversationId> = pinned_order.iter().copied().collect();
    let mut pinned_by_id: HashMap<ConversationId, &'a SessionListItem> = HashMap::new();
    let mut rest: Vec<&'a SessionListItem> = Vec::with_capacity(items.len());
    for sess in items {
        if pinned_set.contains(&sess.id) {
            pinned_by_id.insert(sess.id, sess);
        } else {
            rest.push(sess);
        }
    }
    let pinned: Vec<&'a SessionListItem> = pinned_order
        .iter()
        .filter_map(|id| pinned_by_id.remove(id))
        .collect();
    (pinned, rest)
}

fn render_pinned_section_header(
    count: usize,
    is_open: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };
    let label = format!("Pinned {count}");
    group_head_button(
        row()
            .key("sec-pinned")
            .w_full()
            .min_h(24.0)
            .px(6.0)
            .pt(6.0)
            .pb(2.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(t.card)
            .fluid()
            .on_press(|st: &mut DesktopState| {
                toggle_sidebar_group(st, PINNED_COLLAPSE_KEY);
            })
            .child(icons::svg(chevron_icon, 12.0, t.faint).a11y_hidden())
            .child(icons::svg(&icons::STAR, 11.0, t.warn).a11y_hidden())
            .child(
                text("Pinned")
                    .font(k.ty.small_medium)
                    .color(t.warn)
                    .truncate()
                    .fluid(),
            )
            .child(
                el().px(5.0)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(count.to_string())
                            .font(TextStyle::new(10.0, 520.0).mono().lh(12.0))
                            .color(t.muted),
                    ),
            ),
        label,
        is_open,
        k,
    )
}

fn sort_bucket_desc(list: &mut [&SessionListItem]) {
    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| b.id.cmp(&a.id))
    });
}

/// The Priority bucket that holds session `id`, if any.
fn slot_in_buckets(
    id: ConversationId,
    needs_you: &[&SessionListItem],
    ready_to_read: &[&SessionListItem],
    working: &[&SessionListItem],
    quiet: &[&SessionListItem],
) -> Option<Slot> {
    [
        (Slot::Needs, needs_you),
        (Slot::Ready, ready_to_read),
        (Slot::Working, working),
        (Slot::Quiet, quiet),
    ]
    .into_iter()
    .find(|(_, list)| list.iter().any(|x| x.id == id))
    .map(|(slot, _)| slot)
}

/// Applies web `priorityGroups` slot-holding (`web/sessions.js:553-565`) to the four tag-filtered
/// Priority buckets so opening a session does not move it out of its slot until another opens.
fn apply_priority_hold<'a>(
    s: &'a DesktopState,
    priority: &Priority<'_>,
    needs_you: &mut Vec<&'a SessionListItem>,
    ready_to_read: &mut Vec<&'a SessionListItem>,
    working: &mut Vec<&'a SessionListItem>,
    quiet: &mut Vec<&'a SessionListItem>,
) {
    let open_id = s.app.active_session;

    PRIORITY_HOLD.with(|cell| {
        let mut hold = cell.borrow_mut();
        if s.app.sessions_rev < hold.last_rev || s.now_secs < hold.last_now_secs {
            *hold = PriorityHold {
                last_rev: s.app.sessions_rev,
                last_now_secs: s.now_secs,
                ..PriorityHold::default()
            };
        } else {
            hold.last_rev = s.app.sessions_rev;
            hold.last_now_secs = s.now_secs;
        }

        if hold.id != open_id {
            hold.id = open_id;
            // X-85: a session open before the list drew it (at launch, or opened from another
            // tab) keeps the slot it has now.
            hold.slot = open_id.and_then(|id| {
                hold.slots_shown.get(&id).copied().or_else(|| {
                    slot_in_buckets(id, needs_you, ready_to_read, working, quiet)
                })
            });
            hold.asked = false;
        }

        if let Some(oid) = open_id {
            let waiting = [
                needs_you.as_slice(),
                ready_to_read.as_slice(),
                working.as_slice(),
                quiet.as_slice(),
            ]
            .into_iter()
            .flatten()
            .any(|sess| sess.id == oid && (sess.waiting || sess.approval.is_some()));
            if waiting {
                hold.asked = true;
            }
        }

        if let (Some(oid), Some(held_slot)) = (hold.id, hold.slot) {
            let cur_slot = slot_in_buckets(oid, needs_you, ready_to_read, working, quiet);

            if let Some(cur) = cur_slot
                && cur != held_slot
                && cur != Slot::Needs
                && !(held_slot == Slot::Needs && hold.asked)
            {
                let src = match cur {
                    Slot::Needs => &mut *needs_you,
                    Slot::Ready => &mut *ready_to_read,
                    Slot::Working => &mut *working,
                    Slot::Quiet => &mut *quiet,
                };
                if let Some(pos) = src.iter().position(|x| x.id == oid) {
                    let sess = src.remove(pos);
                    match held_slot {
                        Slot::Needs => {
                            needs_you.push(sess);
                            sort_bucket_desc(needs_you);
                            needs_you.sort_by(|a, b| priority.need_order(a, b));
                        }
                        Slot::Ready => {
                            ready_to_read.push(sess);
                            sort_bucket_desc(ready_to_read);
                        }
                        Slot::Working => {
                            working.push(sess);
                            sort_bucket_desc(working);
                        }
                        Slot::Quiet => {
                            quiet.push(sess);
                            sort_bucket_desc(quiet);
                        }
                    }
                }
            }
        }

        hold.slots_shown.clear();
        for sess in needs_you.iter() {
            hold.slots_shown.insert(sess.id, Slot::Needs);
        }
        for sess in ready_to_read.iter() {
            hold.slots_shown.insert(sess.id, Slot::Ready);
        }
        for sess in working.iter() {
            hold.slots_shown.insert(sess.id, Slot::Working);
        }
        for sess in quiet.iter() {
            hold.slots_shown.insert(sess.id, Slot::Quiet);
        }
    });
}

fn render_ready_section_header(
    count: usize,
    is_open: bool,
    unread_ids: Vec<ConversationId>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };
    let head_btn = group_head_button(
        row()
            .key("sec-ready")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(24.0)
            .px(6.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(t.card)
            .on_press(|st: &mut DesktopState| {
                toggle_sidebar_group(st, READY_COLLAPSE_KEY);
            })
            .child(icons::svg(chevron_icon, 12.0, t.faint).a11y_hidden())
            .child(el().size(7.0, 7.0).radius(t.r_round).fill(t.ok))
            .child(
                text("Ready to read")
                    .font(k.ty.small_medium)
                    .color(t.ok)
                    .truncate()
                    .fluid(),
            )
            .child(
                el().px(5.0)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(count.to_string())
                            .font(TextStyle::new(10.0, 520.0).mono().lh(12.0))
                            .color(t.muted),
                    ),
            ),
        format!("Ready to read {count}"),
        is_open,
        k,
    );

    let mut bar = row()
        .key("sidebar-ready-bar")
        .w_full()
        .pt(4.0)
        .pb(2.0)
        .gap(4.0)
        .items_center()
        .child(head_btn);

    if !unread_ids.is_empty() {
        bar = bar.child(sheet_button(
            el().key("sec-ready-mark-all-read")
                .h(24.0)
                .px(6.0)
                .center()
                .radius(t.r_row)
                .hover_fill(t.card)
                .help("Mark all sessions in Ready to read as read")
                .child(
                    text("Mark all read")
                        .font(TextStyle::new(10.5, 520.0).lh(13.0))
                        .color(t.muted),
                ),
            "Mark all read",
            false,
            k,
            move |st: &mut DesktopState| {
                mark_group_all_read(st, &unread_ids);
            },
        ));
    }

    bar
}

pub(super) fn render_grouped_sessions_list(
    s: &DesktopState,
    family: FamilyIndex,
    by_id: HashMap<ConversationId, &SessionListItem>,
    ref_now_ms: u64,
    t: &PocketTokens,
    k: &Kit,
) -> (El, Option<(ConversationId, String)>) {
    // Scrollable session list
    let mut list_inner = col()
        .key("sidebar-grouped-list")
        .w_full()
        .px(8.0)
        .pb(10.0);
    let mut first_visible: Option<(ConversationId, String)> = None;
    let mut note_first = |id: ConversationId, tag: &str| {
        if first_visible.is_none() {
            first_visible = Some((id, format!("sess-main-{tag}-{id}")));
        }
    };
    let searching = !s.app.sidebar_search.trim().is_empty();
    let filtering_tags = !s.app.tag_filter.is_empty();
    let priority = Priority::new(&s.app);

    match s.app.sidebar_tab {
        SidebarTab::Priority => {
            let buckets = group_sessions_priority(&s.app);
            let mut needs_you: Vec<&SessionListItem> = buckets
                .needs_you
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();
            let mut ready_to_read: Vec<&SessionListItem> = buckets
                .ready_to_read
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();
            let mut working: Vec<&SessionListItem> = buckets
                .working
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();
            let mut quiet: Vec<&SessionListItem> = buckets
                .quiet
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();

            if !searching && !filtering_tags {
                apply_priority_hold(
                    s,
                    &priority,
                    &mut needs_you,
                    &mut ready_to_read,
                    &mut working,
                    &mut quiet,
                );
            }

            let total = needs_you.len() + ready_to_read.len() + working.len() + quiet.len();

            if total == 0 {
                list_inner = list_inner.child(render_empty_list(
                    if !searching && !filtering_tags {
                        "No active sessions"
                    } else {
                        "No matching sessions"
                    },
                    t,
                    k,
                ));
            } else {
                let has_active_above =
                    !needs_you.is_empty() || !ready_to_read.is_empty() || !working.is_empty();
                // OWN-1a (web `priorityGroups` + `familyItems`, `web/sessions.js:547-692`): every
                // session shows in its own group, a linked one under its family's lead; each
                // badge counts the session rows of its group (web `total: rows.length`).
                let flat = searching || filtering_tags;
                let shown: HashSet<ConversationId> = needs_you
                    .iter()
                    .chain(&ready_to_read)
                    .chain(&working)
                    .chain(&quiet)
                    .map(|sess| sess.id)
                    .collect();
                let view = PriorityView {
                    s,
                    priority: &priority,
                    family: &family,
                    by_id: &by_id,
                    ref_now_ms,
                };

                if needs_you.is_empty() && !flat {
                    let summary = if super::row::can_steer(s) {
                        "Nothing needs you"
                    } else {
                        "Nothing needs attention"
                    };
                    list_inner = list_inner.child(
                        row()
                            .key("sidebar-no-attention")
                            .w_full()
                            .h(36.0)
                            .px(10.0)
                            .gap(7.0)
                            .items_center()
                            .child(icons::svg(&icons::CHECK, 12.0, t.ok).a11y_hidden())
                            .child(text(summary).font(super::GROUP_COUNT).color(t.muted)),
                    );
                }
                if !needs_you.is_empty() {
                    let items = priority_items(&needs_you, Slot::Needs, &shown, &family, &by_id, flat);
                    list_inner = list_inner.child(render_section_header(
                        "sec-needs-you".to_string(),
                        "Needs you",
                        needs_you.len(),
                        t.warn,
                        Some(t.warn),
                        t,
                        k,
                    ));
                    list_inner = render_priority_items(
                        list_inner,
                        &first_items(&items, s.sidebar_limit),
                        "needs",
                        true,
                        &mut note_first,
                        &view,
                        t,
                        k,
                    );
                }
                if !ready_to_read.is_empty() {
                    let unread_ids: Vec<ConversationId> = ready_to_read
                        .iter()
                        .filter(|sess| priority.unread(sess))
                        .map(|sess| sess.id)
                        .collect();
                    let items = priority_items(&ready_to_read, Slot::Ready, &shown, &family, &by_id, flat);
                    let ready_open = searching
                        || filtering_tags
                        || !s.app.expanded_groups.contains(READY_COLLAPSE_KEY);
                    list_inner = list_inner.child(render_ready_section_header(
                        ready_to_read.len(),
                        ready_open,
                        unread_ids,
                        t,
                        k,
                    ));
                    if ready_open {
                        let kept = first_items(&items, s.sidebar_limit);
                        let shown_rows = row_count(&kept);
                        list_inner = render_priority_items(
                            list_inner,
                            &kept,
                            "ready",
                            false,
                            &mut note_first,
                            &view,
                            t,
                            k,
                        );
                        if ready_to_read.len() > shown_rows {
                            list_inner = list_inner.child(render_show_more_btn(
                                "more-ready",
                                ready_to_read.len() - shown_rows,
                                t,
                                k,
                            ));
                        }
                    }
                }
                if !working.is_empty() {
                    let items = priority_items(&working, Slot::Working, &shown, &family, &by_id, flat);
                    let working_open = searching
                        || filtering_tags
                        || !s.app.expanded_groups.contains(WORKING_COLLAPSE_KEY);
                    list_inner = list_inner.child(render_foldable_section_header(
                        "sec-working".to_string(),
                        WORKING_COLLAPSE_KEY.to_string(),
                        "Working",
                        working.len(),
                        working_open,
                        t.brand,
                        Some(working_head_mark("sec-working", t)),
                        t,
                        k,
                    ));
                    if working_open {
                        list_inner = render_priority_items(
                            list_inner,
                            &first_items(&items, s.sidebar_limit),
                            "working",
                            false,
                            &mut note_first,
                            &view,
                            t,
                            k,
                        );
                    }
                }
                if !quiet.is_empty() {
                    let quiet_open =
                        s.quiet_expanded || searching || filtering_tags || !has_active_above;
                    // L-019: the open session stays in sight while Quiet is folded, under the
                    // Quiet header, so it never reads as a row of the group above (SC-07).
                    let active_in_folded_quiet = if !quiet_open {
                        s.app
                            .active_session
                            .and_then(|aid| quiet.iter().copied().find(|sess| sess.id == aid))
                    } else {
                        None
                    };
                    let quiet_count = quiet.len();
                    let quiet_chevron = if quiet_open {
                        &icons::CHEVRON_DOWN
                    } else {
                        &icons::CHEVRON_RIGHT
                    };
                    let quiet_head = row()
                        .key("sec-quiet-toggle")
                        .w_full()
                        .min_h(44.0)
                        .px(8.0)
                        .pt(12.0)
                        .pb(6.0)
                        .gap(7.0)
                        .items_center()
                        .radius(t.r_row)
                        .hover_fill(t.card)
                        .child(icons::svg(quiet_chevron, 12.0, t.faint).a11y_hidden())
                        .child(
                            text("QUIET")
                                .font(super::GROUP_LABEL)
                                .color(t.body)
                                .truncate()
                                .fluid(),
                        )
                        .child(
                            text(quiet_count.to_string())
                                .key("badge-sec-quiet-toggle")
                                .font(super::GROUP_COUNT)
                                .color(t.muted),
                        );
                    // AY-03 (web `group-head`): a keyboard disclosure button.
                    list_inner = list_inner.child(group_head_button(
                        quiet_head.on_press(|st: &mut DesktopState| {
                            st.quiet_expanded = !st.quiet_expanded;
                        }),
                        format!("Quiet {quiet_count}"),
                        quiet_open,
                        k,
                    ));
                    if let Some(active_sess) = active_in_folded_quiet {
                        note_first(active_sess.id, "quiet");
                        list_inner = list_inner.child(render_session_row_with_priority(
                            s,
                            active_sess,
                            &priority,
                            &family,
                            &by_id,
                            ref_now_ms,
                            "quiet",
                            false,
                            false,
                            false,
                            false,
                            t,
                            k,
                        ));
                    }
                    if quiet_open {
                        let items = priority_items(&quiet, Slot::Quiet, &shown, &family, &by_id, flat);
                        let kept = first_items(&items, s.sidebar_limit);
                        let shown_rows = row_count(&kept);
                        list_inner = render_priority_items(
                            list_inner,
                            &kept,
                            "quiet",
                            false,
                            &mut note_first,
                            &view,
                            t,
                            k,
                        );
                        if quiet_count > shown_rows {
                            list_inner = list_inner.child(render_show_more_btn(
                                "more-quiet",
                                quiet_count - shown_rows,
                                t,
                                k,
                            ));
                        }
                    }
                }
            }
        }
        SidebarTab::Recent => {
            let matching: Vec<&SessionListItem> = filter_sessions(&s.app)
                .into_iter()
                .filter(|sess| matches_tag_filter(s, sess))
                .collect();
            let filtered = fold_linked_children(
                matching,
                &family,
                &by_id,
                s,
                searching,
                filtering_tags,
                true,
            );

            if filtered.is_empty() {
                list_inner = list_inner.child(render_empty_list("No matching sessions", t, k));
            } else {
                let (pinned_rows, rest) = split_pinned_in_order(filtered, &s.app.pinned_sessions);
                let tz = recent_local_tz(s);
                let mut today: Vec<&SessionListItem> = Vec::new();
                let mut yesterday: Vec<&SessionListItem> = Vec::new();
                let mut this_week: Vec<&SessionListItem> = Vec::new();
                let mut this_month: Vec<&SessionListItem> = Vec::new();
                let mut earlier: Vec<&SessionListItem> = Vec::new();

                for sess in rest {
                    match local_date_bucket(sess.updated_at, ref_now_ms, tz) {
                        LocalDateBucket::Today => today.push(sess),
                        LocalDateBucket::Yesterday => yesterday.push(sess),
                        LocalDateBucket::ThisWeek => this_week.push(sess),
                        LocalDateBucket::ThisMonth => this_month.push(sess),
                        LocalDateBucket::Earlier => earlier.push(sess),
                    }
                }

                let pinned_open = searching
                    || filtering_tags
                    || !s.app.expanded_groups.contains(PINNED_COLLAPSE_KEY);

                let bucket_defs: &[(LocalDateBucket, Vec<&SessionListItem>)] = &[
                    (LocalDateBucket::Today, today),
                    (LocalDateBucket::Yesterday, yesterday),
                    (LocalDateBucket::ThisWeek, this_week),
                    (LocalDateBucket::ThisMonth, this_month),
                    (LocalDateBucket::Earlier, earlier),
                ];

                let mut visible_total = if pinned_open { pinned_rows.len() } else { 0 };
                for (bucket, items) in bucket_defs {
                    if items.is_empty() {
                        continue;
                    }
                    let collapse_key = format!("sb-bucket:{}", bucket.id());
                    let is_open = searching
                        || filtering_tags
                        || !s.app.expanded_groups.contains(&collapse_key);
                    if is_open {
                        visible_total += items.len();
                    }
                }

                let mut rendered = 0usize;

                if !pinned_rows.is_empty() {
                    list_inner = list_inner.child(render_pinned_section_header(
                        pinned_rows.len(),
                        pinned_open,
                        t,
                        k,
                    ));
                    if pinned_open {
                        for sess in &pinned_rows {
                            if rendered >= s.sidebar_limit {
                                break;
                            }
                            rendered += 1;
                            note_first(sess.id, "recent-pinned");
                            list_inner = list_inner.child(render_session_row_with_priority(
                                s,
                                sess,
                                &priority,
                                &family,
                                &by_id,
                                ref_now_ms,
                                "recent-pinned",
                                false,
                                false,
                                true,
                                false,
                                t,
                                k,
                            ));
                        }
                    }
                }

                for (bucket, items) in bucket_defs {
                    if items.is_empty() {
                        continue;
                    }
                    if rendered >= s.sidebar_limit {
                        break;
                    }
                    let bucket_id = bucket.id();
                    let collapse_key = format!("sb-bucket:{bucket_id}");
                    let is_open =
                        searching || filtering_tags || !s.app.expanded_groups.contains(&collapse_key);

                    list_inner = list_inner.child(render_date_bucket_header(
                        *bucket,
                        items.len(),
                        is_open,
                        t,
                        k,
                    ));

                    if is_open {
                        for sess in items {
                            if rendered >= s.sidebar_limit {
                                break;
                            }
                            rendered += 1;
                            let tag = format!("recent-{bucket_id}");
                            note_first(sess.id, &tag);
                            list_inner = list_inner.child(render_session_row_with_priority(
                                s,
                                sess,
                                &priority,
                                &family,
                                &by_id,
                                ref_now_ms,
                                &tag,
                                false,
                                false,
                                true,
                                false,
                                t,
                                k,
                            ));
                        }
                    }
                    if rendered >= s.sidebar_limit {
                        break;
                    }
                }

                if visible_total > rendered {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-recent",
                        visible_total - rendered,
                        t,
                        k,
                    ));
                }
            }
        }
        SidebarTab::Folders => {
            let filtered: Vec<&SessionListItem> = filter_sessions(&s.app)
                .into_iter()
                .filter(|sess| matches_tag_filter(s, sess))
                .collect();
            if filtered.is_empty() {
                list_inner = list_inner.child(render_empty_list("No matching folders", t, k));
            } else {
                let mut groups: Vec<(String, String, Vec<&SessionListItem>)> = Vec::new();
                for sess in filtered {
                    let base = sess.folder_basename().to_string();
                    if let Some((_, _, items)) = groups.iter_mut().find(|(cwd, _, _)| cwd == &sess.cwd)
                    {
                        items.push(sess);
                    } else {
                        groups.push((sess.cwd.clone(), base, vec![sess]));
                    }
                }
                // SD-03 / X-269: fold linked children within each folder (keeping pinned rows
                // top-level), then lift pinned rows into the top Pinned group in user pin order
                // and drop any folder left empty.
                let pinned_set: HashSet<ConversationId> =
                    s.app.pinned_sessions.iter().copied().collect();
                let mut pinned_by_id: HashMap<ConversationId, &SessionListItem> = HashMap::new();
                let mut folded_groups: Vec<(String, String, usize, Vec<&SessionListItem>)> =
                    Vec::new();
                for (cwd, base, items) in groups {
                    let rows = fold_linked_children(
                        items,
                        &family,
                        &by_id,
                        s,
                        searching,
                        filtering_tags,
                        true,
                    );
                    let mut unpinned_rows = Vec::with_capacity(rows.len());
                    for sess in rows {
                        if pinned_set.contains(&sess.id) {
                            pinned_by_id.insert(sess.id, sess);
                        } else {
                            unpinned_rows.push(sess);
                        }
                    }
                    if !unpinned_rows.is_empty() {
                        let count = unpinned_rows.len();
                        folded_groups.push((cwd, base, count, unpinned_rows));
                    }
                }
                let pinned_rows: Vec<&SessionListItem> = s
                    .app
                    .pinned_sessions
                    .iter()
                    .filter_map(|id| pinned_by_id.remove(id))
                    .collect();

                let pinned_open = searching
                    || filtering_tags
                    || !s.app.expanded_groups.contains(PINNED_COLLAPSE_KEY);
                let mut visible_total = if pinned_open { pinned_rows.len() } else { 0 };
                for (cwd, _, _, rows) in &folded_groups {
                    let collapse_key = format!("sb-folder:{cwd}");
                    let is_open = searching
                        || filtering_tags
                        || !s.app.expanded_groups.contains(&collapse_key);
                    if is_open {
                        visible_total += rows.len();
                    }
                }
                let mut rendered = 0usize;

                if !pinned_rows.is_empty() {
                    list_inner = list_inner.child(render_pinned_section_header(
                        pinned_rows.len(),
                        pinned_open,
                        t,
                        k,
                    ));
                    if pinned_open {
                        for sess in &pinned_rows {
                            if rendered >= s.sidebar_limit {
                                break;
                            }
                            rendered += 1;
                            note_first(sess.id, "folder-pinned");
                            list_inner = list_inner.child(render_session_row_with_priority(
                                s,
                                sess,
                                &priority,
                                &family,
                                &by_id,
                                ref_now_ms,
                                "folder-pinned",
                                false,
                                false,
                                true,
                                false,
                                t,
                                k,
                            ));
                        }
                    }
                }

                for (g_idx, (cwd, base, group_count, rows)) in folded_groups.into_iter().enumerate() {
                    if rendered >= s.sidebar_limit {
                        break;
                    }
                    let collapse_key = format!("sb-folder:{cwd}");
                    let is_open = searching
                        || filtering_tags
                        || !s.app.expanded_groups.contains(&collapse_key);
                    let dot = color_u32(folder_color_hex(&cwd));
                    let short = pp_state::paths::short_path(&cwd, s.app.server_meta.home.as_deref());
                    let label = if short != cwd {
                        short
                    } else if base.is_empty() {
                        "Workspace".to_string()
                    } else {
                        base
                    };
                    list_inner = list_inner.child(render_foldable_section_header(
                        format!("sec-folder-{g_idx}"),
                        collapse_key,
                        &label,
                        group_count,
                        is_open,
                        t.text,
                        Some(el().size(7.0, 7.0).radius(t.r_round).fill(dot)),
                        t,
                        k,
                    ));
                    if is_open {
                        for sess in rows {
                            if rendered >= s.sidebar_limit {
                                break;
                            }
                            rendered += 1;
                            note_first(sess.id, "folder");
                            list_inner = list_inner.child(render_session_row_with_priority(
                                s, sess, &priority, &family, &by_id, ref_now_ms, "folder", false,
                                false, true, false, t, k,
                            ));
                        }
                    }
                }
                if visible_total > rendered {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-folders",
                        visible_total - rendered,
                        t,
                        k,
                    ));
                }
            }
        }
        SidebarTab::Archived => {
            let archived: Vec<&SessionListItem> = filter_sessions(&s.app)
                .into_iter()
                .filter(|sess| matches_tag_filter(s, sess))
                .collect();
            if archived.is_empty() {
                list_inner = list_inner.child(render_empty_list("No archived sessions", t, k));
            } else {
                list_inner = list_inner.child(render_section_header(
                    "sec-archived".to_string(),
                    "Archived",
                    archived.len(),
                    t.muted,
                    None,
                    t,
                    k,
                ));
                let shown = archived.len().min(s.sidebar_limit);
                for sess in archived.iter().take(shown) {
                    note_first(sess.id, "archived");
                    list_inner = list_inner.child(render_session_row_with_priority(
                        s, sess, &priority, &family, &by_id, ref_now_ms, "archived", false, true,
                        false, false, t, k,
                    ));
                }
                if archived.len() > shown {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-archived",
                        archived.len() - shown,
                        t,
                        k,
                    ));
                }
            }
        }
    }

    if let Some(handoff) = super::search::render_find_in_session_handoff(s, t, k) {
        list_inner = list_inner.child(handoff);
    }

    (list_inner, first_visible)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{LinkRef, SessionApprovalBrief, SessionListItem};
    use pp_state::{Priority, SidebarTab};
    use rune::{Env, Runtime};
    use serde_json::json;

    use super::{has_undo_mark_read, undo_mark_all_read};
    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_text(rt: &Runtime<DesktopState>, wanted: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(wanted))
    }

    /// L-019: active session in Quiet with Quiet folded stays visible (`rect_of`), while other
    /// Quiet sessions stay folded; toggling Quiet opens and folds cleanly without duplicates.
    #[test]
    fn b226c_l019_active_session_in_folded_quiet_stays_visible() {
        for viewport in [(1280.0, 800.0), (900.0, 700.0)] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.sidebar_tab = SidebarTab::Priority;
            st.app.active_session = Some(106);
            st.quiet_expanded = false;

            let mut rt = run(st, viewport);
            let r = rect_of(&rt, "sess-row-quiet-106");
            assert!(
                r[2] > 20.0 && r[3] > 20.0,
                "{viewport:?}: active Quiet session row must have non-zero rect: {r:?}"
            );
            assert!(
                !has_key(&rt, "sess-row-quiet-107"),
                "{viewport:?}: non-active Quiet session must stay hidden while Quiet is folded"
            );
            assert_no_horizontal_overflow(&rt, "sidebar-panel", "active-in-folded-quiet");

            // Opening Quiet shows all Quiet sessions with no duplicate active row.
            rt.click("sec-quiet-toggle");
            rt.frame(2.5);
            let _ = rect_of(&rt, "sess-row-quiet-106");
            let _ = rect_of(&rt, "sess-row-quiet-107");
            let active_matches = rt
                .elements()
                .iter()
                .filter(|e| !e.exiting && e.key.as_deref() == Some("sess-row-quiet-106"))
                .count();
            assert_eq!(
                active_matches, 1,
                "active Quiet session must render exactly once when Quiet is expanded"
            );

            // Folding Quiet again hides 107 but keeps 106 visible.
            rt.click("sec-quiet-toggle");
            rt.frame(3.0);
            let _ = rect_of(&rt, "sess-row-quiet-106");
            assert!(!has_key(&rt, "sess-row-quiet-107"));
        }
    }

    /// L-019 / T-14 web parity: clicking a Ready session marks it seen, yet keeps it in its
    /// Ready slot until another session opens.
    #[test]
    fn b226c_l019_open_session_held_in_slot_until_another_opens() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = false;

        let mut rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sess-row-ready-104");
        let _ = rect_of(&rt, "sess-row-ready-105");

        // Open 104: it is marked seen (slot_of becomes Quiet), yet stays held in Ready.
        rt.click("sess-main-ready-104");
        rt.frame(2.5);
        assert_eq!(rt.state.app.active_session, Some(104));
        let _ = rect_of(&rt, "sess-row-ready-104");
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "held-in-ready");

        // Open 105: 104 is released to Quiet, and 105 is now held in Ready.
        rt.click("sess-main-ready-105");
        rt.frame(3.0);
        assert_eq!(rt.state.app.active_session, Some(105));
        assert!(
            !has_key(&rt, "sess-row-ready-104"),
            "previous open session must settle into Quiet once another session opens"
        );
        let _ = rect_of(&rt, "sess-row-ready-105");
    }

    /// L-019 / T-14: row with `chat_at` newer than the read mark (from another user, collab >= 2)
    /// shows "New chat"; read-then-renamed session uses `Priority::unread` and is not unread.
    #[test]
    fn b226c_l019_new_chat_badge_and_priority_unread() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        st.app.server_meta.extra.insert("collab".into(), json!(2));
        st.app.user.id = "me".into();

        // Session 105: unread chat from someone else + long folder & branch for wrap check.
        let s105 = st
            .app
            .sessions
            .iter_mut()
            .find(|s| s.id == 105)
            .expect("demo session 105");
        let chat_ts = s105.updated_at + 10_000;
        s105.chat_at = Some(chat_ts);
        s105.chat_by = Some("other-user".into());
        s105.cwd = "/home/user/Development/a-very-long-workspace-folder-name".into();
        st.app.seen_at.insert(105, chat_ts - 5_000);

        // Session 106: already read, then renamed (`updated_at > seen_at >= ended_at`).
        let s106 = st
            .app
            .sessions
            .iter_mut()
            .find(|s| s.id == 106)
            .expect("demo session 106");
        let ended = s106.ended_at.expect("demo session 106 ended_at");
        s106.updated_at = ended + 50_000;
        st.app.seen_at.insert(106, ended + 1_000);

        // Session 107: own chat (should NOT show "New chat").
        let s107 = st
            .app
            .sessions
            .iter_mut()
            .find(|s| s.id == 107)
            .expect("demo session 107");
        let own_chat_ts = s107.updated_at + 10_000;
        s107.chat_at = Some(own_chat_ts);
        s107.chat_by = Some("me".into());
        st.app.seen_at.insert(107, own_chat_ts - 5_000);

        let rt = run(st, (1280.0, 800.0));
        assert!(
            has_text(&rt, "New chat"),
            "row with chat_at newer than read mark must render \"New chat\" text"
        );
        let _ = rect_of(&rt, "sess-new-chat-ready-105");
        assert!(
            !has_key(&rt, "sess-new-chat-quiet-107"),
            "own chat message must not render \"New chat\""
        );
        assert!(
            !has_key(&rt, "sess-unread-dot-quiet-106"),
            "read-then-renamed session must not show unread mark"
        );
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "new-chat-badge");
    }

    /// L-019: linked children fold consistently across Priority, Recent, and Folders, expand
    /// inline when the parent is expanded, and never hide a child that is active or in Needs you.
    #[test]
    fn b226c_l019_linked_children_fold_consistently_across_tabs() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.quiet_expanded = true;

        // Make 107 a linked child of 106 in the same folder, both Quiet.
        let cwd_106 = st
            .app
            .sessions
            .iter()
            .find(|s| s.id == 106)
            .expect("106")
            .cwd
            .clone();
        let s107 = st
            .app
            .sessions
            .iter_mut()
            .find(|s| s.id == 107)
            .expect("107");
        s107.cwd = cwd_106.clone();
        s107.linked_from = Some(LinkRef { id: 106 });

        // Add a second child 108 of 106 that has a pending approval (Needs you) while 106 is Quiet.
        let mut child_needs = SessionListItem {
            id: 108,
            title: Some("Linked child needing approval".into()),
            cwd: cwd_106,
            updated_at: s107.updated_at + 1000,
            waiting: true,
            linked_from: Some(LinkRef { id: 106 }),
            approval: Some(SessionApprovalBrief {
                id: "appr-108".into(),
                conversation_id: 108,
                tool: "bash".into(),
                subject: "rm -rf /tmp/test".into(),
                reason: "Needs approval".into(),
                requested_by: None,
                form: None,
                at: 1000,
                count: 1,
            }),
            ..SessionListItem::default()
        };
        child_needs.created_at = child_needs.updated_at;
        st.app.sessions.push(child_needs);

        // Priority (OWN-1a, web `familyItems`, `web/sessions.js:569-692`): 107 shows one step in
        // under its lead 106 in Quiet, with no click and no top-level copy; 108 shows in Needs you
        // under a quiet lead row of 106.
        st.app.sidebar_tab = SidebarTab::Priority;
        let mut rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sess-row-quiet-106");
        assert!(
            !has_key(&rt, "sess-row-quiet-107"),
            "Priority must not show linked child 107 as a top-level row"
        );
        let _ = rect_of(&rt, "sess-row-quiet-kid-106-107");
        let _ = rect_of(&rt, "sess-row-needs-kid-106-108");
        let _ = rect_of(&rt, "sess-lead-needs-106");
        rt.frame(3.0);

        rt.click("sidebar-tab-Recent");
        rt.frame(3.5);
        assert!(
            rt.elements().iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sess-row-recent-") && k.ends_with("-106"))),
            "Recent must render parent 106"
        );
        assert!(
            !rt.elements().iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sess-row-recent-") && k.ends_with("-107"))),
            "Recent must fold linked child 107 when parent 106 is collapsed"
        );

        rt.click("sidebar-tab-Folders");
        rt.frame(4.0);
        let _ = rect_of(&rt, "sess-row-folder-106");
        assert!(
            !has_key(&rt, "sess-row-folder-107"),
            "Folders must fold linked child 107 under same-folder parent 106 when collapsed"
        );

        // Expand 106 in Folders -> 107 renders inline.
        rt.click("sess-fam-pill-folder-106");
        rt.frame(4.5);
        let _ = rect_of(&rt, "sess-row-folder-kid-106-107");
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "linked-fold-folders");
    }

    /// P-005: "Mark all read" in Ready to read marks every session of the group seen, drops the
    /// Ready count to 0, and pushes one Undo notice.
    #[test]
    fn b226c_p005_mark_all_read_clears_ready_group_and_offers_undo() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.server_meta.extra.insert("collab".into(), json!(2));
        st.app.user.id = "me".into();

        // Give session 105 an unread chat as well as unread finish on 104.
        let s105 = st
            .app
            .sessions
            .iter_mut()
            .find(|s| s.id == 105)
            .expect("105");
        s105.chat_at = Some(s105.updated_at + 10_000);
        s105.chat_by = Some("other".into());

        assert_eq!(st.app.ready_to_read_count(), 2);

        let mut rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sec-ready-mark-all-read");
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "mark-all-read-header");
        let a11y_issues: Vec<String> = rt
            .a11y_audit()
            .iter()
            .filter(|i| i.key.as_deref() == Some("sec-ready-mark-all-read"))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "Mark all read button must have zero a11y issues: {a11y_issues:#?}"
        );

        rt.click("sec-ready-mark-all-read");
        rt.frame(2.5);

        assert_eq!(
            rt.state.app.ready_to_read_count(),
            0,
            "Ready to read count must drop to 0 after Mark all read"
        );
        let priority = Priority::new(&rt.state.app);
        for id in [104, 105] {
            let sess = rt.state.app.session_by_id(id).expect("session");
            assert!(
                !priority.unread(sess),
                "session {id} must be seen after Mark all read"
            );
        }
        let undo_notices: Vec<_> = rt
            .state
            .app
            .notices
            .iter()
            .filter(|n| n.label.as_deref() == Some("Undo"))
            .collect();
        assert_eq!(
            undo_notices.len(),
            1,
            "Mark all read must push exactly one Undo notice"
        );
        assert_eq!(undo_notices[0].message, "Marked 2 read.");
        assert!(has_undo_mark_read());

        // Undo restores seen marks, except any session whose seen mark moved forward since.
        let newer = rt.state.app.seen_at[&104] + 1_000;
        rt.state.app.seen_at.insert(104, newer);
        let restored = undo_mark_all_read(&mut rt.state);
        assert_eq!(restored, 1, "only the unchanged session (105) should restore");
        assert_eq!(rt.state.app.ready_to_read_count(), 1);
        assert!(!has_undo_mark_read());
    }

    #[test]
    fn b226c_t05_active_mark_has_key() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        let active_id = st.app.active_session.expect("active demo session");

        let rt = run(st, (1280.0, 800.0));
        let key = format!("sess-active-mark-needs-{active_id}");
        let _ = rect_of(&rt, &key);
    }

    /// SA-03: sidebar tag-row wrapper `sess-tags-*` must be a plain layout container (not an
    /// unnamed `role="button"` with 13 pt height), while each tag pill is a named button that
    /// filters by tag on click.
    #[test]
    fn b226c_sa03_tag_row_is_plain_container_and_tag_pills_are_named_buttons() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.session_tags.insert(
            104,
            vec!["high-priority".into(), "polish".into(), "ui-bug".into()],
        );

        let mut rt = run(st, (1280.0, 800.0));
        let els = rt.elements();
        let tag_row = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("sess-tags-ready-104"))
            .expect("tag row container must exist");
        assert_ne!(
            tag_row.role, "button",
            "SA-03: sess-tags-* container must be a plain layout container, not role=\"button\""
        );

        let tag_row_issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("sess-tags-ready-104"))
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            tag_row_issues.is_empty(),
            "SA-03: sess-tags-* container must have zero a11y issues: {tag_row_issues:?}"
        );

        for (idx, wanted) in ["high-priority", "polish", "ui-bug"].iter().enumerate() {
            let pill_key = format!("sess-tag-ready-104-{idx}");
            let pill = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(pill_key.as_str()))
                .unwrap_or_else(|| panic!("tag pill `{pill_key}` must exist"));
            assert_eq!(
                pill.role, "button",
                "SA-03: tag pill `{pill_key}` must have role=\"button\""
            );
            let name = pill
                .accessible_name
                .as_deref()
                .or(pill.label.as_deref())
                .unwrap_or("");
            assert_eq!(
                name, *wanted,
                "SA-03: tag pill `{pill_key}` must carry its tag text as accessible name"
            );
        }

        // Clicking a tag pill still activates the tag filter.
        rt.click("sess-tag-ready-104-1");
        rt.frame(2.5);
        assert!(
            rt.state
                .app
                .tag_filter
                .iter()
                .any(|t| t.eq_ignore_ascii_case("polish")),
            "clicking tag pill must filter by that tag"
        );
    }

    /// SA-04(b): every conditional child of a session row has a `.key(...)`, including worktree
    /// branch, working step, family attention dot, age, approval/failure block, and active bar
    /// across Priority, Recent (including expanded linked children), and Archived.
    #[test]
    fn b226c_sa04_conditional_row_children_are_keyed_across_tabs_and_active_switches() {
        use pp_protocol::types::{SessionStep, SessionWorktree};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.server_meta.extra.insert("collab".into(), json!(2));
        st.app.user.id = "me".into();

        // Populate optional fields on 101 (approval + pinned + active + branch + age),
        // 102 (working + step + family attention via child), 104 (unread + new chat),
        // and an archived session 109.
        if let Some(s101) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            s101.worktree = Some(SessionWorktree {
                path: None,
                branch: "feat/polish".into(),
                source: "git".into(),
            });
        }
        if let Some(s102) = st.app.sessions.iter_mut().find(|s| s.id == 102) {
            s102.step = Some(SessionStep {
                text: "Running checks".into(),
                at: s102.updated_at,
                eta: None,
            });
        }
        let newest = st
            .app
            .sessions
            .iter()
            .map(|s| s.updated_at)
            .max()
            .unwrap_or(1_000_000);
        // Linked child of 102 with failure -> gives 102 a family attention dot.
        st.app.sessions.push(SessionListItem {
            id: 108,
            title: Some("Child with failure".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: newest - 1_000,
            updated_at: newest - 1_000,
            ended_at: Some(newest - 1_000),
            failed: Some(true),
            failure: Some("exit 1".into()),
            linked_from: Some(LinkRef { id: 102 }),
            ..SessionListItem::default()
        });
        // Archived session for Archived tab active-session switching.
        st.app.sessions.push(SessionListItem {
            id: 109,
            title: Some("Archived check".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: newest - 2_000,
            updated_at: newest - 2_000,
            archived: Some(true),
            ..SessionListItem::default()
        });

        let mut rt = run(st, (1280.0, 800.0));
        for key in [
            "sess-active-mark-needs-101",
            "sess-pin-needs-101",
            "sess-branch-ico-needs-101",
            "sess-branch-needs-101",
            "sess-age-needs-101",
            "sess-approval-needs-101-",
            // OWN-1a: 108 shows under its lead 102 (web `familyItems`, `sessions.js:569-692`).
            "sess-failed-needs-kid-102-108",
            "sess-step-working-102",
            "sess-fam-att-working-102",
            // OWN-1b: 104's run ended unseen, so its row says "Run ended" (web `sessionStatus`
            // `:1256-1257`) and draws no unread dot (web `unread-dot`, `:1484-1494`).
            "sess-status-ready-104",
        ] {
            let found = rt.elements().iter().any(|e| {
                !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with(key))
            });
            assert!(
                found,
                "SA-04(b): conditional row child key prefix `{key}` must be present"
            );
        }

        // Switch to Recent, expand 102 (pinned in demo), and switch active session to its linked
        // child 108.
        rt.click("sidebar-tab-Recent");
        rt.frame(2.5);
        rt.click("sess-fam-pill-recent-pinned-102");
        rt.frame(3.0);
        rt.click("sess-main-recent-pinned-kid-102-108");
        rt.frame(3.5);
        let _ = rect_of(&rt, "sess-active-mark-recent-pinned-kid-102-108");

        // Switch to Archived and activate archived session 109.
        rt.click("sidebar-tab-Archived");
        rt.frame(4.0);
        rt.click("sess-main-archived-109");
        rt.frame(4.5);
        let _ = rect_of(&rt, "sess-active-mark-archived-109");
    }

    /// The number in the badge of the section header `key`.
    fn t41_badge(rt: &Runtime<DesktopState>, key: &str) -> usize {
        let els = rt.elements();
        let head = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("header `{key}` must be drawn"));
        let inside = format!("{}/", head.path);
        els.iter()
            .filter(|e| !e.exiting && e.path.starts_with(&inside))
            .find_map(|e| e.text.as_deref()?.parse().ok())
            .unwrap_or_else(|| panic!("header `{key}` must show a count"))
    }

    /// The top-level session rows drawn between the header `key` and the next section header.
    fn t41_rows_under(rt: &Runtime<DesktopState>, key: &str) -> Vec<String> {
        let els = rt.elements();
        let is_head = |k: &str| k.starts_with("sec-") && !k.contains("mark-all-read");
        let in_list = |e: &&rune::ElementInfo| !e.exiting && e.path.contains("sidebar-grouped-list");
        let mut heads: Vec<f32> = els
            .iter()
            .filter(in_list)
            .filter(|e| e.key.as_deref().is_some_and(is_head))
            .map(|e| e.rect[1])
            .collect();
        heads.sort_by(f32::total_cmp);
        let top = rect_of(rt, key)[1];
        let bottom = heads.into_iter().find(|y| *y > top + 0.5).unwrap_or(f32::MAX);
        els.iter()
            .filter(in_list)
            .filter_map(|e| {
                let k = e.key.as_deref()?;
                (k.starts_with("sess-row-") && !k.contains("-kid-")).then_some((k, e.rect[1]))
            })
            .filter(|(_, y)| *y > top && *y < bottom)
            .map(|(k, _)| k.to_string())
            .collect()
    }

    /// The session rows of a Priority group, its linked sessions under their lead included (web
    /// `total: rows.length`, OWN-1a).
    fn t41_assert_priority_badge_matches_rows(rt: &Runtime<DesktopState>, key: &str, label: &str) {
        let top = rect_of(rt, key)[1];
        let rows = t41_rows_under(rt, key);
        let bottom = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.path.contains("sidebar-grouped-list"))
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sec-") && !k.contains("mark-all-read"))
            })
            .map(|e| e.rect[1])
            .filter(|y| *y > top + 0.5)
            .fold(f32::MAX, f32::min);
        let kids = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.path.contains("sidebar-grouped-list"))
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sess-row-") && k.contains("-kid-"))
            })
            .filter(|e| e.rect[1] > top && e.rect[1] < bottom)
            .count();
        assert_eq!(
            t41_badge(rt, key),
            rows.len() + kids,
            "{label}: `{key}` badge must count the session rows it shows: {rows:?} + {kids}"
        );
    }

    fn t41_assert_badge_matches_rows(rt: &Runtime<DesktopState>, key: &str, label: &str) {
        let rows = t41_rows_under(rt, key);
        assert_eq!(
            t41_badge(rt, key),
            rows.len(),
            "{label}: `{key}` badge must count the rows it shows: {rows:?}"
        );
    }

    /// SC-07: each Priority badge counts the rows its group shows. A linked child folded under
    /// its lead is no row, and the open read session in folded Quiet shows under the Quiet
    /// header (not as a row of the group above). The session opened from Ready to read stays
    /// there, counted once, while a new unread session joins it.
    #[test]
    fn t41_sc07_priority_badges_count_the_rows_each_group_shows() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = false;
        let s105 = st.app.sessions.iter_mut().find(|s| s.id == 105).expect("105");
        s105.linked_from = Some(LinkRef { id: 104 });
        st.app.active_session = Some(106);

        let mut rt = run(st, (1280.0, 800.0));
        // OWN-1a (web `familyItems`, `web/sessions.js:569-692`): 105 shows one step in under its
        // lead 104, and the badge counts it (web `total: rows.length`).
        assert!(!has_key(&rt, "sess-row-ready-105"), "105 is no top-level row");
        let _ = rect_of(&rt, "sess-row-ready-kid-104-105");
        for key in ["sec-needs-you", "sec-ready", "sec-working"] {
            t41_assert_priority_badge_matches_rows(&rt, key, "open read session in folded Quiet");
        }
        let quiet_head = rect_of(&rt, "sec-quiet-toggle");
        let active = rect_of(&rt, "sess-row-quiet-106");
        assert!(
            active[1] > quiet_head[1],
            "the open Quiet row {active:?} must sit under the Quiet header {quiet_head:?}"
        );
        assert_eq!(t41_badge(&rt, "sec-quiet-toggle"), 2, "Quiet holds 106 and 107");
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "t41-sc07-folded-quiet");

        // Open 104 from Ready to read: read now, it stays there; then 107 has a new run.
        rt.click("sess-main-ready-104");
        rt.frame(2.5);
        assert_eq!(rt.state.app.active_session, Some(104));
        let s107 = rt.state.app.sessions.iter_mut().find(|s| s.id == 107).expect("107");
        let ended = s107.ended_at.expect("107 ended") + 60_000_000;
        s107.ended_at = Some(ended);
        s107.updated_at = ended;
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        rt.frame(3.0);
        let ready = t41_rows_under(&rt, "sec-ready");
        assert_eq!(ready.len(), 2, "held 104 and new 107: {ready:?}");
        for key in ["sec-needs-you", "sec-ready", "sec-working"] {
            t41_assert_priority_badge_matches_rows(&rt, key, "open session held in Ready to read");
        }

        rt.click("sec-quiet-toggle");
        rt.frame(3.5);
        t41_assert_priority_badge_matches_rows(&rt, "sec-quiet-toggle", "Quiet open");
    }

    /// SD-03: a folder's badge counts its rows, not the linked child folded under its lead.
    #[test]
    fn t41_sd03_folders_badge_excludes_a_folded_linked_child() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Folders;
        let cwd_106 = st.app.session_by_id(106).expect("106").cwd.clone();
        let s107 = st.app.sessions.iter_mut().find(|s| s.id == 107).expect("107");
        s107.cwd = cwd_106;
        s107.linked_from = Some(LinkRef { id: 106 });

        let rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sess-row-folder-106");
        assert!(!has_key(&rt, "sess-row-folder-107"), "107 folds under 106");
        let heads: Vec<String> = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.clone())
            .filter(|k| k.starts_with("sec-folder-"))
            .collect();
        assert!(!heads.is_empty(), "Folders draws its groups");
        for key in &heads {
            t41_assert_badge_matches_rows(&rt, key, "Folders");
        }
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "t41-sd03-folders");
    }

    /// X-85: a session open before the list drew it (at launch) keeps its slot when it is read,
    /// until another session opens.
    #[test]
    fn t41_x85_session_open_at_launch_keeps_its_slot_until_another_opens() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        st.app.active_session = Some(104);

        let mut rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sess-row-ready-104");
        rt.state.maybe_mark_seen(104);
        assert!(!Priority::new(&rt.state.app).unread(rt.state.app.session_by_id(104).unwrap()));
        rt.invalidate();
        rt.frame(2.5);
        let _ = rect_of(&rt, "sess-row-ready-104");
        assert!(!has_key(&rt, "sess-row-quiet-104"), "read, yet held in Ready to read");
        t41_assert_badge_matches_rows(&rt, "sec-ready", "held at launch");

        rt.click("sess-main-ready-105");
        rt.frame(3.0);
        let _ = rect_of(&rt, "sess-row-quiet-104");
        assert!(!has_key(&rt, "sess-row-ready-104"), "another opened: 104 settles in Quiet");
    }

    /// X-85: an approval answered from this window takes its session out of Needs you before
    /// the list hears, unless more calls wait behind it (web `answeredNow`).
    #[test]
    fn t41_x85_answered_approval_leaves_needs_you_unless_more_wait() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        let ask = |id: u64, count: u32| SessionListItem {
            id,
            updated_at: 1_000 + id,
            waiting: true,
            approval: Some(SessionApprovalBrief {
                id: format!("ask-{id}"),
                conversation_id: id,
                tool: "bash".into(),
                subject: "ls".into(),
                reason: String::new(),
                requested_by: None,
                form: None,
                at: 1_000,
                count,
            }),
            ..SessionListItem::default()
        };
        st.app.sessions = vec![ask(1, 1), ask(2, 2)];
        assert_eq!(st.app.needs_you_count(), 2);

        for id in [1, 2] {
            st.dispatch(pp_state::AppAction::RespondApproval {
                approval_id: format!("ask-{id}"),
                allow: true,
            });
        }
        let buckets = pp_state::group_sessions_priority(&st.app);
        let needs: Vec<u64> = buckets.needs_you.iter().map(|s| s.id).collect();
        assert_eq!(needs, vec![2], "one more call waits in 2; 1 is answered");
        assert!(st.app.session_by_id(2).unwrap().approval.is_none(), "no stale buttons");
    }

    /// X-149: a read on another device (a server `seen` event) reaches the sidebar at once:
    /// the "New chat" mark of the row goes.
    #[test]
    fn t57_x149_seen_from_another_device_redraws_the_sidebar() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        st.app.server_meta.extra.insert("collab".into(), json!(2));
        st.app.user.id = "me".into();
        let s105 = st
            .app
            .sessions
            .iter_mut()
            .find(|s| s.id == 105)
            .expect("demo session 105");
        let chat_ts = s105.updated_at + 10_000;
        s105.chat_at = Some(chat_ts);
        s105.chat_by = Some("other-user".into());
        st.app.seen_at.insert(105, chat_ts - 5_000);

        let mut rt = run(st, (1280.0, 800.0));
        assert!(has_key(&rt, "sess-new-chat-ready-105"));

        rt.update(move |s, _tx| {
            pp_state::apply_server_event(
                &mut s.app,
                pp_protocol::ServerEvent::Seen(std::collections::HashMap::from([(
                    "105".to_string(),
                    chat_ts + 1,
                )])),
            );
        });
        rt.frame(3.0);
        rt.frame(3.5);
        assert!(
            !rt.elements().iter().any(|e| !e.exiting
                && e.key.as_deref().is_some_and(|k| k.starts_with("sess-new-chat-")
                    && k.ends_with("-105"))),
            "the read of another device must clear the New chat mark"
        );
    }

    #[inline(never)]
    fn t76_x172_west_zone() {
        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::{TzData, zoned_to_unix_ms};

        const MS_PER_DAY: u64 = 86_400_000;
        let tz_west = TzData::from_fixed_offset(-6 * 3600);
        // 2026-12-18 02:00 UTC == 2026-12-17 20:00 local (UTC-6).
        let now_ms = zoned_to_unix_ms(2026, 12, 17, 20, 0, &tz_west).expect("local 20:00");
        let midnight = zoned_to_unix_ms(2026, 12, 17, 0, 0, &tz_west).expect("local midnight");
        // 2026-12-17 23:00 UTC == 2026-12-17 17:00 local: UTC day_bucket misclassifies as Yesterday.
        let same_local_day_prev_utc =
            zoned_to_unix_ms(2026, 12, 17, 17, 0, &tz_west).expect("local 17:00");
        let late_yesterday =
            zoned_to_unix_ms(2026, 12, 16, 23, 30, &tz_west).expect("local Dec 16 23:30");

        let mk = |id: u64, title: &str, ts: u64| SessionListItem {
            id,
            title: Some(title.into()),
            cwd: "/home/user/Development/pi-pocket".into(),
            created_at: ts,
            updated_at: ts,
            ended_at: Some(ts),
            ..SessionListItem::default()
        };

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.app.sessions = vec![
            mk(1, "Newest tonight", now_ms),
            mk(2, "Same local day earlier UTC", same_local_day_prev_utc),
            mk(3, "Late yesterday", late_yesterday),
            mk(4, "Three days ago", midnight - 3 * MS_PER_DAY),
            mk(5, "Ten days ago", midnight - 10 * MS_PER_DAY),
            mk(6, "Thirty-five days ago", midnight - 35 * MS_PER_DAY),
        ];
        st.app.active_session = Some(1);
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(tz_west);

        let rt = run(st, (1280.0, 800.0));

        for (header_key, label) in [
            ("sec-date-today", "TODAY"),
            ("sec-date-yesterday", "YESTERDAY"),
            ("sec-date-this-week", "THIS WEEK"),
            ("sec-date-this-month", "THIS MONTH"),
            ("sec-date-earlier", "EARLIER"),
        ] {
            let _ = rect_of(&rt, header_key);
            assert!(
                has_text(&rt, label),
                "Recent must render local bucket heading {label}"
            );
        }
        assert!(
            !has_key(&rt, "sec-date-older"),
            "legacy OLDER bucket must not exist"
        );
        for row_key in [
            "sess-row-recent-today-1",
            "sess-row-recent-today-2",
            "sess-row-recent-yesterday-3",
            "sess-row-recent-this-week-4",
            "sess-row-recent-this-month-5",
            "sess-row-recent-earlier-6",
        ] {
            let _ = rect_of(&rt, row_key);
        }
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "t76-x172-west-zone");
    }

    #[inline(never)]
    fn t76_x172_east_zone() {
        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::{TzData, zoned_to_unix_ms};

        let tz_east = TzData::from_fixed_offset(9 * 3600);
        // 2026-12-17 16:00 UTC == 2026-12-18 01:00 JST; 14:00 UTC == 2026-12-17 23:00 JST.
        // Both fall on Dec 17 UTC, so UTC lumps both in Today; JST separates Today vs Yesterday.
        let jst_1am = zoned_to_unix_ms(2026, 12, 18, 1, 0, &tz_east).expect("1 AM JST");
        let jst_11pm_prev = zoned_to_unix_ms(2026, 12, 17, 23, 0, &tz_east).expect("11 PM JST");

        let mk = |id: u64, title: &str, ts: u64| SessionListItem {
            id,
            title: Some(title.into()),
            cwd: "/home/user/Development/pi-pocket".into(),
            created_at: ts,
            updated_at: ts,
            ended_at: Some(ts),
            ..SessionListItem::default()
        };

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.app.sessions = vec![
            mk(1, "After JST midnight", jst_1am),
            mk(2, "Before JST midnight", jst_11pm_prev),
        ];
        st.app.active_session = Some(1);
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(tz_east);

        let rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sess-row-recent-today-1");
        let _ = rect_of(&rt, "sess-row-recent-yesterday-2");
    }

    /// X-172: Sidebar Recent list uses the 5 local-midnight buckets (Today, Yesterday, This week,
    /// This month, Earlier) in the device time zone rather than the legacy 4 UTC buckets.
    #[test]
    fn t76_x172_recent_uses_local_midnight_buckets() {
        t76_x172_west_zone();
        t76_x172_east_zone();
    }

    #[inline(never)]
    fn t76_x173_all_three_links_and_scopes() {
        use pp_state::family::{IndexScope, index_scope_counts};

        use crate::app_state::WorkspaceBoard;
        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::TzData;

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(TzData::from_fixed_offset(0));

        let counts = index_scope_counts(&st.app, &Priority::new(&st.app));
        assert!(counts.attention > 0, "demo chat scene has Needs you sessions");
        assert!(counts.work > 0, "demo chat scene has Pinned/working sessions");

        let mut rt = run(st, (1280.0, 800.0));
        let expected_needs = format!("Needs you · {}", counts.attention);
        let expected_work = format!("Pinned & working · {}", counts.work);

        for (key, expected_label) in [
            ("sidebar-index-all", "All sessions"),
            ("sidebar-index-attention", expected_needs.as_str()),
            ("sidebar-index-work", expected_work.as_str()),
        ] {
            let r = rect_of(&rt, key);
            assert!(
                r[2] > 20.0 && r[3] >= 24.0,
                "shortcut `{key}` must have non-zero width and >= 24 pt height: {r:?}"
            );
            let els = rt.elements();
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .expect("shortcut element");
            assert_eq!(el.role, "button", "`{key}` must be a button");
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or("");
            assert_eq!(name, expected_label, "`{key}` accessible name mismatch");
            let issues: Vec<String> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| i.key.as_deref() == Some(key))
                .map(|i| format!("{:?}: {}", i.rule, i.detail))
                .collect();
            assert!(issues.is_empty(), "`{key}` a11y issues: {issues:?}");
        }
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "t76-x173-links-1280");

        // Clicking "Needs you · N" opens Session Index in Attention scope (Priority order).
        rt.click("sidebar-index-attention");
        rt.frame(2.5);
        rt.frame(3.0);
        assert_eq!(
            rt.state.workspace_board,
            Some(WorkspaceBoard::Family {
                root_id: 0,
                filter: "all".into(),
                page: 0,
            })
        );
        assert_eq!(
            rt.state.session_index.as_deref().and_then(|i| i.scope),
            Some(IndexScope::Attention)
        );
        assert!(
            has_text(&rt, "Needs attention"),
            "Session Index must render Attention heading"
        );
        assert!(
            has_text(&rt, "Sort: Priority order"),
            "Attention scope must default to Priority order"
        );

        // Clicking "Pinned & working · N" switches Session Index to Work scope.
        rt.click("sidebar-index-work");
        rt.frame(3.5);
        rt.frame(4.0);
        assert_eq!(
            rt.state.session_index.as_deref().and_then(|i| i.scope),
            Some(IndexScope::Work)
        );
        assert!(
            has_text(&rt, "Pinned & working"),
            "Session Index must render Work heading"
        );

        // Clicking "All sessions" switches Session Index to All scope.
        rt.click("sidebar-index-all");
        rt.frame(4.5);
        rt.frame(5.0);
        assert_eq!(
            rt.state.session_index.as_deref().and_then(|i| i.scope),
            Some(IndexScope::All)
        );
        assert!(
            has_text(&rt, "Find any session"),
            "Session Index must render All heading"
        );
    }

    #[inline(never)]
    fn t76_x173_narrow_sidebar_and_search_shortcut() {
        use pp_state::family::IndexScope;

        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::TzData;

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.sidebar_pane.set_width(220.0);
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(TzData::from_fixed_offset(0));

        let mut rt = run(st, (900.0, 700.0));
        let _ = rect_of(&rt, "sidebar-index-all");
        let _ = rect_of(&rt, "sidebar-index-attention");
        let _ = rect_of(&rt, "sidebar-index-work");
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "t76-x173-narrow-220");

        // Typing a search query on any tab shows the search-index shortcut and forwards the query.
        rt.state.app.sidebar_tab = SidebarTab::Priority;
        rt.state.app.sidebar_search = "alpha".into();
        *rt.state.sidebar_search_edit = rune::TextEdit::new("alpha");
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        rt.frame(2.5);
        let _ = rect_of(&rt, "sidebar-index-search");
        assert!(!has_key(&rt, "sidebar-index-attention"));
        assert_no_horizontal_overflow(&rt, "sidebar-index-search-bar", "t76-x173-search-220");

        rt.click("sidebar-index-search");
        rt.frame(3.0);
        rt.frame(3.5);
        assert_eq!(
            rt.state.session_index.as_deref().and_then(|i| i.scope),
            Some(IndexScope::All)
        );
        assert_eq!(
            rt.state
                .session_index
                .as_deref()
                .map(|i| i.search.text.as_str()),
            Some("alpha")
        );
    }

    #[inline(never)]
    fn t76_x173_hides_zero_count_links() {
        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::TzData;

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.app.pinned_sessions.clear();
        st.app.sessions = vec![SessionListItem {
            id: 42,
            title: Some("Quiet session".into()),
            cwd: "/home/user/Development/pi-pocket".into(),
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            ended_at: Some(1_700_000_000_000),
            ..SessionListItem::default()
        }];
        st.app.seen_at.insert(42, 1_700_000_000_000);
        st.app.active_session = Some(42);
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(TzData::from_fixed_offset(0));

        let rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sidebar-index-all");
        assert!(!has_key(&rt, "sidebar-index-attention"));
        assert!(!has_key(&rt, "sidebar-index-work"));
    }

    /// X-173: Sidebar shortcut links ("All sessions", "Needs you · N", "Pinned & working · N")
    /// open the Session Index in the corresponding scope (`all`, `attention`, `work`) and pass
    /// keyboard/a11y and narrow-width overflow checks.
    #[test]
    fn t76_x173_needs_you_link_opens_index_in_attention_scope() {
        t76_x173_all_three_links_and_scopes();
        t76_x173_narrow_sidebar_and_search_shortcut();
        t76_x173_hides_zero_count_links();
    }

    fn t123_session(id: u64, title: &str, cwd: &str, ts: u64) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(title.into()),
            cwd: cwd.into(),
            created_at: ts,
            updated_at: ts,
            ended_at: Some(ts),
            ..SessionListItem::default()
        }
    }

    fn t123_row_alt_badge(rt: &Runtime<DesktopState>, row_key: &str) -> Option<String> {
        let els = rt.elements();
        let row = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(row_key))?;
        let inside = format!("{}/", row.path);
        let badge = els.iter().find(|e| {
            !e.exiting
                && e.path.starts_with(&inside)
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sess-alt-num-"))
        })?;
        let badge_inside = format!("{}/", badge.path);
        els.iter()
            .filter(|e| !e.exiting && e.path.starts_with(&badge_inside))
            .find_map(|e| e.text.clone())
    }

    fn t123_all_visible_row_ids(rt: &Runtime<DesktopState>) -> Vec<u64> {
        rt.elements()
            .iter()
            .filter(|e| !e.exiting && e.path.contains("sidebar-grouped-list"))
            .filter_map(|e| {
                let k = e.key.as_deref()?;
                let rest = k.strip_prefix("sess-row-")?;
                if rest.contains("-kid-") {
                    return None;
                }
                rest.rsplit('-').next()?.parse::<u64>().ok()
            })
            .collect()
    }

    #[inline(never)]
    fn t123_pinned_order_recent() {
        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::{TzData, zoned_to_unix_ms};

        const MS_PER_DAY: u64 = 86_400_000;
        let tz = TzData::from_fixed_offset(0);
        let now_ms = zoned_to_unix_ms(2026, 12, 18, 12, 0, &tz).expect("noon");

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.sidebar_pane.set_width(220.0);
        st.app.sessions = vec![
            t123_session(1, "Newest pinned", "/repo/alpha", now_ms),
            t123_session(2, "Today unpinned", "/repo/alpha", now_ms - 60_000),
            t123_session(3, "Older pinned", "/repo/beta", now_ms - MS_PER_DAY),
            t123_session(4, "Earlier unpinned", "/repo/gamma", now_ms - 40 * MS_PER_DAY),
        ];
        // Pin order intentionally opposes updated_at order: 3 (older) before 1 (newer).
        st.app.set_pinned_sessions([3, 1]);
        st.app.active_session = Some(1);
        st.alt_held = true;
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(tz);

        let mut rt = run(st, (900.0, 700.0));
        assert!(rt.duplicate_keys().is_empty(), "Recent must have no duplicate keys");

        let pinned_head = rect_of(&rt, "sec-pinned");
        let today_head = rect_of(&rt, "sec-date-today");
        assert!(
            pinned_head[1] < today_head[1],
            "Pinned header {pinned_head:?} must appear above Today {today_head:?}"
        );
        assert!(
            pinned_head[3] >= 24.0,
            "Pinned header button must be at least 24 pt tall: {pinned_head:?}"
        );
        assert!(has_text(&rt, "Pinned"), "Pinned group header must read 'Pinned'");
        assert_eq!(t41_badge(&rt, "sec-pinned"), 2, "Pinned badge must count 2 pinned rows");

        let pinned_rows = t41_rows_under(&rt, "sec-pinned");
        assert_eq!(
            pinned_rows,
            vec![
                "sess-row-recent-pinned-3".to_string(),
                "sess-row-recent-pinned-1".to_string(),
            ],
            "Recent Pinned group must show rows in user pin order [3, 1]"
        );
        let r3 = rect_of(&rt, "sess-row-recent-pinned-3");
        let r1 = rect_of(&rt, "sess-row-recent-pinned-1");
        assert!(
            r3[1] < r1[1],
            "pinned row 3 {r3:?} must lay out above pinned row 1 {r1:?}"
        );

        // Alt+1..9 badges follow the shown pin order and match workspace shortcut order.
        let shortcuts: Vec<u64> = rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(&shortcuts[..2], &[3, 1]);
        assert_eq!(
            t123_row_alt_badge(&rt, "sess-row-recent-pinned-3").as_deref(),
            Some("1"),
            "first pinned row must carry Alt+1 badge"
        );
        assert_eq!(
            t123_row_alt_badge(&rt, "sess-row-recent-pinned-1").as_deref(),
            Some("2"),
            "second pinned row must carry Alt+2 badge"
        );

        let a11y_issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("sec-pinned"))
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "Pinned header must have zero a11y issues: {a11y_issues:?}"
        );
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "t123-x269-recent-pinned-220");

        // Clicking Pinned collapses and re-expands cleanly without a bogus Show more button.
        rt.click("sec-pinned");
        rt.frame(2.5);
        assert!(
            !has_key(&rt, "sess-row-recent-pinned-3")
                && !has_key(&rt, "sess-row-recent-pinned-1"),
            "collapsing Pinned must hide pinned rows"
        );
        assert!(
            !has_key(&rt, "more-recent"),
            "collapsing Pinned must not trigger a bogus Show more button"
        );
        rt.click("sec-pinned");
        rt.frame(3.0);
        let _ = rect_of(&rt, "sess-row-recent-pinned-3");
        let _ = rect_of(&rt, "sess-row-recent-pinned-1");
    }

    #[inline(never)]
    fn t123_pinned_order_folders() {
        let now_ms = 1_760_000_000_000u64;
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Folders;
        st.app.sessions = vec![
            t123_session(1, "Alpha pinned", "/repo/alpha", now_ms),
            t123_session(2, "Alpha unpinned", "/repo/alpha", now_ms - 60_000),
            t123_session(3, "Beta pinned", "/repo/beta", now_ms - 120_000),
            t123_session(4, "Gamma unpinned", "/repo/gamma", now_ms - 180_000),
        ];
        // Pin order: 3 (older, /repo/beta) before 1 (newer, /repo/alpha).
        st.app.set_pinned_sessions([3, 1]);
        st.app.active_session = Some(1);
        st.alt_held = true;

        let rt = run(st, (1280.0, 800.0));
        assert!(rt.duplicate_keys().is_empty(), "Folders must have no duplicate keys");

        let pinned_head = rect_of(&rt, "sec-pinned");
        let first_folder = rect_of(&rt, "sec-folder-0");
        assert!(
            pinned_head[1] < first_folder[1],
            "Pinned header {pinned_head:?} must sit above first folder header {first_folder:?}"
        );
        assert_eq!(t41_badge(&rt, "sec-pinned"), 2);

        let pinned_rows = t41_rows_under(&rt, "sec-pinned");
        assert_eq!(
            pinned_rows,
            vec![
                "sess-row-folder-pinned-3".to_string(),
                "sess-row-folder-pinned-1".to_string(),
            ],
            "Folders Pinned group must show rows in user pin order [3, 1]"
        );
        let r3 = rect_of(&rt, "sess-row-folder-pinned-3");
        let r1 = rect_of(&rt, "sess-row-folder-pinned-1");
        assert!(r3[1] < r1[1], "pinned row 3 must lay out above pinned row 1");

        assert_eq!(
            t123_row_alt_badge(&rt, "sess-row-folder-pinned-3").as_deref(),
            Some("1"),
            "first pinned folder row must carry Alt+1 badge"
        );
        assert_eq!(
            t123_row_alt_badge(&rt, "sess-row-folder-pinned-1").as_deref(),
            Some("2"),
            "second pinned folder row must carry Alt+2 badge"
        );
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "t123-x269-folders-pinned");
    }

    /// X-269: Recent and Folders show a top "Pinned" group in the person's pin order, with
    /// Alt+1..9 badges matching the shown pin order.
    #[test]
    fn t123_x269_pinned_group_first_in_pin_order() {
        t123_pinned_order_recent();
        t123_pinned_order_folders();
    }

    #[inline(never)]
    fn t123_not_repeated_recent() {
        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::{TzData, zoned_to_unix_ms};

        const MS_PER_DAY: u64 = 86_400_000;
        let tz = TzData::from_fixed_offset(0);
        let now_ms = zoned_to_unix_ms(2026, 12, 18, 12, 0, &tz).expect("noon");

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        let mut archived = t123_session(5, "Archived pin", "/repo/arch", now_ms - 10_000);
        archived.archived = Some(true);
        st.app.sessions = vec![
            t123_session(1, "Today pinned", "/repo/alpha", now_ms),
            t123_session(2, "Today unpinned", "/repo/alpha", now_ms - 60_000),
            t123_session(3, "Yesterday only pinned", "/repo/beta", now_ms - MS_PER_DAY),
            t123_session(4, "Earlier unpinned", "/repo/gamma", now_ms - 40 * MS_PER_DAY),
            archived,
        ];
        st.app.set_pinned_sessions([3, 1, 5]);
        st.app.active_session = Some(1);
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(tz);

        let mut rt = run(st, (1280.0, 800.0));
        let shown_ids = t123_all_visible_row_ids(&rt);
        assert_eq!(
            shown_ids,
            vec![3, 1, 2, 4],
            "Recent must show pinned [3, 1] first then unpinned [2, 4] with no duplicates and no archived pin"
        );
        assert!(
            !has_key(&rt, "sec-date-yesterday"),
            "Yesterday bucket emptied by Pinned must render no header"
        );
        assert_eq!(t41_badge(&rt, "sec-pinned"), 2);
        assert_eq!(t41_badge(&rt, "sec-date-today"), 1);
        assert_eq!(t41_badge(&rt, "sec-date-earlier"), 1);
        assert!(
            !has_key(&rt, "sess-row-recent-today-1")
                && !has_key(&rt, "sess-row-recent-yesterday-3"),
            "pinned sessions must not repeat in date buckets"
        );

        // When only an archived session is pinned (no visible pins), no Pinned header appears.
        rt.state.app.set_pinned_sessions([5]);
        rt.invalidate();
        rt.frame(2.5);
        assert!(
            !has_key(&rt, "sec-pinned"),
            "empty Pinned group must render no header in Recent"
        );
        assert_eq!(t41_badge(&rt, "sec-date-today"), 2);
        assert_eq!(t41_badge(&rt, "sec-date-yesterday"), 1);
    }

    #[inline(never)]
    fn t123_not_repeated_folders() {
        let now_ms = 1_760_000_000_000u64;
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Folders;

        let mut pinned_child = t123_session(6, "Pinned linked child", "/repo/shared", now_ms - 90_000);
        pinned_child.linked_from = Some(LinkRef { id: 2 });

        st.app.sessions = vec![
            t123_session(1, "Shared pinned", "/repo/shared", now_ms),
            t123_session(2, "Shared unpinned", "/repo/shared", now_ms - 60_000),
            pinned_child,
            t123_session(3, "Beta only pinned", "/repo/beta", now_ms - 120_000),
            t123_session(4, "Gamma unpinned", "/repo/gamma", now_ms - 180_000),
        ];
        st.app.set_pinned_sessions([3, 6, 1]);
        st.app.active_session = Some(1);

        let mut rt = run(st, (1280.0, 800.0));
        let shown_ids = t123_all_visible_row_ids(&rt);
        assert_eq!(
            shown_ids,
            vec![3, 6, 1, 2, 4],
            "Folders must show pinned [3, 6, 1] first then unpinned [2, 4] with no duplicates"
        );
        assert_eq!(t41_badge(&rt, "sec-pinned"), 3);
        let folder_header_labels = |rt: &Runtime<DesktopState>| -> Vec<String> {
            let els = rt.elements();
            els.iter()
                .filter(|e| {
                    !e.exiting
                        && e.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("sec-folder-"))
                })
                .filter_map(|head| {
                    let inside = format!("{}/", head.path);
                    els.iter()
                        .filter(|c| !c.exiting && c.path.starts_with(&inside))
                        .find_map(|c| {
                            let txt = c.text.as_deref()?;
                            (txt.parse::<usize>().is_err()).then(|| txt.to_string())
                        })
                })
                .collect()
        };
        assert_eq!(
            folder_header_labels(&rt),
            vec!["shared".to_string(), "gamma".to_string()],
            "folder emptied by Pinned (/repo/beta) must render no header"
        );
        assert!(
            !has_key(&rt, "sess-row-folder-1")
                && !has_key(&rt, "sess-row-folder-3")
                && !has_key(&rt, "sess-row-folder-6"),
            "pinned sessions must not repeat under folder headers"
        );
        let folder_heads: Vec<String> = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.clone())
            .filter(|k| k.starts_with("sec-folder-"))
            .collect();
        assert_eq!(folder_heads.len(), 2, "only /repo/shared and /repo/gamma remain");
        for head in &folder_heads {
            t41_assert_badge_matches_rows(&rt, head, "Folders after Pinned");
        }

        // Clearing pins removes the Pinned header and restores all folder groups.
        rt.state.app.set_pinned_sessions([]);
        rt.invalidate();
        rt.frame(2.5);
        assert!(
            !has_key(&rt, "sec-pinned"),
            "empty Pinned group must render no header in Folders"
        );
        assert!(
            folder_header_labels(&rt).iter().any(|l| l == "beta"),
            "unpinned folder header reappears once pins clear"
        );
    }

    /// X-269: pinned sessions are not repeated in date or folder groups, and empty Pinned /
    /// date / folder groups render no header.
    #[test]
    fn t123_x269_pinned_session_not_repeated() {
        t123_not_repeated_recent();
        t123_not_repeated_folders();
    }
}

/// A11Y-3 (AY-03): the group heads with an action are named keyboard buttons of at least
/// 24x24 pt: the Quiet fold, Mark all read, and the Recent date heads.
#[cfg(test)]
mod a11y3_tests {
    use pp_protocol::types::SessionListItem;
    use pp_state::SidebarTab;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use crate::app_state::DesktopState;
    use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element `{key}`"))
    }

    fn assert_head(rt: &Runtime<DesktopState>, key: &str, name: &str) {
        let e = el(rt, key);
        assert_eq!(e.role, "button", "AY-03: `{key}` must have role button");
        assert!(e.focusable, "AY-03: `{key}` must be a Tab stop");
        let got = e.accessible_name.clone().or(e.label.clone()).unwrap_or_default();
        assert_eq!(got, name, "AY-03: `{key}` name");
        assert!(
            e.rect[2] >= 23.9 && e.rect[3] >= 23.9,
            "AY-03: `{key}` hit area {:?} must be at least 24x24 pt",
            e.rect
        );
        let issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some(key))
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(issues.is_empty(), "AY-03: `{key}` must have no a11y issue: {issues:?}");
    }

    fn press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    /// Tab from the `from` element reaches `want` within a few presses.
    fn tab_reaches(rt: &mut Runtime<DesktopState>, from: &str, want: &str, clock: &mut f64) {
        let from = from.to_string();
        rt.update(move |_, tx| tx.focus(from, true));
        *clock += 0.05;
        rt.frame(*clock);
        for _ in 0..6 {
            press(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(want) {
                return;
            }
        }
        panic!(
            "AY-03: Tab must reach `{want}`; focus is on {:?}",
            rt.presented_focus_key()
        );
    }

    fn session(id: u64, title: &str, ts: u64) -> SessionListItem {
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

    #[inline(never)]
    fn priority_heads() {
        let now = 1_700_000_000_000u64;
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.active_session = None;
        st.app.pinned_sessions.clear();
        st.quiet_expanded = false;
        st.app.sessions = vec![
            session(601, "Unread result", now - 1_000),
            session(602, "Read result", now - 2_000),
            session(603, "Read older", now - 3_000),
        ];
        st.app.seen_at.clear();
        st.app.seen_at.insert(602, now);
        st.app.seen_at.insert(603, now);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        let mut rt = run(st);

        assert_head(&rt, "sec-ready-mark-all-read", "Mark all read");
        assert_head(&rt, "sec-quiet-toggle", "Quiet 2");
        assert_eq!(el(&rt, "sec-quiet-toggle").expanded, Some(false));

        let mut clock = 2.5;
        tab_reaches(&mut rt, "sess-main-ready-601", "sec-quiet-toggle", &mut clock);
        press(&mut rt, Key::Enter, &mut clock);
        assert!(rt.state.quiet_expanded, "Return on the Quiet head opens Quiet");
        assert_eq!(el(&rt, "sec-quiet-toggle").expanded, Some(true));
        press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(!rt.state.quiet_expanded, "Space on the Quiet head folds Quiet");

        tab_reaches(&mut rt, "sec-ready-mark-all-read", "sess-main-ready-601", &mut clock);
        rt.update(|_, tx| tx.focus("sec-ready-mark-all-read", true));
        clock += 0.05;
        rt.frame(clock);
        press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(rt.state.app.ready_to_read_count(), 0, "Return on Mark all read reads all");
        assert_eq!(rt.state.app.active_session, None, "a group head opens no session");
    }

    #[inline(never)]
    fn recent_date_heads() {
        use crate::ui::boards::SessionIndexState;
        use crate::worker::cmd_schedules::{TzData, zoned_to_unix_ms};

        let tz = TzData::from_fixed_offset(0);
        let now = zoned_to_unix_ms(2026, 12, 17, 20, 0, &tz).expect("20:00");
        let yesterday = zoned_to_unix_ms(2026, 12, 16, 10, 0, &tz).expect("yesterday");
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.app.pinned_sessions.clear();
        st.app.sessions = vec![
            session(1, "Tonight", now),
            session(2, "Also tonight", now - 60_000),
            session(3, "Yesterday", yesterday),
        ];
        st.app.active_session = Some(1);
        st.session_index
            .get_or_insert_with(SessionIndexState::new_boxed)
            .test_tz = Some(tz);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        let mut rt = run(st);

        assert_head(&rt, "sec-date-today", "TODAY 2");
        assert_head(&rt, "sec-date-yesterday", "YESTERDAY 1");
        assert_eq!(el(&rt, "sec-date-today").expanded, Some(true));

        let mut clock = 2.5;
        tab_reaches(&mut rt, "sess-main-recent-today-2", "sec-date-yesterday", &mut clock);
        press(&mut rt, Key::Enter, &mut clock);
        assert!(
            rt.state.app.expanded_groups.contains("sb-bucket:yesterday"),
            "Return on a date head folds it"
        );
        assert_eq!(el(&rt, "sec-date-yesterday").expanded, Some(false));
        press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(
            !rt.state.app.expanded_groups.contains("sb-bucket:yesterday"),
            "Space on a folded date head opens it"
        );
        assert_eq!(rt.state.app.active_session, Some(1), "a date head opens no session");
    }

    #[test]
    fn a11y3_group_heads_are_tab_stops() {
        priority_heads();
        recent_date_heads();
        for (view, size) in [
            (View::Home, (1280.0, 800.0)),
            (View::Home, (800.0, 600.0)),
            (View::Session, (1280.0, 800.0)),
        ] {
            let got = measure_prefixes(view, size, &["sec-"]);
            assert_eq!(got, Counts::default(), "AY-03: {view:?} {size:?} group head counts");
        }
    }
}

/// A11Y-21 (X-300): Working, Ready to read, and folder heads fold as on the web; Needs you and
/// Archived stay not foldable.
#[cfg(test)]
mod a11y21_tests {
    use pp_protocol::types::{SessionApprovalBrief, SessionListItem};
    use pp_state::SidebarTab;
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && color_close(*color, ring_color)
            )
        })
    }

    fn press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn tab_until_key(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
    ) -> Option<usize> {
        for step in 1..=400 {
            press(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target_key) {
                eprintln!("A11Y-21 tab_until({target_key}): reached in {step} steps");
                return Some(step);
            }
        }
        eprintln!("A11Y-21 tab_until({target_key}): not reached in 400 steps");
        None
    }

    fn assert_foldable_head(
        rt: &Runtime<DesktopState>,
        key: &str,
        expected_name: &str,
        expected_expanded: bool,
        failures: &mut Vec<String>,
    ) {
        let Some(e) = find_el(rt, key) else {
            failures.push(format!("X-300: `{key}` did not render"));
            return;
        };
        if e.role != "button" {
            failures.push(format!("X-300: `{key}` must have role `button`, got {:?}", e.role));
        }
        if !e.focusable {
            failures.push(format!("X-300: `{key}` must be focusable (Tab stop)"));
        }
        let name = e.accessible_name.or(e.label).unwrap_or_default();
        if name != expected_name {
            failures.push(format!(
                "X-300: `{key}` name must be {expected_name:?}, got {name:?}"
            ));
        }
        if e.expanded != Some(expected_expanded) {
            failures.push(format!(
                "X-300: `{key}` expanded must be Some({expected_expanded}), got {:?}",
                e.expanded
            ));
        }
        if e.rect[2] < 23.9 || e.rect[3] < 23.9 {
            failures.push(format!(
                "X-300: `{key}` rect {:.1}x{:.1} is smaller than 24x24 pt",
                e.rect[2], e.rect[3]
            ));
        }
        for issue in rt.a11y_audit() {
            if issue.key.as_deref() == Some(key) {
                failures.push(format!(
                    "X-300: `{key}` a11y audit issue {:?}: {}",
                    issue.rule, issue.detail
                ));
            }
        }
    }

    fn base_session(id: u64, title: &str, cwd: &str, ts: u64) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(title.into()),
            cwd: cwd.into(),
            created_at: ts - 500,
            updated_at: ts,
            ended_at: Some(ts),
            ..SessionListItem::default()
        }
    }

    #[inline(never)]
    fn check_priority_ready_and_working_fold() -> Vec<String> {
        let mut failures = Vec::new();
        let now = 1_700_000_000_000u64;
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.active_session = None;
        st.app.pinned_sessions.clear();
        st.quiet_expanded = false;

        let mut needs = base_session(701, "Needs approval", "/work/alpha", now - 1_000);
        needs.waiting = true;
        needs.ended_at = None;
        needs.approval = Some(SessionApprovalBrief {
            id: "appr-701".into(),
            conversation_id: 701,
            tool: "bash".into(),
            subject: "ls".into(),
            reason: "Needs approval".into(),
            requested_by: None,
            form: None,
            at: now - 1_000,
            count: 1,
        });
        let ready1 = base_session(702, "Ready one", "/work/alpha", now - 2_000);
        let ready2 = base_session(703, "Ready two", "/work/alpha", now - 3_000);
        let mut working = base_session(704, "Working one", "/work/beta", now - 4_000);
        working.busy = true;
        working.ended_at = None;
        let quiet = base_session(705, "Quiet one", "/work/beta", now - 5_000);

        st.app.sessions = vec![needs, ready1, ready2, working, quiet];
        st.app.seen_at.clear();
        st.app.seen_at.insert(705, now);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.5;

        // Ready to read head and separate Mark all read button.
        assert_foldable_head(&rt, "sec-ready", "Ready to read 2", true, &mut failures);
        let mark_all = find_el(&rt, "sec-ready-mark-all-read");
        if mark_all.as_ref().map(|e| e.role) != Some("button") {
            failures.push("X-300: `sec-ready-mark-all-read` must remain a separate button".into());
        }
        if !has_key(&rt, "sess-row-ready-702") || !has_key(&rt, "sess-row-ready-703") {
            failures.push("X-300: Ready rows must be visible before folding".into());
        }

        if tab_until_key(&mut rt, "sec-ready", &mut clock).is_none() {
            failures.push("X-300: Tab did not reach `sec-ready`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("X-300: focused `sec-ready` must paint kit focus ring".into());
            }
            press(&mut rt, Key::Enter, &mut clock);
            if has_key(&rt, "sess-row-ready-702") || has_key(&rt, "sess-row-ready-703") {
                failures.push("X-300: Return on `sec-ready` must hide Ready rows".into());
            }
            assert_foldable_head(&rt, "sec-ready", "Ready to read 2", false, &mut failures);
            if !has_key(&rt, "sec-ready-mark-all-read") {
                failures.push(
                    "X-300: `sec-ready-mark-all-read` must stay present while Ready is folded"
                        .into(),
                );
            }
            press(&mut rt, Key::Enter, &mut clock);
            if !has_key(&rt, "sess-row-ready-702") || !has_key(&rt, "sess-row-ready-703") {
                failures.push("X-300: second Return on `sec-ready` must unfold Ready rows".into());
            }
            assert_foldable_head(&rt, "sec-ready", "Ready to read 2", true, &mut failures);
            press(&mut rt, Key::Text(" ".into()), &mut clock);
            if has_key(&rt, "sess-row-ready-702") {
                failures.push("X-300: Space on `sec-ready` must fold Ready rows".into());
            }
            press(&mut rt, Key::Text(" ".into()), &mut clock);
            if !has_key(&rt, "sess-row-ready-702") {
                failures.push("X-300: Space on folded `sec-ready` must unfold Ready rows".into());
            }
        }

        // Working head.
        assert_foldable_head(&rt, "sec-working", "Working 1", true, &mut failures);
        if !has_key(&rt, "sess-row-working-704") {
            failures.push("X-300: Working row must be visible before folding".into());
        }
        if tab_until_key(&mut rt, "sec-working", &mut clock).is_none() {
            failures.push("X-300: Tab did not reach `sec-working`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("X-300: focused `sec-working` must paint kit focus ring".into());
            }
            press(&mut rt, Key::Enter, &mut clock);
            if has_key(&rt, "sess-row-working-704") {
                failures.push("X-300: Return on `sec-working` must hide Working rows".into());
            }
            assert_foldable_head(&rt, "sec-working", "Working 1", false, &mut failures);
            press(&mut rt, Key::Enter, &mut clock);
            if !has_key(&rt, "sess-row-working-704") {
                failures.push("X-300: second Return on `sec-working` must unfold Working rows".into());
            }
            assert_foldable_head(&rt, "sec-working", "Working 1", true, &mut failures);
            press(&mut rt, Key::Text(" ".into()), &mut clock);
            if has_key(&rt, "sess-row-working-704") {
                failures.push("X-300: Space on `sec-working` must fold Working rows".into());
            }
            press(&mut rt, Key::Text(" ".into()), &mut clock);
            if !has_key(&rt, "sess-row-working-704") {
                failures.push("X-300: Space on folded `sec-working` must unfold Working rows".into());
            }
        }

        assert_no_horizontal_overflow(&rt, "sidebar-panel", "a11y21-priority-heads");
        failures
    }

    #[inline(never)]
    fn check_folder_heads_fold() -> Vec<String> {
        let mut failures = Vec::new();
        let now = 1_700_000_000_000u64;
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Folders;
        st.app.active_session = None;
        st.app.pinned_sessions.clear();
        st.sidebar_pane.set_width(220.0);
        st.app.sessions = vec![
            base_session(801, "Alpha one", "/work/alpha-very-long-workspace-name", now - 1_000),
            base_session(802, "Alpha two", "/work/alpha-very-long-workspace-name", now - 2_000),
            base_session(803, "Beta one", "/work/beta", now - 3_000),
        ];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (900.0, 700.0));
        let mut clock = 2.5;

        assert_foldable_head(
            &rt,
            "sec-folder-0",
            "alpha-very-long-workspace-name 2",
            true,
            &mut failures,
        );
        assert_foldable_head(&rt, "sec-folder-1", "beta 1", true, &mut failures);
        if !has_key(&rt, "sess-row-folder-801")
            || !has_key(&rt, "sess-row-folder-802")
            || !has_key(&rt, "sess-row-folder-803")
        {
            failures.push("X-300: folder rows must be visible before folding".into());
        }

        if tab_until_key(&mut rt, "sec-folder-0", &mut clock).is_none() {
            failures.push("X-300: Tab did not reach `sec-folder-0`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("X-300: focused `sec-folder-0` must paint kit focus ring".into());
            }
            press(&mut rt, Key::Enter, &mut clock);
            if has_key(&rt, "sess-row-folder-801") || has_key(&rt, "sess-row-folder-802") {
                failures.push("X-300: Return on `sec-folder-0` must hide its rows".into());
            }
            if !has_key(&rt, "sess-row-folder-803") {
                failures.push("X-300: folding `sec-folder-0` must keep `sec-folder-1` rows visible".into());
            }
            if has_key(&rt, "more-folders") {
                failures.push("X-300: folding a folder must not render a bogus Show more button".into());
            }
            assert_foldable_head(
                &rt,
                "sec-folder-0",
                "alpha-very-long-workspace-name 2",
                false,
                &mut failures,
            );
            press(&mut rt, Key::Enter, &mut clock);
            if !has_key(&rt, "sess-row-folder-801") || !has_key(&rt, "sess-row-folder-802") {
                failures.push("X-300: second Return on `sec-folder-0` must unfold its rows".into());
            }
            assert_foldable_head(
                &rt,
                "sec-folder-0",
                "alpha-very-long-workspace-name 2",
                true,
                &mut failures,
            );
            press(&mut rt, Key::Text(" ".into()), &mut clock);
            if has_key(&rt, "sess-row-folder-801") {
                failures.push("X-300: Space on `sec-folder-0` must fold its rows".into());
            }
            press(&mut rt, Key::Text(" ".into()), &mut clock);
            if !has_key(&rt, "sess-row-folder-801") {
                failures.push("X-300: Space on folded `sec-folder-0` must unfold its rows".into());
            }
        }

        assert_no_horizontal_overflow(&rt, "sidebar-panel", "a11y21-folder-heads-220");
        failures
    }

    /// X-300: Working, Ready to read, and folder heads fold and unfold on Return/Space like the
    /// web, hiding their rows and flipping `expanded`.
    #[test]
    fn a11y21_x300_working_ready_folder_heads_fold_like_web() {
        let mut failures = Vec::new();
        failures.extend(check_priority_ready_and_working_fold());
        failures.extend(check_folder_heads_fold());
        assert!(
            failures.is_empty(),
            "A11Y-21 X-300 foldable heads failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }

    #[inline(never)]
    fn check_needs_you_and_archived_not_foldable() -> Vec<String> {
        let mut failures = Vec::new();
        let now = 1_700_000_000_000u64;
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.active_session = None;
        st.app.pinned_sessions.clear();

        let mut needs = base_session(901, "Needs approval", "/work/alpha", now - 1_000);
        needs.waiting = true;
        needs.ended_at = None;
        needs.approval = Some(SessionApprovalBrief {
            id: "appr-901".into(),
            conversation_id: 901,
            tool: "bash".into(),
            subject: "ls".into(),
            reason: "Needs approval".into(),
            requested_by: None,
            form: None,
            at: now - 1_000,
            count: 1,
        });
        let mut archived = base_session(902, "Archived item", "/work/alpha", now - 2_000);
        archived.archived = Some(true);
        st.app.sessions = vec![needs, archived];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = run(st, (1280.0, 800.0));
        if let Some(e) = find_el(&rt, "sec-needs-you") {
            if e.role == "button" {
                failures.push("X-300: `sec-needs-you` must not have role `button`".into());
            }
            if e.focusable {
                failures.push("X-300: `sec-needs-you` must not be focusable".into());
            }
            if e.expanded.is_some() {
                failures.push(format!(
                    "X-300: `sec-needs-you` must not have `expanded`, got {:?}",
                    e.expanded
                ));
            }
        } else {
            failures.push("X-300: `sec-needs-you` did not render".into());
        }
        rt.click("sec-needs-you");
        rt.frame(2.5);
        if !has_key(&rt, "sess-row-needs-901") {
            failures.push("X-300: clicking `sec-needs-you` must not hide its rows".into());
        }
        if !rt.state.app.expanded_groups.is_empty() {
            failures.push("X-300: clicking `sec-needs-you` must not mutate expanded_groups".into());
        }

        rt.click("sidebar-tab-Archived");
        rt.frame(3.0);
        if let Some(e) = find_el(&rt, "sec-archived") {
            if e.role == "button" {
                failures.push("X-300: `sec-archived` must not have role `button`".into());
            }
            if e.focusable {
                failures.push("X-300: `sec-archived` must not be focusable".into());
            }
            if e.expanded.is_some() {
                failures.push(format!(
                    "X-300: `sec-archived` must not have `expanded`, got {:?}",
                    e.expanded
                ));
            }
        } else {
            failures.push("X-300: `sec-archived` did not render".into());
        }
        rt.click("sec-archived");
        rt.frame(3.5);
        if !has_key(&rt, "sess-row-archived-902") {
            failures.push("X-300: clicking `sec-archived` must not hide its rows".into());
        }
        if !rt.state.app.expanded_groups.is_empty() {
            failures.push("X-300: clicking `sec-archived` must not mutate expanded_groups".into());
        }

        failures
    }

    /// X-300: Needs you and Archived stay not foldable.
    #[test]
    fn a11y21_x300_needs_you_and_archived_do_not_fold() {
        let failures = check_needs_you_and_archived_not_foldable();
        assert!(
            failures.is_empty(),
            "A11Y-21 X-300 non-foldable heads failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }
}
