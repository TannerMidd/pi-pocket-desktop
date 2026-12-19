use pp_protocol::types::SessionListItem;

use crate::paths::short_path;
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

fn session_matches_query(state: &AppState, session: &SessionListItem, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if session.display_title().to_lowercase().contains(query_lower) {
        return true;
    }
    if session.cwd.to_lowercase().contains(query_lower) {
        return true;
    }
    if short_path(&session.cwd, state.server_meta.home.as_deref())
        .to_lowercase()
        .contains(query_lower)
    {
        return true;
    }
    if session
        .model
        .as_deref()
        .is_some_and(|m| m.to_lowercase().contains(query_lower))
    {
        return true;
    }
    if session
        .worktree
        .as_ref()
        .is_some_and(|w| w.branch.to_lowercase().contains(query_lower))
    {
        return true;
    }
    if session
        .step
        .as_ref()
        .is_some_and(|st| st.text.to_lowercase().contains(query_lower))
    {
        return true;
    }
    if format!("#{}", session.id).contains(query_lower) {
        return true;
    }
    if let Some(tags) = state.session_tags.get(&session.id) {
        let stripped = query_lower.strip_prefix('#').filter(|rest| !rest.is_empty());
        if tags.iter().any(|tag| {
            let tag_lower = tag.to_lowercase();
            tag_lower.contains(query_lower) || stripped.is_some_and(|rest| tag_lower.contains(rest))
        }) {
            return true;
        }
    }
    false
}

/// Filters sessions according to the active `sidebar_tab` (archived vs non-archived)
/// and `sidebar_search`, sorted by most recent activity first.
pub fn filter_sessions(state: &AppState) -> Vec<&SessionListItem> {
    let want_archived = state.sidebar_tab == SidebarTab::Archived;
    let query_lower = state.sidebar_search.trim().to_lowercase();

    let mut list: Vec<&SessionListItem> = state
        .sessions
        .iter()
        .filter(|s| s.is_archived() == want_archived && session_matches_query(state, s, &query_lower))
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
    let query_lower = state.sidebar_search.trim().to_lowercase();
    let priority = Priority::new(state);
    let mut buckets = PriorityBuckets::default();

    for session in &state.sessions {
        if session.is_archived() || !session_matches_query(state, session, &query_lower) {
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

#[cfg(test)]
mod tests {
    use pp_protocol::types::SessionListItem;

    use super::{filter_sessions, group_sessions_priority};
    use crate::state::AppState;

    fn make_session(id: u64, title: &str, cwd: &str, model: Option<&str>) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(title.to_string()),
            cwd: cwd.to_string(),
            model: model.map(str::to_string),
            updated_at: 1_000 + id,
            ..SessionListItem::default()
        }
    }

    fn filtered_ids(state: &AppState) -> Vec<u64> {
        filter_sessions(state).into_iter().map(|s| s.id).collect()
    }

    fn priority_ids(state: &AppState) -> Vec<u64> {
        let b = group_sessions_priority(state);
        b.needs_you
            .into_iter()
            .chain(b.ready_to_read)
            .chain(b.working)
            .chain(b.quiet)
            .map(|s| s.id)
            .collect()
    }

    #[test]
    fn b226b_p001_search_matches_id_short_path_and_tag() {
        let mut state = AppState::default();
        state.server_meta.home = Some("/home/owner".to_string());
        state.sessions = vec![
            make_session(
                42,
                "Release checklist",
                "/home/owner/projects/alpha",
                Some("claude-sonnet"),
            ),
            make_session(
                99,
                "Sandbox work",
                "gondolin://devbox/workspace/api",
                Some("gpt-5"),
            ),
            make_session(105, "Other task", "/srv/other", None),
        ];
        state
            .session_tags
            .insert(42, vec!["polish".to_string(), "urgent".to_string()]);
        state.session_tags.insert(99, vec!["sandbox-tag".to_string()]);

        // Session ID match (bare number and with #)
        state.sidebar_search = "42".to_string();
        assert_eq!(filtered_ids(&state), vec![42], "matches bare session id");
        assert_eq!(priority_ids(&state), vec![42], "priority matches bare session id");

        state.sidebar_search = "#99".to_string();
        assert_eq!(filtered_ids(&state), vec![99], "matches #id");

        // Short path match (~/...)
        state.sidebar_search = "~/projects/alpha".to_string();
        assert_eq!(
            filtered_ids(&state),
            vec![42],
            "P-001: search must match short path ~/projects/alpha"
        );
        assert_eq!(
            priority_ids(&state),
            vec![42],
            "P-001: priority search must match short path ~/projects/alpha"
        );

        // Sandbox short path match (devbox/workspace)
        state.sidebar_search = "devbox/workspace".to_string();
        assert_eq!(
            filtered_ids(&state),
            vec![99],
            "P-001: search must match sandbox short path"
        );

        // Tag word match (case-insensitive, with or without #)
        state.sidebar_search = "URGENT".to_string();
        assert_eq!(
            filtered_ids(&state),
            vec![42],
            "P-001: search must match tag words"
        );
        assert_eq!(
            priority_ids(&state),
            vec![42],
            "P-001: priority search must match tag words"
        );

        state.sidebar_search = "#sandbox-tag".to_string();
        assert_eq!(
            filtered_ids(&state),
            vec![99],
            "P-001: search must match #tag word"
        );
    }
}
