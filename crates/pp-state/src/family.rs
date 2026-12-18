use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, SessionListItem};

use crate::paths::short_path;
use crate::priority::Priority;
use crate::state::AppState;

/// Number of session rows per page on the Session Index page (matches web `PAGE_SIZE = 12`).
pub const INDEX_PAGE_SIZE: usize = 12;

/// Scope of the Session Index page (`/s/index/<scope>` in `web/family-route.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IndexScope {
    #[default]
    All,
    Work,
    Attention,
    Family(ConversationId),
}

impl IndexScope {
    /// Parses a web scope string (`"all"`, `"work"`, `"attention"`, or numeric conversation id).
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "all" | "" => Self::All,
            "work" => Self::Work,
            "attention" => Self::Attention,
            other => other
                .parse::<ConversationId>()
                .ok()
                .filter(|&id| id > 0)
                .map_or(Self::All, Self::Family),
        }
    }

    /// Stable slug matching the web route `/s/index/<scope>`.
    pub fn slug(self) -> String {
        match self {
            Self::All => "all".to_string(),
            Self::Work => "work".to_string(),
            Self::Attention => "attention".to_string(),
            Self::Family(id) => id.to_string(),
        }
    }

    /// Eyebrow text above the page heading (`web/sessions.js:3647`).
    pub fn eyebrow(self) -> &'static str {
        match self {
            Self::Family(_) => "Linked sessions",
            Self::All | Self::Work | Self::Attention => "Session index",
        }
    }

    /// Main heading for the scope (`web/sessions.js:3584-3591`).
    pub fn title(self, family_root_title: Option<&str>) -> String {
        match self {
            Self::All => "Find any session".to_string(),
            Self::Work => "Pinned & working".to_string(),
            Self::Attention => "Needs attention".to_string(),
            Self::Family(_) => family_root_title.unwrap_or("Linked sessions").to_string(),
        }
    }

    /// Default sort order when entering this scope (`web/family-route.js:17`).
    pub fn default_sort(self) -> IndexSort {
        match self {
            Self::Attention => IndexSort::Priority,
            Self::All | Self::Work | Self::Family(_) => IndexSort::Newest,
        }
    }
}

/// Filter select options on the Session Index page (`web/sessions.js:3784-3790`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IndexFilter {
    #[default]
    All,
    Attention,
    Working,
    Pinned,
    Archived,
}

impl IndexFilter {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Attention,
        Self::Working,
        Self::Pinned,
        Self::Archived,
    ];

    pub fn from_str_value(raw: &str) -> Self {
        match raw.trim() {
            "attention" => Self::Attention,
            "working" => Self::Working,
            "pinned" => Self::Pinned,
            "archived" => Self::Archived,
            _ => Self::All,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Attention => "attention",
            Self::Working => "working",
            Self::Pinned => "pinned",
            Self::Archived => "archived",
        }
    }

    /// Option label matching `web/sessions.js:3785-3789`.
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Not archived",
            Self::Attention => "Needs attention",
            Self::Working => "Working",
            Self::Pinned => "Pinned",
            Self::Archived => "Archived",
        }
    }
}

/// Sort select options on the Session Index page (`web/sessions.js:3797-3802`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IndexSort {
    #[default]
    Newest,
    Oldest,
    Priority,
}

impl IndexSort {
    /// Available sort choices for `scope` (`Priority order` is offered on the `attention` scope).
    pub fn available_for(scope: IndexScope) -> &'static [Self] {
        match scope {
            IndexScope::Attention => &[Self::Priority, Self::Newest, Self::Oldest],
            IndexScope::All | IndexScope::Work | IndexScope::Family(_) => {
                &[Self::Newest, Self::Oldest]
            }
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Newest => "new",
            Self::Oldest => "old",
            Self::Priority => "priority",
        }
    }

    /// Option label matching `web/sessions.js:3799-3801`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Priority => "Priority order",
            Self::Newest => "Newest first",
            Self::Oldest => "Oldest first",
        }
    }
}

/// Per-filter result counts within the active scope (ignoring the active filter itself).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexFilterCounts {
    pub all: usize,
    pub attention: usize,
    pub working: usize,
    pub pinned: usize,
    pub archived: usize,
}

impl IndexFilterCounts {
    pub fn for_filter(self, filter: IndexFilter) -> usize {
        match filter {
            IndexFilter::All => self.all,
            IndexFilter::Attention => self.attention,
            IndexFilter::Working => self.working,
            IndexFilter::Pinned => self.pinned,
            IndexFilter::Archived => self.archived,
        }
    }
}

