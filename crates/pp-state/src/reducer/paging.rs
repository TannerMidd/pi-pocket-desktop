//! Paging of a room's transcript: the part of the order this client has, where the next earlier
//! page of the active context starts, and how context and history pages join what is loaded.
//!
//! A protocol-4 full view carries the whole `order` but only the entries of the newest rows. The
//! entries of earlier rows come from `GET /api/c/:id/context?before=<anchor>`, where the anchor is
//! the first id of the loaded tail of the order (web `view-merge.js` `loadedFrom`).

use std::collections::HashSet;

use pp_protocol::types::{ClientEntry, HistoryPageResponse};
use serde_json::{Value, json};

use super::segments::{ActivityItem, TranscriptSegment, build_transcript_segments};
use crate::state::RoomState;

/// Rows of earlier context one "Show earlier" press asks for (web: `2 * TRANSCRIPT_ROWS`).
pub const EARLIER_CONTEXT_ROWS: u32 = 120;

/// The key in `HistoryPageResponse.extra` that carries the request of a history page.
pub const HISTORY_REQUEST_KEY: &str = "ppdHistoryRequest";

/// The first index of the unbroken run of loaded entries at the end of `room.order`.
/// 0 when every row of the order is loaded; `order.len()` when none is.
pub fn loaded_from(room: &RoomState) -> usize {
    let mut at = room.order.len();
    while at > 0 && room.entries.contains_key(&room.order[at - 1]) {
        at -= 1;
    }
    at
}

/// The id to ask earlier context entries before: `order[loaded_from]`.
/// `None` when the whole order is loaded (nothing earlier to ask for) or nothing is loaded.
pub fn earlier_anchor(room: &RoomState) -> Option<u64> {
    let start = loaded_from(room);
    if start == 0 {
        return None;
    }
    room.order.get(start).copied()
}

/// The transcript segments of the loaded tail `order[loaded_from..]` only.
/// An entry above a gap in the order (a stray) does not draw.
pub fn loaded_segments(room: &RoomState) -> Vec<TranscriptSegment<'_>> {
    let segments = build_transcript_segments(room);
    let start = loaded_from(room);
    let stray: HashSet<u64> = room.order[..start]
        .iter()
        .copied()
        .filter(|id| room.entries.contains_key(id))
        .collect();
    if stray.is_empty() {
        return segments;
    }
    segments
        .into_iter()
        .filter_map(|segment| match segment {
            TranscriptSegment::Entry(entry) => {
                (!stray.contains(&entry.id())).then_some(TranscriptSegment::Entry(entry))
            }
            TranscriptSegment::ActivityGroup { id, items, .. } => {
                let first_before = items.first().map(item_entry_id);
                let items: Vec<ActivityItem<'_>> = items
                    .into_iter()
                    .filter(|item| !stray.contains(&item_entry_id(item)))
                    .collect();
                let first_after = items.first().map(item_entry_id)?;
                let id = if first_before == Some(first_after) {
                    id
                } else {
                    format!("group-{first_after}")
                };
                let mut total_tools = 0;
                let mut has_error = false;
                let mut has_running = false;
                for item in &items {
                    match item {
                        ActivityItem::Tool {
                            is_error,
                            is_running,
                            ..
                        } => {
                            total_tools += 1;
                            has_error |= *is_error;
                            has_running |= *is_running;
                        }
                        ActivityItem::OrphanToolResult { entry } => {
                            total_tools += 1;
                            has_error |=
                                matches!(entry, ClientEntry::ToolResult { is_error: true, .. });
                        }
                        ActivityItem::Thinking { .. } => {}
                    }
                }
                Some(TranscriptSegment::ActivityGroup {
                    id,
                    items,
                    total_tools,
                    has_error,
                    has_running,
                })
            }
        })
        .collect()
}

fn item_entry_id(item: &ActivityItem<'_>) -> u64 {
    match item {
        ActivityItem::Thinking { entry_id, .. } | ActivityItem::Tool { entry_id, .. } => *entry_id,
        ActivityItem::OrphanToolResult { entry } => entry.id(),
    }
}

/// Merges a page of earlier context entries asked for `before` the anchor `before`.
///
/// A page whose anchor is no longer the room's current anchor is stale (an answer to an old
/// request, or one from before a compaction or a new full view): it changes nothing.
/// Only entries whose id is in the current order join; an entry the room has already wins.
/// Returns `true` when the page was applied.
pub fn apply_context_page(room: &mut RoomState, before: u64, entries: Vec<ClientEntry>) -> bool {
    if earlier_anchor(room) != Some(before) {
        return false;
    }
    let keep: HashSet<u64> = room.order.iter().copied().collect();
    let mut added = false;
    for entry in entries {
        let eid = entry.id();
        if !keep.contains(&eid) || room.entries.contains_key(&eid) {
            continue;
        }
        let rev = room.entry_revs.entry(eid).or_insert(0);
        *rev = rev.wrapping_add(1);
        room.entries.insert(eid, entry);
        added = true;
    }
    if added {
        room.entries_rev = room.entries_rev.wrapping_add(1);
    }
    true
}

