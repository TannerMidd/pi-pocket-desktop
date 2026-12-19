//! The rows of a Priority group as the web draws them: each session under its family's lead, at
//! most [`FAMILY_SHOWN`] of a family, then "+N more" (web `rowsOf` in `priorityGroups`,
//! `familyItems`, and `firstItems`, `web/sessions.js:569-712`). A group's count is its session
//! rows, linked sessions included (web `total: rows.length`).

use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, SessionListItem};

use crate::family::{FamilyIndex, IndexFilter};
use crate::priority::Slot;

/// Sessions of one family shown in one Priority group; the rest are "+N more" (web `FAMILY_SHOWN`).
pub const FAMILY_SHOWN: usize = 5;

/// One session of a Priority group, with the lead of its family when that lead shows in the list
/// (web `rowsOf`).
#[derive(Debug, Clone)]
pub struct PriorityRow<'a> {
    pub session: &'a SessionListItem,
    /// The top of the session's family, when it is not the session and shows in the list.
    pub lead: Option<&'a SessionListItem>,
    /// The path between the lead and the session, when the session is deeper than the lead's own
    /// children (web `breadcrumb`); empty otherwise.
    pub crumb: String,
}

/// What a Priority group draws (web `familyItems`).
#[derive(Debug, Clone)]
pub enum PriorityItem<'a> {
    /// A session of the group: depth 0 on its own, depth 1 under its family's lead.
    Row { row: PriorityRow<'a>, depth: u8 },
    /// A family's lead that is not in this group, above its sessions that are (web `LeadRow`).
    Lead(&'a SessionListItem),
    /// The sessions of a family past the first [`FAMILY_SHOWN`] (web `MoreRow`).
    More {
        lead: &'a SessionListItem,
        count: usize,
        /// The Family Board filter that "+N more" opens (web `FAMILY_FILTER`).
        filter: IndexFilter,
    },
}

impl<'a> PriorityItem<'a> {
    /// The session of a row item.
    pub fn session(&self) -> Option<&'a SessionListItem> {
        match self {
            Self::Row { row, .. } => Some(row.session),
            _ => None,
        }
    }
}

/// The Family Board filter for "+N more" of a group (web `FAMILY_FILTER`, `web/sessions.js:618`).
pub fn family_filter(slot: Slot) -> IndexFilter {
    match slot {
        Slot::Needs => IndexFilter::Attention,
        Slot::Working => IndexFilter::Working,
        Slot::Ready | Slot::Quiet => IndexFilter::All,
    }
}

/// The top of `id`'s family in `family` (`id` itself when it has no parent).
fn root_of(family: &FamilyIndex, id: ConversationId) -> ConversationId {
    let mut root = id;
    let mut steps = 0usize;
    while let Some(parent) = family.parent_of(root) {
        root = parent;
        steps += 1;
        if steps > family.nodes.len() {
            break;
        }
    }
    root
}

/// The rows of a group's sessions `list` (web `rowsOf`): a session whose family's top shows in
/// the list (`shown`, every group's sessions) gets that top as its lead, and a breadcrumb when it
/// is deeper than the lead's own children.
pub fn priority_rows<'a>(
    list: &[&'a SessionListItem],
    shown: &HashSet<ConversationId>,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &'a SessionListItem>,
) -> Vec<PriorityRow<'a>> {
    list.iter()
        .map(|&session| {
            let root = root_of(family, session.id);
            let lead = (root != session.id && shown.contains(&root))
                .then(|| by_id.get(&root).copied())
                .flatten();
            let crumb = match lead {
                Some(lead) if family.parent_of(session.id) != Some(lead.id) => {
                    family.breadcrumb(session.id)
                }
                _ => String::new(),
            };
            PriorityRow {
                session,
                lead,
                crumb,
            }
        })
        .collect()
}