/// Top-level session counts for the scope switcher pills.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexScopeCounts {
    pub all: usize,
    pub work: usize,
    pub attention: usize,
}

/// Computed page of sessions for the Session Index board (`web/sessions.js:2274-2344`).
#[derive(Debug)]
pub struct SessionIndexPage<'a> {
    pub rows: Vec<&'a SessionListItem>,
    pub total: usize,
    pub page: usize,
    pub total_pages: usize,
    pub start_idx: usize,
    pub end_idx: usize,
    pub filter_counts: IndexFilterCounts,
}

/// Attention counters rolled up across a session's non-archived descendants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FamilyAttention {
    pub waiting: usize,
    pub failed: usize,
}

/// Five calendar recency buckets relative to local midnight (`web/sessions.js:278-306`, ST-20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalDateBucket {
    Today,
    Yesterday,
    ThisWeek,
    ThisMonth,
    Earlier,
}

impl LocalDateBucket {
    pub const ALL: &'static [Self] = &[
        Self::Today,
        Self::Yesterday,
        Self::ThisWeek,
        Self::ThisMonth,
        Self::Earlier,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::ThisWeek => "this-week",
            Self::ThisMonth => "this-month",
            Self::Earlier => "earlier",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::ThisWeek => "This week",
            Self::ThisMonth => "This month",
            Self::Earlier => "Earlier",
        }
    }

    pub fn heading(self) -> &'static str {
        match self {
            Self::Today => "TODAY",
            Self::Yesterday => "YESTERDAY",
            Self::ThisWeek => "THIS WEEK",
            Self::ThisMonth => "THIS MONTH",
            Self::Earlier => "EARLIER",
        }
    }
}

/// Legacy 4-bucket UTC recency enum kept until unowned sidebar callers migrate to
/// [`LocalDateBucket`] + [`date_bucket_local`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DateBucket {
    Today,
    Yesterday,
    ThisWeek,
    Older,
}

impl DateBucket {
    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::ThisWeek => "This week",
            Self::Older => "Older",
        }
    }
}

/// Indexed node for one session in a [`FamilyIndex`].
#[derive(Debug, Clone)]
pub struct FamilyNode {
    pub id: ConversationId,
    pub title: String,
    pub archived: bool,
    pub parent: Option<ConversationId>,
    pub children: Vec<ConversationId>,
    pub start: usize,
    pub end: usize,
    pub active_kids: usize,
}

/// Cycle-safe parent/children index over linked sessions (matching Pi Pocket's `session-tree.js`).
#[derive(Debug, Clone, Default)]
pub struct FamilyIndex {
    pub nodes: HashMap<ConversationId, FamilyNode>,
    pub roots: Vec<ConversationId>,
    pub order: Vec<ConversationId>,
    attention: HashMap<ConversationId, FamilyAttention>,
}

impl FamilyIndex {
    /// Builds a cycle-safe family tree index from `sessions` using `linked_from`.
    pub fn build(sessions: &[SessionListItem]) -> Self {
        let mut nodes: HashMap<ConversationId, FamilyNode> = HashMap::with_capacity(sessions.len());
        let mut by_id: HashMap<ConversationId, &SessionListItem> =
            HashMap::with_capacity(sessions.len());
        let mut insertion_order: Vec<ConversationId> = Vec::with_capacity(sessions.len());

        for session in sessions {
            if by_id.insert(session.id, session).is_none() {
                insertion_order.push(session.id);
                nodes.insert(
                    session.id,
                    FamilyNode {
                        id: session.id,
                        title: session
                            .title
                            .as_deref()
                            .filter(|t| !t.trim().is_empty())
                            .unwrap_or("New session")
                            .to_string(),
                        archived: session.is_archived(),
                        parent: None,
                        children: Vec::new(),
                        start: 0,
                        end: 0,
                        active_kids: 0,
                    },
                );
            }
        }

        // Attach raw parent links only when the parent exists in this list.
        for &id in &insertion_order {
            if let Some(parent_id) = by_id[&id].linked_from.as_ref().map(|r| r.id)
                && nodes.contains_key(&parent_id)
                && let Some(node) = nodes.get_mut(&id)
            {
                node.parent = Some(parent_id);
            }
        }

        // Break cycles: cut one edge per cycle while visiting each chain at most once.
        let mut done: HashSet<ConversationId> = HashSet::with_capacity(nodes.len());
        for &first in &insertion_order {
            let mut path: HashSet<ConversationId> = HashSet::new();
            let mut cursor = Some(first);
            while let Some(cur) = cursor {
                if done.contains(&cur) {
                    break;
                }
                if path.contains(&cur) {
                    if let Some(node) = nodes.get_mut(&cur) {
                        node.parent = None;
                    }
                    break;
                }
                path.insert(cur);
                cursor = nodes.get(&cur).and_then(|n| n.parent);
            }
            done.extend(path);
        }

        // Populate roots and children lists in stable input order.
        let mut roots = Vec::new();
        for &id in &insertion_order {
            let parent = nodes[&id].parent;
            if let Some(pid) = parent {
                if let Some(pnode) = nodes.get_mut(&pid) {
                    pnode.children.push(id);
                }
            } else {
                roots.push(id);
            }
        }

        // Iterative DFS preorder traversal to assign [start, end) ranges.
        let mut order: Vec<ConversationId> = Vec::with_capacity(nodes.len());
        let mut stack: Vec<ConversationId> = roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let start = order.len();
            if let Some(node) = nodes.get_mut(&id) {
                node.start = start;
            }
            order.push(id);
            if let Some(node) = nodes.get(&id) {
                for &child in node.children.iter().rev() {
                    stack.push(child);
                }
            }
        }