/// Records the request of a history page in the page, so the reducer can place it
/// (prepend an older page, replace with an `around` window) or drop a stale answer.
pub fn tag_history_page(page: &mut HistoryPageResponse, before: Option<u64>, around: Option<u64>) {
    page.extra.insert(
        HISTORY_REQUEST_KEY.to_string(),
        json!({ "before": before, "around": around }),
    );
}

/// Applies a history page (entries before the active context) to the room.
///
/// - An `around` window replaces the loaded history.
/// - A page asked `before` the oldest loaded history row is prepended to it.
/// - A first page asked `before` the first id of the order fills an empty history.
/// - Any other answer is stale (a newer page, a repeated first page, or a compaction came first):
///   it changes nothing.
///
/// A page with no recorded request replaces the history.
pub fn apply_history_page(room: &mut RoomState, mut page: HistoryPageResponse) {
    let request = page.extra.remove(HISTORY_REQUEST_KEY);
    let field = |name: &str| {
        request
            .as_ref()
            .and_then(|r| r.get(name))
            .and_then(Value::as_u64)
    };
    let (before, around) = (field("before"), field("around"));

    if request.is_none() || around.is_some() {
        replace_history(room, page);
        return;
    }

    let oldest = room.history_entries.iter().map(ClientEntry::id).min();
    let first_of_order = room.order.first().copied();
    let older_page = oldest.is_some()
        && before.is_some()
        && (before == oldest || before == room.history_next_before);

    if older_page {
        prepend_history(room, page);
    } else if room.history_entries.is_empty() && (before.is_none() || before == first_of_order) {
        replace_history(room, page);
    }
}

fn replace_history(room: &mut RoomState, page: HistoryPageResponse) {
    room.history_entries = page.entries;
    room.history_has_more = page.has_more;
    room.history_next_before = page.next_before;
}

