use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{DateBucket, FamilyIndex, at_work, date_bucket};
use pp_state::{
    Priority, SidebarTab, Slot, filter_sessions, folder_color_hex, group_sessions_priority,
};
use rune::{Cursor, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;

use super::row::render_session_row_with_priority;
use super::{
    matches_tag_filter, render_date_bucket_header, render_empty_list, render_section_header,
    render_show_more_btn,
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
}

thread_local! {
    static PRIORITY_HOLD: RefCell<PriorityHold> = RefCell::new(PriorityHold::default());
    static UNDO_MARK_READ: RefCell<Vec<SeenBefore>> = const { RefCell::new(Vec::new()) };
}

/// Whether a bulk "Mark all read" Undo snapshot is currently available.
#[allow(dead_code)]
pub(crate) fn has_undo_mark_read() -> bool {
    UNDO_MARK_READ.with(|cell| !cell.borrow().is_empty())
}

/// Clears any stored "Mark all read" Undo snapshot (called when its notice is dismissed).
#[allow(dead_code)]
pub(crate) fn clear_undo_mark_read() {
    UNDO_MARK_READ.with(|cell| cell.borrow_mut().clear());
}

/// Restores seen marks changed by the last "Mark all read", leaving alone any session whose
/// seen mark moved forward since then (web `restoreSeen`). Returns how many sessions were
/// restored.
#[allow(dead_code)]
pub(crate) fn undo_mark_all_read(st: &mut DesktopState) -> usize {
    let entries = UNDO_MARK_READ.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    let mut restored = 0usize;
    for entry in entries {
        let current = st.app.seen_at.get(&entry.id).copied().unwrap_or(0);
        if current == entry.written_seen {
            match entry.prev_seen {
                Some(prev) => {
                    st.app.seen_at.insert(entry.id, prev);
                }
                None => {
                    st.app.seen_at.remove(&entry.id);
                }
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
fn mark_group_all_read(st: &mut DesktopState, ids: &[ConversationId]) {
    if ids.is_empty() {
        return;
    }
    let mut snapshots = Vec::with_capacity(ids.len());
    let mut marked = 0usize;
    for &id in ids {
        let prev_seen = st.app.seen_at.get(&id).copied();
        st.maybe_mark_seen(id);
        let written_seen = st.app.seen_at.get(&id).copied().unwrap_or(0);
        if written_seen > prev_seen.unwrap_or(0) {
            snapshots.push(SeenBefore {
                id,
                prev_seen,
                written_seen,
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

/// Filters `items` to top-level rows, folding linked children consistently across Priority,
/// Recent, and Folders.
///
/// A linked child is omitted at top level (and revealed inline when its parent is expanded) when:
/// - we are not searching or filtering by tags,
/// - its parent is non-archived and present in `items`, and
/// - it is not the active session hidden inside a collapsed parent.
fn fold_linked_children<'a>(
    items: Vec<&'a SessionListItem>,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &'a SessionListItem>,
    s: &DesktopState,
    searching: bool,
    filtering_tags: bool,
) -> Vec<&'a SessionListItem> {
    if searching || filtering_tags {
        return items;
    }
    let in_scope: HashSet<ConversationId> = items.iter().map(|sess| sess.id).collect();
    items
        .into_iter()
        .filter(|sess| {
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

fn sort_bucket_desc(list: &mut [&SessionListItem]) {
    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| b.id.cmp(&a.id))
    });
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
            hold.slot = open_id.and_then(|id| hold.slots_shown.get(&id).copied());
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
            let cur_slot = if needs_you.iter().any(|x| x.id == oid) {
                Some(Slot::Needs)
            } else if ready_to_read.iter().any(|x| x.id == oid) {
                Some(Slot::Ready)
            } else if working.iter().any(|x| x.id == oid) {
                Some(Slot::Working)
            } else if quiet.iter().any(|x| x.id == oid) {
                Some(Slot::Quiet)
            } else {
                None
            };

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
    unread_ids: Vec<ConversationId>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let mut bar = row()
        .key("sec-ready")
        .w_full()
        .px(6.0)
        .pt(6.0)
        .pb(2.0)
        .gap(6.0)
        .items_center()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.ok))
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
        );

    if !unread_ids.is_empty() {
        bar = bar.child(
            el().key("sec-ready-mark-all-read")
                .h(24.0)
                .px(6.0)
                .center()
                .radius(t.r_row)
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .label("Mark all read")
                .help("Mark all sessions in Ready to read as read")
                .on_press(move |st: &mut DesktopState| {
                    mark_group_all_read(st, &unread_ids);
                })
                .child(
                    text("Mark all read")
                        .font(TextStyle::new(10.5, 520.0).lh(13.0))
                        .color(t.muted),
                ),
        );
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
) -> El {
    // Scrollable session list
    let mut list_inner = col()
        .key("sidebar-grouped-list")
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(2.5);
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

                if !needs_you.is_empty() {
                    let needs_count = needs_you.len();
                    let needs_rows = fold_linked_children(
                        needs_you,
                        &family,
                        &by_id,
                        s,
                        searching,
                        filtering_tags,
                    );
                    list_inner = list_inner.child(render_section_header(
                        "sec-needs-you".to_string(),
                        "Needs you",
                        needs_count,
                        t.warn,
                        Some(t.warn),
                        t,
                        k,
                    ));
                    for sess in needs_rows.iter().take(s.sidebar_limit) {
                        list_inner = list_inner.child(render_session_row_with_priority(
                            s, sess, &priority, &family, &by_id, ref_now_ms, "needs", true, false,
                            true, false, t, k,
                        ));
                    }
                }
                if !ready_to_read.is_empty() {
                    let ready_count = ready_to_read.len();
                    let unread_ids: Vec<ConversationId> = ready_to_read
                        .iter()
                        .filter(|sess| priority.unread(sess))
                        .map(|sess| sess.id)
                        .collect();
                    let ready_rows = fold_linked_children(
                        ready_to_read,
                        &family,
                        &by_id,
                        s,
                        searching,
                        filtering_tags,
                    );
                    list_inner = list_inner.child(render_ready_section_header(
                        ready_count,
                        unread_ids,
                        t,
                        k,
                    ));
                    let shown = ready_rows.len().min(s.sidebar_limit);
                    for sess in ready_rows.iter().take(shown) {
                        list_inner = list_inner.child(render_session_row_with_priority(
                            s, sess, &priority, &family, &by_id, ref_now_ms, "ready", false, false,
                            true, false, t, k,
                        ));
                    }
                    if ready_rows.len() > shown {
                        list_inner = list_inner.child(render_show_more_btn(
                            "more-ready",
                            ready_rows.len() - shown,
                            t,
                            k,
                        ));
                    }
                }
                if !working.is_empty() {
                    let working_count = working.len();
                    let working_rows = fold_linked_children(
                        working,
                        &family,
                        &by_id,
                        s,
                        searching,
                        filtering_tags,
                    );
                    list_inner = list_inner.child(render_section_header(
                        "sec-working".to_string(),
                        "Working",
                        working_count,
                        t.brand,
                        Some(t.brand),
                        t,
                        k,
                    ));
                    for sess in working_rows.iter().take(s.sidebar_limit) {
                        list_inner = list_inner.child(render_session_row_with_priority(
                            s, sess, &priority, &family, &by_id, ref_now_ms, "working", false,
                            false, true, false, t, k,
                        ));
                    }
                }
                if !quiet.is_empty() {
                    let quiet_count = quiet.len();
                    let quiet_open =
                        s.quiet_expanded || searching || filtering_tags || !has_active_above;
                    let active_in_folded_quiet = if !quiet_open {
                        s.app
                            .active_session
                            .and_then(|aid| quiet.iter().copied().find(|sess| sess.id == aid))
                    } else {
                        None
                    };
                    let quiet_rows = fold_linked_children(
                        quiet,
                        &family,
                        &by_id,
                        s,
                        searching,
                        filtering_tags,
                    );
                    if let Some(active_sess) = active_in_folded_quiet {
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
                            true,
                            false,
                            t,
                            k,
                        ));
                    }
                    let quiet_chevron = if quiet_open {
                        &icons::CHEVRON_DOWN
                    } else {
                        &icons::CHEVRON_RIGHT
                    };
                    list_inner = list_inner.child(
                        row()
                            .key("sec-quiet-toggle")
                            .w_full()
                            .px(6.0)
                            .pt(6.0)
                            .pb(2.0)
                            .gap(5.0)
                            .items_center()
                            .cursor(Cursor::Pointer)
                            .radius(t.r_row)
                            .hover_fill(t.card)
                            .hit()
                            .on_press(|st: &mut DesktopState| {
                                st.quiet_expanded = !st.quiet_expanded;
                            })
                            .child(icons::svg(quiet_chevron, 12.0, t.faint))
                            .child(
                                text("Quiet")
                                    .font(k.ty.small_medium)
                                    .color(t.muted)
                                    .truncate()
                                    .shrink()
                                    .min_w(0.0),
                            )
                            .child(
                                el().px(5.0)
                                    .py(1.0)
                                    .radius(t.r_pill)
                                    .fill(t.well)
                                    .child(
                                        text(quiet_count.to_string())
                                            .font(TextStyle::new(10.0, 520.0).mono().lh(12.0))
                                            .color(t.muted),
                                    ),
                            ),
                    );
                    if quiet_open {
                        let shown = quiet_rows.len().min(s.sidebar_limit);
                        for sess in quiet_rows.iter().take(shown) {
                            list_inner = list_inner.child(render_session_row_with_priority(
                                s, sess, &priority, &family, &by_id, ref_now_ms, "quiet", false,
                                false, true, false, t, k,
                            ));
                        }
                        if quiet_rows.len() > shown {
                            list_inner = list_inner.child(render_show_more_btn(
                                "more-quiet",
                                quiet_rows.len() - shown,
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
                .filter(|sess| {
                    if s.recent_filter_pinned {
                        s.app.pinned_sessions.contains(&sess.id) || at_work(sess)
                    } else {
                        true
                    }
                })
                .collect();
            let filtered =
                fold_linked_children(matching, &family, &by_id, s, searching, filtering_tags);

            if filtered.is_empty() {
                list_inner = list_inner.child(render_empty_list(
                    if s.recent_filter_pinned {
                        "No pinned or working sessions"
                    } else {
                        "No matching sessions"
                    },
                    t,
                    k,
                ));
            } else {
                let mut today: Vec<&SessionListItem> = Vec::new();
                let mut yesterday: Vec<&SessionListItem> = Vec::new();
                let mut this_week: Vec<&SessionListItem> = Vec::new();
                let mut older: Vec<&SessionListItem> = Vec::new();

                for sess in &filtered {
                    match date_bucket(sess.updated_at, ref_now_ms) {
                        DateBucket::Today => today.push(sess),
                        DateBucket::Yesterday => yesterday.push(sess),
                        DateBucket::ThisWeek => this_week.push(sess),
                        DateBucket::Older => older.push(sess),
                    }
                }

                let total_filtered = filtered.len();
                let mut rendered = 0usize;

                let bucket_defs: &[(DateBucket, &str, Vec<&SessionListItem>)] = &[
                    (DateBucket::Today, "today", today),
                    (DateBucket::Yesterday, "yesterday", yesterday),
                    (DateBucket::ThisWeek, "this-week", this_week),
                    (DateBucket::Older, "older", older),
                ];

                for (bucket, bucket_id, items) in bucket_defs {
                    if items.is_empty() {
                        continue;
                    }
                    let collapse_key = format!("sb-bucket:{bucket_id}");
                    let is_open =
                        searching || filtering_tags || !s.app.expanded_groups.contains(&collapse_key);

                    list_inner = list_inner.child(render_date_bucket_header(
                        *bucket,
                        items.len(),
                        is_open,
                        t,
                    ));

                    if is_open {
                        for sess in items {
                            if rendered >= s.sidebar_limit {
                                break;
                            }
                            rendered += 1;
                            list_inner = list_inner.child(render_session_row_with_priority(
                                s,
                                sess,
                                &priority,
                                &family,
                                &by_id,
                                ref_now_ms,
                                &format!("recent-{bucket_id}"),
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

                if total_filtered > rendered {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-recent",
                        total_filtered - rendered,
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
                let folded_groups: Vec<(String, String, usize, Vec<&SessionListItem>)> = groups
                    .into_iter()
                    .map(|(cwd, base, items)| {
                        let group_count = items.len();
                        let rows = fold_linked_children(
                            items,
                            &family,
                            &by_id,
                            s,
                            searching,
                            filtering_tags,
                        );
                        (cwd, base, group_count, rows)
                    })
                    .collect();
                let total_rows: usize = folded_groups.iter().map(|(_, _, _, rows)| rows.len()).sum();
                let mut rendered = 0usize;
                for (g_idx, (cwd, base, group_count, rows)) in folded_groups.into_iter().enumerate() {
                    if rendered >= s.sidebar_limit {
                        break;
                    }
                    let dot = color_u32(folder_color_hex(&cwd));
                    let label = if base.is_empty() {
                        "Workspace".to_string()
                    } else {
                        base
                    };
                    list_inner = list_inner.child(render_section_header(
                        format!("sec-folder-{g_idx}"),
                        &label,
                        group_count,
                        t.text,
                        Some(dot),
                        t,
                        k,
                    ));
                    for sess in rows {
                        if rendered >= s.sidebar_limit {
                            break;
                        }
                        rendered += 1;
                        list_inner = list_inner.child(render_session_row_with_priority(
                            s, sess, &priority, &family, &by_id, ref_now_ms, "folder", false,
                            false, true, false, t, k,
                        ));
                    }
                }
                if total_rows > rendered {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-folders",
                        total_rows - rendered,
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

    list_inner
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
        s105.cwd = "/mnt/games/Development/a-very-long-workspace-folder-name".into();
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

        // Priority: 107 folds under 106 (both Quiet); 108 stays visible in Needs you.
        st.app.sidebar_tab = SidebarTab::Priority;
        let mut rt = run(st, (1280.0, 800.0));
        let _ = rect_of(&rt, "sess-row-quiet-106");
        assert!(
            !has_key(&rt, "sess-row-quiet-107"),
            "Priority must fold linked child 107 under parent 106 when collapsed"
        );
        let _ = rect_of(&rt, "sess-row-needs-108");

        // Expand 106 in Priority -> 107 appears inline under 106.
        rt.click("sess-fam-pill-quiet-106");
        rt.frame(2.5);
        let _ = rect_of(&rt, "sess-row-quiet-kid-106-107");

        // Collapse 106 again, check Recent and Folders fold 107 identically.
        rt.click("sess-fam-pill-quiet-106");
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

    /// T-05 follow-up: the active indicator bar in `row.rs` must have a `.key(...)` so switching
    /// active sessions does not trigger Rune's unkeyed sibling shift warning.
    #[test]
    fn b226c_t05_active_bar_has_key() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Priority;
        let active_id = st.app.active_session.expect("active demo session");

        let rt = run(st, (1280.0, 800.0));
        let key = format!("sess-active-bar-needs-{active_id}");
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
            cwd: "/mnt/games/Development/pi-pocket-rune".into(),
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
            cwd: "/mnt/games/Development/pi-pocket-rune".into(),
            created_at: newest - 2_000,
            updated_at: newest - 2_000,
            archived: Some(true),
            ..SessionListItem::default()
        });

        let mut rt = run(st, (1280.0, 800.0));
        for key in [
            "sess-active-bar-needs-101",
            "sess-pin-needs-101",
            "sess-branch-ico-needs-101",
            "sess-branch-needs-101",
            "sess-age-needs-101",
            "sess-approval-needs-101-",
            "sess-failed-needs-108",
            "sess-step-working-102",
            "sess-fam-att-working-102",
            "sess-unread-dot-ready-104",
        ] {
            let found = rt.elements().iter().any(|e| {
                !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with(key))
            });
            assert!(
                found,
                "SA-04(b): conditional row child key prefix `{key}` must be present"
            );
        }

        // Switch to Recent, expand 102, and switch active session to its linked child 108.
        rt.click("sidebar-tab-Recent");
        rt.frame(2.5);
        rt.click("sess-fam-pill-recent-today-102");
        rt.frame(3.0);
        rt.click("sess-main-recent-today-kid-102-108");
        rt.frame(3.5);
        let _ = rect_of(&rt, "sess-active-bar-recent-today-kid-102-108");

        // Switch to Archived and activate archived session 109.
        rt.click("sidebar-tab-Archived");
        rt.frame(4.0);
        rt.click("sess-main-archived-109");
        rt.frame(4.5);
        let _ = rect_of(&rt, "sess-active-bar-archived-109");
    }
}