        // Bottom-up pass: compute subtree `end`, `active_kids`, and descendant `attention`.
        let mut attention: HashMap<ConversationId, FamilyAttention> = HashMap::new();
        for i in (0..order.len()).rev() {
            let id = order[i];
            let end = nodes[&id]
                .children
                .last()
                .and_then(|cid| nodes.get(cid))
                .map(|c| c.end)
                .unwrap_or(i + 1);
            if let Some(node) = nodes.get_mut(&id) {
                node.end = end;
            }

            let parent = nodes[&id].parent;
            let self_active = usize::from(!nodes[&id].archived);
            let self_kids = nodes[&id].active_kids;

            if let Some(pid) = parent {
                if let Some(pnode) = nodes.get_mut(&pid) {
                    pnode.active_kids += self_kids + self_active;
                }

                let kid_att = attention.get(&id).copied().unwrap_or_default();
                let sess = by_id[&id];
                let (self_waiting, self_failed) = if sess.is_archived() {
                    (0, 0)
                } else {
                    let w = usize::from(sess.approval.is_some() || sess.waiting);
                    let f = usize::from(sess.is_failed() || sess.has_failed_agents());
                    (w, f)
                };
                let entry = attention.entry(pid).or_default();
                entry.waiting += kid_att.waiting + self_waiting;
                entry.failed += kid_att.failed + self_failed;
            }
        }

        Self {
            nodes,
            roots,
            order,
            attention,
        }
    }

    /// Direct parent of `id`, if present in this session list.
    pub fn parent_of(&self, id: ConversationId) -> Option<ConversationId> {
        self.nodes.get(&id).and_then(|n| n.parent)
    }

    /// Direct children of `id`.
    pub fn children_of(&self, id: ConversationId) -> &[ConversationId] {
        self.nodes
            .get(&id)
            .map(|n| n.children.as_slice())
            .unwrap_or(&[])
    }

    /// Total number of non-archived descendants under `id`.
    pub fn active_kids(&self, id: ConversationId) -> usize {
        self.nodes.get(&id).map_or(0, |n| n.active_kids)
    }

    /// Rolled-up waiting/failed descendant counts for `id`.
    pub fn family_attention(&self, id: ConversationId) -> FamilyAttention {
        self.attention.get(&id).copied().unwrap_or_default()
    }

    /// Returns `true` if `candidate` is a strict descendant of `lead`.
    pub fn belongs_to(&self, candidate: ConversationId, lead: ConversationId) -> bool {
        let (Some(c), Some(l)) = (self.nodes.get(&candidate), self.nodes.get(&lead)) else {
            return false;
        };
        c.start > l.start && c.start < l.end
    }

    /// Ancestor breadcrumb path for `id` (up to 4 ancestor titles joined with `" › "`,
    /// prefixed with `"… › "` when deeper than 4 levels).
    pub fn breadcrumb(&self, id: ConversationId) -> String {
        let mut names: Vec<&str> = Vec::new();
        let mut cursor = self.nodes.get(&id).and_then(|n| n.parent);
        while let Some(pid) = cursor {
            if names.len() >= 4 {
                break;
            }
            if let Some(pnode) = self.nodes.get(&pid) {
                names.push(pnode.title.as_str());
                cursor = pnode.parent;
            } else {
                cursor = None;
            }
        }
        names.reverse();
        if cursor.is_some() {
            let mut out = Vec::with_capacity(names.len() + 1);
            out.push("…");
            out.extend(names);
            out.join(" › ")
        } else {
            names.join(" › ")
        }
    }
    /// Returns all session ids whose ancestor's title contains `needle_lower` (web `ancestorMatches`).
    pub fn ancestor_matches(&self, needle_lower: &str) -> HashSet<ConversationId> {
        let mut matched = HashSet::new();
        if needle_lower.is_empty() {
            return matched;
        }
        for &id in &self.order {
            if let Some(pid) = self.nodes.get(&id).and_then(|n| n.parent) {
                let parent_hit = matched.contains(&pid)
                    || self
                        .nodes
                        .get(&pid)
                        .is_some_and(|p| p.title.to_lowercase().contains(needle_lower));
                if parent_hit {
                    matched.insert(id);
                }
            }
        }
        matched
    }
}