fn prepend_history(room: &mut RoomState, page: HistoryPageResponse) {
    let oldest = room
        .history_entries
        .iter()
        .map(ClientEntry::id)
        .min()
        .unwrap_or(u64::MAX);
    let mut batch: Vec<ClientEntry> = page
        .entries
        .into_iter()
        .filter(|entry| entry.id() < oldest)
        .collect();
    let got_older = !batch.is_empty();
    batch.sort_by_key(ClientEntry::id);
    batch.dedup_by_key(|entry| entry.id());
    batch.append(&mut room.history_entries);
    room.history_entries = batch;
    room.history_has_more = got_older && page.has_more;
    room.history_next_before = page
        .next_before
        .filter(|&next| next <= oldest)
        .or_else(|| room.history_entries.first().map(ClientEntry::id));
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ConversationHeader, ServerEvent, ViewPayload};

    use super::*;
    use crate::{AppState, apply_server_event};

    fn user(id: u64) -> ClientEntry {
        ClientEntry::User {
            id,
            text: format!("row {id}"),
            images: 0,
            from: None,
            files: None,
            at: None,
            presentation: None,
        }
    }

    fn full_view(conv: u64, order: Vec<u64>, loaded: impl Iterator<Item = u64>) -> ServerEvent {
        ServerEvent::View(Box::new(ViewPayload {
            full: true,
            conversation: ConversationHeader {
                id: conv,
                ..ConversationHeader::default()
            },
            entries: loaded.map(user).collect(),
            order: Some(order),
            ..ViewPayload::default()
        }))
    }

    fn history_page(ids: &[u64], before: Option<u64>, around: Option<u64>) -> HistoryPageResponse {
        let mut page = HistoryPageResponse {
            entries: ids.iter().copied().map(user).collect(),
            has_more: true,
            next_before: ids.first().copied(),
            extra: Default::default(),
        };
        tag_history_page(&mut page, before, around);
        page
    }

    fn history_ids(room: &RoomState) -> Vec<u64> {
        room.history_entries.iter().map(ClientEntry::id).collect()
    }

    #[test]
    fn t07_st02_full_view_anchors_at_first_loaded_row() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, (1..=200).collect(), 121..=200));
        let room = state.rooms.get(&7).expect("room");
        assert_eq!(loaded_from(room), 120);
        assert_eq!(earlier_anchor(room), Some(121));
    }

    #[test]
    fn t07_st02_no_anchor_when_whole_order_is_loaded_or_empty() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, (1..=5).collect(), 1..=5));
        let room = state.rooms.get(&7).expect("room");
        assert_eq!(loaded_from(room), 0);
        assert_eq!(earlier_anchor(room), None);
        assert_eq!(earlier_anchor(&RoomState::default()), None);
    }

    #[test]
    fn t07_st02_context_page_joins_and_moves_the_anchor() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, (1..=200).collect(), 121..=200));
        let room = state.rooms.get_mut(&7).expect("room");
        let order_before = room.order.clone();
        // 999 is not in the order: it must not join.
        let mut page: Vec<ClientEntry> = (61..=120).map(user).collect();
        page.push(user(999));
        assert!(apply_context_page(room, 121, page));
        assert_eq!(
            room.order, order_before,
            "a context page never changes the order"
        );
        assert_eq!(loaded_from(room), 60);
        assert_eq!(earlier_anchor(room), Some(61));
        assert!(!room.entries.contains_key(&999));
    }

    #[test]
    fn t07_st02_context_page_with_old_anchor_changes_nothing() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, (1..=200).collect(), 121..=200));
        let room = state.rooms.get_mut(&7).expect("room");
        let rev = room.entries_rev;
        assert!(!apply_context_page(
            room,
            150,
            (100..=149).map(user).collect()
        ));
        assert_eq!(loaded_from(room), 120);
        assert_eq!(room.entries.len(), 80);
        assert_eq!(room.entries_rev, rev);
    }

    #[test]
    fn t07_st02_stray_entry_above_a_gap_does_not_draw() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, (1..=10).collect(), 6..=10));
        let room = state.rooms.get_mut(&7).expect("room");
        room.entries.insert(2, user(2));
        let ids: Vec<u64> = loaded_segments(room)
            .iter()
            .filter_map(|segment| match segment {
                TranscriptSegment::Entry(entry) => Some(entry.id()),
                TranscriptSegment::ActivityGroup { .. } => None,
            })
            .collect();
        assert_eq!(ids, vec![6, 7, 8, 9, 10]);
    }

    #[test]
    fn t07_st10_history_pages_prepend() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, vec![13, 14], 13..=14));
        apply_server_event(
            &mut state,
            ServerEvent::HistoryLoaded {
                conversation_id: 7,
                page: history_page(&[10, 11, 12], Some(13), None),
            },
        );
        apply_server_event(
            &mut state,
            ServerEvent::HistoryLoaded {
                conversation_id: 7,
                page: history_page(&[7, 8, 9], Some(10), None),
            },
        );
        let room = state.rooms.get(&7).expect("room");
        assert_eq!(history_ids(room), (7..=12).collect::<Vec<_>>());
        assert_eq!(room.history_next_before, Some(7));
        assert!(room.history_has_more);
    }

    #[test]
    fn t07_st10_stale_history_page_is_dropped() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, vec![13, 14], 13..=14));
        apply_server_event(
            &mut state,
            ServerEvent::HistoryLoaded {
                conversation_id: 7,
                page: history_page(&[10, 11, 12], Some(13), None),
            },
        );
        // Each page answers a request before an id that is neither the oldest history row
        // nor the first id of the order: both are stale.
        for page in [
            history_page(&[1, 2, 3], Some(4), None),
            history_page(&[5, 6], Some(9), None),
        ] {
            apply_server_event(
                &mut state,
                ServerEvent::HistoryLoaded {
                    conversation_id: 7,
                    page,
                },
            );
        }
        let room = state.rooms.get(&7).expect("room");
        assert_eq!(history_ids(room), vec![10, 11, 12]);

        // A late repeat of the first page must not wipe the pages loaded since.
        for page in [
            history_page(&[7, 8, 9], Some(10), None),
            history_page(&[10, 11, 12], Some(13), None),
        ] {
            apply_server_event(
                &mut state,
                ServerEvent::HistoryLoaded {
                    conversation_id: 7,
                    page,
                },
            );
        }
        let room = state.rooms.get(&7).expect("room");
        assert_eq!(history_ids(room), (7..=12).collect::<Vec<_>>());

        let mut fresh = AppState::default();
        apply_server_event(&mut fresh, full_view(8, vec![20, 21], 20..=21));
        apply_server_event(
            &mut fresh,
            ServerEvent::HistoryLoaded {
                conversation_id: 8,
                page: history_page(&[10, 11], Some(13), None),
            },
        );
        assert!(
            fresh
                .rooms
                .get(&8)
                .expect("room")
                .history_entries
                .is_empty()
        );
    }

    #[test]
    fn t07_st10_around_window_replaces_history() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, vec![13, 14], 13..=14));
        apply_server_event(
            &mut state,
            ServerEvent::HistoryLoaded {
                conversation_id: 7,
                page: history_page(&[10, 11, 12], Some(13), None),
            },
        );
        apply_server_event(
            &mut state,
            ServerEvent::HistoryLoaded {
                conversation_id: 7,
                page: history_page(&[3, 4, 5], None, Some(4)),
            },
        );
        let room = state.rooms.get(&7).expect("room");
        assert_eq!(history_ids(room), vec![3, 4, 5]);
    }

    #[test]
    fn t07_st10_empty_older_page_ends_paging() {
        let mut state = AppState::default();
        apply_server_event(&mut state, full_view(7, vec![13, 14], 13..=14));
        for page in [
            history_page(&[10, 11, 12], Some(13), None),
            history_page(&[], Some(10), None),
        ] {
            apply_server_event(
                &mut state,
                ServerEvent::HistoryLoaded {
                    conversation_id: 7,
                    page,
                },
            );
        }
        let room = state.rooms.get(&7).expect("room");
        assert_eq!(history_ids(room), vec![10, 11, 12]);
        assert!(!room.history_has_more);
        assert_eq!(room.history_next_before, Some(10));
    }
}
