use pp_protocol::types::SessionListItem;

use crate::priority::{Priority, Slot};
use crate::state::{AppState, SidebarTab};

/// Priority-grouped session buckets for the Priority sidebar tab & Home view.
#[derive(Debug, Default)]
pub struct PriorityBuckets<'a> {
    pub needs_you: Vec<&'a SessionListItem>,
    pub ready_to_read: Vec<&'a SessionListItem>,
    pub working: Vec<&'a SessionListItem>,
    pub quiet: Vec<&'a SessionListItem>,
}

fn session_matches_query(session: &SessionListItem, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if session
        .display_title()
        .to_ascii_lowercase()
        .contains(query_lower)
    {
        return true;
    }
    if session.cwd.to_ascii_lowercase().contains(query_lower) {
        return true;
    }
    if session
        .model
        .as_deref()
        .is_some_and(|m| m.to_ascii_lowercase().contains(query_lower))
    {
        return true;
    }
    if session
        .worktree
        .as_ref()
        .is_some_and(|w| w.branch.to_ascii_lowercase().contains(query_lower))
    {
        return true;
    }
    if session
        .step
        .as_ref()
        .is_some_and(|st| st.text.to_ascii_lowercase().contains(query_lower))
    {
        return true;
    }
    if format!("#{}", session.id).contains(query_lower) {
        return true;
    }
    false
}

/// Filters sessions according to the active `sidebar_tab` (archived vs non-archived)
/// and `sidebar_search`, sorted by most recent activity first.
pub fn filter_sessions(state: &AppState) -> Vec<&SessionListItem> {
    let want_archived = state.sidebar_tab == SidebarTab::Archived;
    let query_lower = state.sidebar_search.trim().to_ascii_lowercase();

    let mut list: Vec<&SessionListItem> = state
        .sessions
        .iter()
        .filter(|s| s.is_archived() == want_archived && session_matches_query(s, &query_lower))
        .collect();

    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    list
}

/// Groups non-archived sessions (respecting `sidebar_search`) into the four Pi Pocket
/// priority buckets: `needs_you`, `ready_to_read`, `working`, and `quiet`. Each session goes to
/// its `Priority::slot_of` slot (web `slotOf`), the same rule as the badge counts.
pub fn group_sessions_priority(state: &AppState) -> PriorityBuckets<'_> {
    let query_lower = state.sidebar_search.trim().to_ascii_lowercase();
    let priority = Priority::new(state);
    let mut buckets = PriorityBuckets::default();

    for session in &state.sessions {
        if session.is_archived() || !session_matches_query(session, &query_lower) {
            continue;
        }
        match priority.slot_of(session) {
            Slot::Needs => buckets.needs_you.push(session),
            Slot::Ready => buckets.ready_to_read.push(session),
            Slot::Working => buckets.working.push(session),
            Slot::Quiet => buckets.quiet.push(session),
        }
    }

    let sort_desc = |v: &mut Vec<&SessionListItem>| {
        v.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.cmp(&a.id))
        });
    };

    sort_desc(&mut buckets.needs_you);
    buckets
        .needs_you
        .sort_by(|a, b| priority.need_order(a, b));
    sort_desc(&mut buckets.ready_to_read);
    sort_desc(&mut buckets.working);
    sort_desc(&mut buckets.quiet);

    buckets
}