/// Returns `true` if `session` is currently active (busy, rate-limited, running/waiting subagents,
/// or running background commands), matching Pi Pocket's `atWork(session)`.
pub fn at_work(session: &SessionListItem) -> bool {
    let sub_active = session.subagents.as_ref().map_or(0, |counts| {
        counts.get("working").copied().unwrap_or(0) + counts.get("waiting").copied().unwrap_or(0)
    });
    session.busy
        || session.limited.is_some()
        || sub_active > 0
        || session.background.unwrap_or(0) > 0
}

/// Counts non-archived sessions across the three global scopes (`all`, `work`, `attention`).
pub fn index_scope_counts(state: &AppState, priority: &Priority<'_>) -> IndexScopeCounts {
    let mut counts = IndexScopeCounts::default();
    for s in &state.sessions {
        if s.is_archived() {
            continue;
        }
        counts.all += 1;
        if state.pinned_sessions.contains(&s.id) || at_work(s) {
            counts.work += 1;
        }
        if priority.need_of(s).is_some() {
            counts.attention += 1;
        }
    }
    counts
}

fn matches_index_needle(
    session: &SessionListItem,
    needle_lower: &str,
    home: Option<&str>,
    tags: Option<&Vec<String>>,
) -> bool {
    if session.id.to_string().contains(needle_lower) {
        return true;
    }
    if session.display_title().to_lowercase().contains(needle_lower) {
        return true;
    }
    if session.cwd.to_lowercase().contains(needle_lower) {
        return true;
    }
    if let Some(h) = home
        && short_path(&session.cwd, Some(h))
            .to_lowercase()
            .contains(needle_lower)
    {
        return true;
    }
    if session
        .model
        .as_deref()
        .is_some_and(|m| m.to_lowercase().contains(needle_lower))
    {
        return true;
    }
    if let Some(tag_list) = tags
        && tag_list
            .iter()
            .any(|tag| tag.to_lowercase().contains(needle_lower))
    {
        return true;
    }
    false
}