/// A Priority group's rows under their families' leads, in the order of the group (web
/// `familyItems`): a family shows where its first session is, as its lead (the group's own row
/// when the lead is in the group, else a [`PriorityItem::Lead`]), at most [`FAMILY_SHOWN`] of its
/// sessions at depth 1, then [`PriorityItem::More`]. A session with no family stays a plain row.
pub fn family_items(rows: Vec<PriorityRow<'_>>, slot: Slot) -> Vec<PriorityItem<'_>> {
    struct Family<'a> {
        lead: &'a SessionListItem,
        head: Option<PriorityRow<'a>>,
        kids: Vec<PriorityRow<'a>>,
    }
    enum Place {
        Row(usize),
        Family(ConversationId),
    }

    let leads: HashSet<ConversationId> = rows
        .iter()
        .filter_map(|row| row.lead.map(|lead| lead.id))
        .collect();
    let mut families: HashMap<ConversationId, Family<'_>> = HashMap::new();
    let mut order: Vec<Place> = Vec::new();
    let mut plain: Vec<Option<PriorityRow<'_>>> = Vec::new();

    for row in rows {
        let id = row
            .lead
            .map(|lead| lead.id)
            .or_else(|| leads.contains(&row.session.id).then_some(row.session.id));
        let Some(id) = id else {
            order.push(Place::Row(plain.len()));
            plain.push(Some(row));
            continue;
        };
        let family = families.entry(id).or_insert_with(|| {
            order.push(Place::Family(id));
            Family {
                lead: row.lead.unwrap_or(row.session),
                head: None,
                kids: Vec::new(),
            }
        });
        if row.lead.is_some() {
            family.kids.push(row);
        } else {
            family.head = Some(row);
        }
    }

    let mut items = Vec::new();
    for place in order {
        match place {
            Place::Row(at) => {
                if let Some(row) = plain[at].take() {
                    items.push(PriorityItem::Row { row, depth: 0 });
                }
            }
            Place::Family(id) => {
                let Some(family) = families.remove(&id) else {
                    continue;
                };
                let overflow = family.kids.len().saturating_sub(FAMILY_SHOWN);
                items.push(match family.head {
                    Some(row) => PriorityItem::Row { row, depth: 0 },
                    None => PriorityItem::Lead(family.lead),
                });
                items.extend(
                    family
                        .kids
                        .into_iter()
                        .take(FAMILY_SHOWN)
                        .map(|row| PriorityItem::Row { row, depth: 1 }),
                );
                if overflow > 0 {
                    items.push(PriorityItem::More {
                        lead: family.lead,
                        count: overflow,
                        filter: family_filter(slot),
                    });
                }
            }
        }
    }
    items
}

/// `items` up to the `count`th session row (web `firstItems`): a lead shows only with a row after
/// it, and a "+N more" right after the last row kept stays.
pub fn first_items<'a>(items: &[PriorityItem<'a>], count: usize) -> Vec<PriorityItem<'a>> {
    let mut rows = 0usize;
    let mut end = 0usize;
    for (at, item) in items.iter().enumerate() {
        match item {
            PriorityItem::Row { .. } => {
                if rows == count {
                    break;
                }
                rows += 1;
                end = at + 1;
            }
            PriorityItem::More { .. } if end == at => end = at + 1,
            _ => {}
        }
    }
    if rows == 0 {
        Vec::new()
    } else {
        items[..end].to_vec()
    }
}

