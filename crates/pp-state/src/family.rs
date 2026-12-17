use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, SessionListItem};

/// Attention counters rolled up across a session's non-archived descendants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FamilyAttention {
    pub waiting: usize,
    pub failed: usize,
}

/// Calendar recency buckets for grouping sessions by last activity.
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

const MS_PER_DAY: u64 = 86_400_000;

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
}