/// Filters, sorts, and paginates sessions for the Session Index page (`/s/index/<scope>`),
/// matching `web/sessions.js:2274-2344`.
#[allow(clippy::too_many_arguments)]
pub fn query_session_index<'a>(
    state: &'a AppState,
    family: &FamilyIndex,
    priority: &Priority<'a>,
    scope: IndexScope,
    filter: IndexFilter,
    sort: IndexSort,
    query: &str,
    requested_page: usize,
) -> SessionIndexPage<'a> {
    let needle = query.trim().to_lowercase();
    let ancestry = if needle.is_empty() {
        HashSet::new()
    } else {
        family.ancestor_matches(&needle)
    };
    let home = state.server_meta.home.as_deref();
    let want_archived = matches!(filter, IndexFilter::Archived);

    let is_work = |s: &SessionListItem| {
        !s.is_archived() && (state.pinned_sessions.contains(&s.id) || at_work(s))
    };
    let is_needs = |s: &SessionListItem| !s.is_archived() && priority.need_of(s).is_some();

    let in_scope = |s: &SessionListItem| match scope {
        IndexScope::All => true,
        IndexScope::Work => is_work(s),
        IndexScope::Attention => is_needs(s),
        IndexScope::Family(lead) => family.belongs_to(s.id, lead),
    };

    let matches_query = |s: &SessionListItem| {
        needle.is_empty()
            || ancestry.contains(&s.id)
            || matches_index_needle(s, &needle, home, state.session_tags.get(&s.id))
    };

    let mut filter_counts = IndexFilterCounts::default();
    let mut shown: Vec<&'a SessionListItem> = Vec::new();

    for s in &state.sessions {
        if !in_scope(s) || !matches_query(s) {
            continue;
        }

        if s.is_archived() {
            filter_counts.archived += 1;
        } else {
            filter_counts.all += 1;
            if is_needs(s) {
                filter_counts.attention += 1;
            }
            if at_work(s) {
                filter_counts.working += 1;
            }
            if state.pinned_sessions.contains(&s.id) {
                filter_counts.pinned += 1;
            }
        }

        if s.is_archived() != want_archived {
            continue;
        }

        let passes_filter = match filter {
            IndexFilter::All => true,
            IndexFilter::Archived => s.is_archived(),
            IndexFilter::Pinned => state.pinned_sessions.contains(&s.id),
            IndexFilter::Working => at_work(s),
            IndexFilter::Attention => is_needs(s),
        };
        if passes_filter {
            shown.push(s);
        }
    }

    match sort {
        IndexSort::Priority if scope == IndexScope::Attention => {
            shown.sort_by(|a, b| priority.need_order(a, b));
        }
        IndexSort::Oldest => {
            shown.sort_by(|a, b| a.updated_at.cmp(&b.updated_at).then_with(|| a.id.cmp(&b.id)));
        }
        IndexSort::Newest | IndexSort::Priority => {
            shown.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        }
    }

    let total = shown.len();
    let total_pages = total.div_ceil(INDEX_PAGE_SIZE).max(1);
    let page = requested_page.min(total_pages - 1);
    let start_idx = page * INDEX_PAGE_SIZE;
    let end_idx = (start_idx + INDEX_PAGE_SIZE).min(total);
    let rows = if start_idx < total {
        shown[start_idx..end_idx].to_vec()
    } else {
        Vec::new()
    };

    SessionIndexPage {
        rows,
        total,
        page,
        total_pages,
        start_idx,
        end_idx,
        filter_counts,
    }
}

const MS_PER_DAY: u64 = 86_400_000;

/// Classifies `updated_at_ms` relative to local midnight (`today_start_ms`, in Unix ms)
/// into the five web recency buckets: Today, Yesterday, This week, This month, Earlier
/// (`web/sessions.js:288-306`, ST-20).
pub fn date_bucket_local(updated_at_ms: u64, today_start_ms: u64) -> LocalDateBucket {
    let ms = i128::from(updated_at_ms);
    let start = i128::from(today_start_ms);
    let day = i128::from(MS_PER_DAY);

    if ms >= start {
        LocalDateBucket::Today
    } else if ms >= start - day {
        LocalDateBucket::Yesterday
    } else if ms >= start - 6 * day {
        LocalDateBucket::ThisWeek
    } else if ms >= start - 29 * day {
        LocalDateBucket::ThisMonth
    } else {
        LocalDateBucket::Earlier
    }
}

/// Classifies `updated_at_ms` relative to `now_ms` into Today, Yesterday, ThisWeek, or Older
/// using UTC day boundaries.
pub fn date_bucket(updated_at_ms: u64, now_ms: u64) -> DateBucket {
    let today_day = now_ms / MS_PER_DAY;
    let item_day = updated_at_ms / MS_PER_DAY;

    if item_day >= today_day {
        DateBucket::Today
    } else if today_day - item_day == 1 {
        DateBucket::Yesterday
    } else if today_day - item_day < 7 {
        DateBucket::ThisWeek
    } else {
        DateBucket::Older
    }
}