/// How many session rows `items` holds.
pub fn row_count(items: &[PriorityItem<'_>]) -> usize {
    items
        .iter()
        .filter(|item| matches!(item, PriorityItem::Row { .. }))
        .count()
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use pp_protocol::types::{LinkRef, SessionListItem};

    use super::{FAMILY_SHOWN, PriorityItem, family_items, first_items, priority_rows, row_count};
    use crate::family::{FamilyIndex, IndexFilter};
    use crate::priority::Slot;

    fn s(id: u64, parent: Option<u64>) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(format!("S{id}")),
            linked_from: parent.map(|id| LinkRef { id }),
            ..SessionListItem::default()
        }
    }

    /// Item shapes: `r<id>` a depth-0 row, `k<id>` a depth-1 row, `l<id>` a lead, `+<n>` more.
    fn shape(items: &[PriorityItem<'_>]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                PriorityItem::Row { row, depth: 0 } => format!("r{}", row.session.id),
                PriorityItem::Row { row, .. } => format!("k{}", row.session.id),
                PriorityItem::Lead(lead) => format!("l{}", lead.id),
                PriorityItem::More { count, .. } => format!("+{count}"),
            })
            .collect()
    }

    fn items_for<'a>(
        all: &'a [SessionListItem],
        group: &[u64],
        slot: Slot,
    ) -> Vec<PriorityItem<'a>> {
        let family = FamilyIndex::build(all);
        let by_id: HashMap<u64, &SessionListItem> = all.iter().map(|s| (s.id, s)).collect();
        let shown: HashSet<u64> = all.iter().map(|s| s.id).collect();
        let list: Vec<&SessionListItem> = group.iter().map(|id| by_id[id]).collect();
        family_items(priority_rows(&list, &shown, &family, &by_id), slot)
    }

    /// OWN-1a (web `familyItems`): a lead in the group heads its sessions at depth 1, and the
    /// group counts every session row.
    #[test]
    fn own1a_lead_in_group_heads_its_working_children() {
        let all = vec![
            s(1, None),
            s(2, Some(1)),
            s(3, Some(1)),
            s(4, Some(1)),
            s(9, None),
        ];
        let items = items_for(&all, &[1, 2, 3, 4, 9], Slot::Working);
        assert_eq!(shape(&items), ["r1", "k2", "k3", "k4", "r9"]);
        assert_eq!(
            row_count(&items),
            5,
            "Working 5, as the web's `total: rows.length`"
        );
    }

    /// OWN-1a (web `LeadRow`): a lead in another group shows muted above its sessions here; a
    /// grandchild goes under the top of its family, with a breadcrumb.
    #[test]
    fn own1a_lead_elsewhere_and_grandchild_breadcrumb() {
        let all = vec![s(1, None), s(2, Some(1)), s(3, Some(2)), s(7, None)];
        let items = items_for(&all, &[7, 3, 2], Slot::Working);
        assert_eq!(shape(&items), ["r7", "l1", "k3", "k2"]);
        assert_eq!(row_count(&items), 3);
        let PriorityItem::Row { row, .. } = &items[2] else {
            panic!("row 3");
        };
        assert_eq!(
            row.crumb, "S1 › S2",
            "deeper than the lead's children: breadcrumb"
        );
        let PriorityItem::Row { row, .. } = &items[3] else {
            panic!("row 2");
        };
        assert_eq!(
            row.crumb, "",
            "a direct child of the lead has no breadcrumb"
        );
    }

    /// OWN-1a: a family's lead that is not in the list (archived, filtered out) leaves its
    /// sessions as plain rows.
    #[test]
    fn own1a_lead_not_shown_leaves_plain_rows() {
        let all = vec![s(1, None), s(2, Some(1)), s(3, Some(1))];
        let family = FamilyIndex::build(&all);
        let by_id: HashMap<u64, &SessionListItem> = all.iter().map(|s| (s.id, s)).collect();
        let shown: HashSet<u64> = [2, 3].into_iter().collect();
        let list = vec![by_id[&2], by_id[&3]];
        let items = family_items(priority_rows(&list, &shown, &family, &by_id), Slot::Quiet);
        assert_eq!(shape(&items), ["r2", "r3"]);
    }

    /// OWN-1a (web `FAMILY_SHOWN`, `FAMILY_FILTER`): 5 sessions of a family, then "+N more" with
    /// the group's filter.
    #[test]
    fn own1a_more_than_five_children_fold_into_more() {
        let mut all = vec![s(1, None)];
        all.extend((10..18).map(|id| s(id, Some(1))));
        let group: Vec<u64> = std::iter::once(1).chain(10..18).collect();
        for (slot, filter) in [
            (Slot::Working, IndexFilter::Working),
            (Slot::Needs, IndexFilter::Attention),
            (Slot::Ready, IndexFilter::All),
            (Slot::Quiet, IndexFilter::All),
        ] {
            let items = items_for(&all, &group, slot);
            assert_eq!(
                shape(&items),
                ["r1", "k10", "k11", "k12", "k13", "k14", "+3"]
            );
            assert_eq!(FAMILY_SHOWN, 5);
            assert!(matches!(
                items.last(),
                Some(PriorityItem::More { lead, count: 3, filter: f }) if lead.id == 1 && *f == filter
            ));
            assert_eq!(row_count(&items), 6, "the rows drawn; the group count is 9");
        }
    }

    /// OWN-1a (web `firstItems`): a cap counts rows; a lead shows only with a row after it, and the
    /// "+N more" after the last kept row stays.
    #[test]
    fn own1a_first_items_cuts_at_rows() {
        let mut all = vec![s(1, None), s(5, None)];
        all.extend((10..17).map(|id| s(id, Some(1))));
        let group: Vec<u64> = (10..17).chain(std::iter::once(5)).collect();
        let items = items_for(&all, &group, Slot::Working);
        assert_eq!(
            shape(&items),
            ["l1", "k10", "k11", "k12", "k13", "k14", "+2", "r5"]
        );
        assert_eq!(
            shape(&first_items(&items, 5)),
            ["l1", "k10", "k11", "k12", "k13", "k14", "+2"]
        );
        assert_eq!(shape(&first_items(&items, 2)), ["l1", "k10", "k11"]);
        assert!(first_items(&items, 0).is_empty());
    }
}