/// Formats an elapsed timestamp as a compact human-readable relative age:
/// `"now"`, `"2m"`, `"3h"`, `"2d"`, `"1w"`.
pub fn relative_age(ts_ms: u64, now_ms: u64) -> String {
    if ts_ms >= now_ms {
        return "now".to_string();
    }
    let diff_secs = (now_ms - ts_ms) / 1000;
    if diff_secs < 60 {
        "now".to_string()
    } else if diff_secs < 3600 {
        format!("{}m", diff_secs / 60)
    } else if diff_secs < 86_400 {
        format!("{}h", diff_secs / 3600)
    } else if diff_secs < 7 * 86_400 {
        format!("{}d", diff_secs / 86_400)
    } else {
        format!("{}w", diff_secs / (7 * 86_400))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::{LinkRef, SessionApprovalBrief};

    fn make_session(id: ConversationId, title: &str, parent: Option<ConversationId>) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(title.into()),
            linked_from: parent.map(|pid| LinkRef { id: pid }),
            ..SessionListItem::default()
        }
    }

    #[test]
    fn nested_tree_active_kids_attention_and_breadcrumb() {
        let mut child_wait = make_session(2, "Worker A", Some(1));
        child_wait.waiting = true;
        child_wait.approval = Some(SessionApprovalBrief {
            id: "a1".into(),
            conversation_id: 2,
            tool: "bash".into(),
            subject: "cargo build".into(),
            reason: "check".into(),
            requested_by: None,
            form: None,
            at: 100,
            count: 1,
        });

        let mut grand_fail = make_session(3, "Sub-worker", Some(2));
        grand_fail.failed = Some(true);

        let mut archived_kid = make_session(4, "Old worker", Some(1));
        archived_kid.archived = Some(true);
        archived_kid.failed = Some(true);

        let sessions = vec![
            make_session(1, "Lead", None),
            child_wait,
            grand_fail,
            archived_kid,
        ];

        let idx = FamilyIndex::build(&sessions);
        assert_eq!(idx.roots, vec![1]);
        assert_eq!(idx.children_of(1), &[2, 4]);
        assert_eq!(idx.active_kids(1), 2); // 2 + 3 (4 is archived)
        assert_eq!(idx.active_kids(2), 1); // 3
        assert!(idx.belongs_to(3, 1));
        assert!(idx.belongs_to(3, 2));
        assert!(!idx.belongs_to(1, 3));

        assert_eq!(
            idx.family_attention(1),
            FamilyAttention {
                waiting: 1,
                failed: 1
            }
        );
        assert_eq!(
            idx.family_attention(2),
            FamilyAttention {
                waiting: 0,
                failed: 1
            }
        );
        assert_eq!(idx.breadcrumb(1), "");
        assert_eq!(idx.breadcrumb(2), "Lead");
        assert_eq!(idx.breadcrumb(3), "Lead › Worker A");
    }

    #[test]
    fn deep_breadcrumb_truncates_with_ellipsis() {
        let sessions = vec![
            make_session(1, "Root", None),
            make_session(2, "L1", Some(1)),
            make_session(3, "L2", Some(2)),
            make_session(4, "L3", Some(3)),
            make_session(5, "L4", Some(4)),
            make_session(6, "Leaf", Some(5)),
        ];
        let idx = FamilyIndex::build(&sessions);
        assert_eq!(idx.breadcrumb(6), "… › L1 › L2 › L3 › L4");
    }

    #[test]
    fn cycle_safety_breaks_self_and_mutual_cycles() {
        let sessions = vec![
            make_session(1, "Self", Some(1)),
            make_session(2, "A", Some(3)),
            make_session(3, "B", Some(2)),
            make_session(4, "Child of B", Some(3)),
        ];
        let idx = FamilyIndex::build(&sessions);
        assert_eq!(idx.nodes.len(), 4);
        assert_eq!(idx.order.len(), 4);
        assert!(idx.parent_of(1).is_none());
        // Exactly one of (2, 3) had its parent cut to break the cycle.
        assert!(idx.parent_of(2).is_none() || idx.parent_of(3).is_none());
        assert_eq!(idx.parent_of(4), Some(3));
        // Breadcrumb terminates without infinite loop.
        let _ = idx.breadcrumb(4);
    }

    #[test]
    fn at_work_detects_busy_limited_subagents_and_background() {
        let mut s = make_session(1, "Idle", None);
        assert!(!at_work(&s));

        s.busy = true;
        assert!(at_work(&s));
        s.busy = false;

        s.limited = Some(999);
        assert!(at_work(&s));
        s.limited = None;

        s.background = Some(1);
        assert!(at_work(&s));
        s.background = None;

        let mut subs = HashMap::new();
        subs.insert("waiting".to_string(), 1);
        s.subagents = Some(subs);
        assert!(at_work(&s));
    }

    #[test]
    fn date_buckets_and_relative_age() {
        let day100 = 100 * MS_PER_DAY + 12 * 3_600_000; // Noon on day 100
        assert_eq!(date_bucket(day100, day100), DateBucket::Today);
        assert_eq!(date_bucket(day100 - 3_600_000, day100), DateBucket::Today);
        assert_eq!(date_bucket(day100 - MS_PER_DAY, day100), DateBucket::Yesterday);
        assert_eq!(date_bucket(day100 - 3 * MS_PER_DAY, day100), DateBucket::ThisWeek);
        assert_eq!(date_bucket(day100 - 6 * MS_PER_DAY, day100), DateBucket::ThisWeek);
        assert_eq!(date_bucket(day100 - 7 * MS_PER_DAY, day100), DateBucket::Older);

        let now = 1_700_000_000_000u64;
        assert_eq!(relative_age(now, now), "now");
        assert_eq!(relative_age(now - 30_000, now), "now");
        assert_eq!(relative_age(now - 120_000, now), "2m");
        assert_eq!(relative_age(now - 3 * 3_600_000, now), "3h");
        assert_eq!(relative_age(now - 2 * MS_PER_DAY, now), "2d");
        assert_eq!(relative_age(now - 9 * MS_PER_DAY, now), "1w");
        assert_eq!(relative_age(now + 5_000, now), "now");
    }

    #[test]
    fn b326g_p004_filter_pinned_shows_only_pinned() {
        let mut state = AppState::default();
        let mut s1 = make_session(1, "Pinned idle", None);
        s1.updated_at = 1_000;
        let mut s2 = make_session(2, "Unpinned working", None);
        s2.updated_at = 2_000;
        s2.busy = true;
        let mut s3 = make_session(3, "Pinned archived", None);
        s3.updated_at = 3_000;
        s3.archived = Some(true);
        let mut s4 = make_session(4, "Pinned active", None);
        s4.updated_at = 4_000;
        state.sessions = vec![s1, s2, s3, s4];
        state.pinned_sessions.insert(1);
        state.pinned_sessions.insert(3);
        state.pinned_sessions.insert(4);

        let family = FamilyIndex::build(&state.sessions);
        let priority = Priority::at(&state, 10_000);
        let page = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::All,
            IndexFilter::Pinned,
            IndexSort::Newest,
            "",
            0,
        );

        let ids: Vec<ConversationId> = page.rows.iter().map(|s| s.id).collect();
        assert_eq!(
            ids,
            vec![4, 1],
            "Pinned filter must show only non-archived pinned sessions newest first"
        );
        assert_eq!(page.total, 2);
        assert_eq!(page.filter_counts.pinned, 2);
        assert_eq!(page.filter_counts.archived, 1);
    }

    #[test]
    fn b326g_p004_sort_oldest_reverses() {
        let mut state = AppState::default();
        let mut s1 = make_session(10, "First", None);
        s1.updated_at = 1_000;
        let mut s2 = make_session(20, "Second", None);
        s2.updated_at = 2_000;
        let mut s3 = make_session(30, "Third", None);
        s3.updated_at = 3_000;
        state.sessions = vec![s2, s3, s1];

        let family = FamilyIndex::build(&state.sessions);
        let priority = Priority::at(&state, 10_000);

        let newest = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::All,
            IndexFilter::All,
            IndexSort::Newest,
            "",
            0,
        );
        let oldest = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::All,
            IndexFilter::All,
            IndexSort::Oldest,
            "",
            0,
        );

        let newest_ids: Vec<ConversationId> = newest.rows.iter().map(|s| s.id).collect();
        let oldest_ids: Vec<ConversationId> = oldest.rows.iter().map(|s| s.id).collect();
        assert_eq!(newest_ids, vec![30, 20, 10]);
        assert_eq!(oldest_ids, vec![10, 20, 30]);
    }

    #[test]
    fn b326g_p004_scopes_all_work_attention_and_family() {
        let mut state = AppState::default();
        let mut lead = make_session(1, "Lead session", None);
        lead.updated_at = 500;
        let mut kid_working = make_session(2, "Worker child", Some(1));
        kid_working.updated_at = 600;
        kid_working.busy = true;
        let mut kid_ask = make_session(3, "Waiting child", Some(1));
        kid_ask.updated_at = 700;
        kid_ask.waiting = true;
        kid_ask.approval = Some(SessionApprovalBrief {
            id: "a1".into(),
            conversation_id: 3,
            tool: "bash".into(),
            subject: "cargo test".into(),
            reason: "run".into(),
            requested_by: None,
            form: None,
            at: 200,
            count: 1,
        });
        let mut pinned_other = make_session(4, "Pinned outside family", None);
        pinned_other.updated_at = 800;
        let mut failed_other = make_session(5, "Failed run", None);
        failed_other.updated_at = 900;
        failed_other.failed = Some(true);
        failed_other.ended_at = Some(900);
        let mut archived_kid = make_session(6, "Archived child", Some(1));
        archived_kid.updated_at = 1_000;
        archived_kid.archived = Some(true);

        state.sessions = vec![lead, kid_working, kid_ask, pinned_other, failed_other, archived_kid];
        state.pinned_sessions.insert(4);

        let family = FamilyIndex::build(&state.sessions);
        let priority = Priority::at(&state, 2_000);

        let counts = index_scope_counts(&state, &priority);
        assert_eq!(counts.all, 5);
        assert_eq!(counts.work, 2, "pinned (4) + working (2)");
        assert_eq!(counts.attention, 2, "waiting (3) + unseen failed (5)");

        let work = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::Work,
            IndexFilter::All,
            IndexSort::Newest,
            "",
            0,
        );
        assert_eq!(
            work.rows.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![4, 2]
        );

        // Attention scope defaults to Priority order: Ask (3) before Failed (5) even though 5 is newer.
        let att = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::Attention,
            IndexFilter::All,
            IndexScope::Attention.default_sort(),
            "",
            0,
        );
        assert_eq!(
            att.rows.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![3, 5]
        );

        // Family scope includes only strict descendants of 1.
        let fam_active = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::Family(1),
            IndexFilter::All,
            IndexSort::Newest,
            "",
            0,
        );
        assert_eq!(
            fam_active.rows.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![3, 2]
        );
        let fam_archived = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::Family(1),
            IndexFilter::Archived,
            IndexSort::Newest,
            "",
            0,
        );
        assert_eq!(
            fam_archived.rows.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![6]
        );
    }

    #[test]
    fn b326g_p004_pagination_uses_web_page_size_12() {
        let mut state = AppState::default();
        for i in 1..=15u64 {
            let mut s = make_session(i, &format!("Session {i}"), None);
            s.updated_at = i * 100;
            state.sessions.push(s);
        }

        let family = FamilyIndex::build(&state.sessions);
        let priority = Priority::at(&state, 10_000);

        let p0 = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::All,
            IndexFilter::All,
            IndexSort::Newest,
            "",
            0,
        );
        assert_eq!(INDEX_PAGE_SIZE, 12);
        assert_eq!(p0.total, 15);
        assert_eq!(p0.total_pages, 2);
        assert_eq!(p0.page, 0);
        assert_eq!(p0.start_idx, 0);
        assert_eq!(p0.end_idx, 12);
        assert_eq!(p0.rows.len(), 12);
        assert_eq!(p0.rows.first().unwrap().id, 15);
        assert_eq!(p0.rows.last().unwrap().id, 4);

        let p1 = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::All,
            IndexFilter::All,
            IndexSort::Newest,
            "",
            1,
        );
        assert_eq!(p1.page, 1);
        assert_eq!(p1.start_idx, 12);
        assert_eq!(p1.end_idx, 15);
        assert_eq!(
            p1.rows.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![3, 2, 1]
        );

        // Out-of-range page clamps to the last page.
        let p9 = query_session_index(
            &state,
            &family,
            &priority,
            IndexScope::All,
            IndexFilter::All,
            IndexSort::Newest,
            "",
            9,
        );
        assert_eq!(p9.page, 1);
    }

    #[test]
    fn b326g_st20_five_local_midnight_buckets() {
        // Local midnight at day 100 + 6h UTC (e.g. UTC-6 midnight).
        let today_start = 100 * MS_PER_DAY + 6 * 3_600_000;
        assert_eq!(
            date_bucket_local(today_start, today_start),
            LocalDateBucket::Today
        );
        assert_eq!(
            date_bucket_local(today_start + 3_600_000, today_start),
            LocalDateBucket::Today
        );
        assert_eq!(
            date_bucket_local(today_start - 1, today_start),
            LocalDateBucket::Yesterday
        );
        assert_eq!(
            date_bucket_local(today_start - MS_PER_DAY, today_start),
            LocalDateBucket::Yesterday
        );
        assert_eq!(
            date_bucket_local(today_start - MS_PER_DAY - 1, today_start),
            LocalDateBucket::ThisWeek
        );
        assert_eq!(
            date_bucket_local(today_start - 6 * MS_PER_DAY, today_start),
            LocalDateBucket::ThisWeek
        );
        assert_eq!(
            date_bucket_local(today_start - 6 * MS_PER_DAY - 1, today_start),
            LocalDateBucket::ThisMonth
        );
        assert_eq!(
            date_bucket_local(today_start - 29 * MS_PER_DAY, today_start),
            LocalDateBucket::ThisMonth
        );
        assert_eq!(
            date_bucket_local(today_start - 29 * MS_PER_DAY - 1, today_start),
            LocalDateBucket::Earlier
        );
        assert_eq!(
            date_bucket_local(today_start - 40 * MS_PER_DAY, today_start),
            LocalDateBucket::Earlier
        );
    }
}
