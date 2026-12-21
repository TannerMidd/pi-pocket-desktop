use std::collections::HashSet;

use pp_protocol::sse::is_entry_partial;
use pp_protocol::types::{
    ChatMessage, ClientBlock, ClientEntry, ConversationId, LiveBlockItem, LiveMessagePayload,
    ViewPayload,
};

use super::paging::{apply_context_page, earlier_anchor};
use crate::state::{AppState, RoomState};

/// Why a live message delta does not fit the blocks this window has (ST-08, web `live.js`).
///
/// The server sends what changed since its last update to this connection. A delta that does not
/// fit means that an update was lost: the blocks stay as they were and the window connects again
/// for a full view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveMisfit {
    /// `keep` is more than the number of blocks.
    KeepPastEnd { keep: usize, had: usize },
    /// The first block adds text to a block of another type, or to no block.
    TypeChanged { index: usize },
    /// The first block adds text at `from`, but the block has `len` UTF-16 units.
    WrongFrom {
        index: usize,
        from: usize,
        len: usize,
    },
    /// A block after the first one adds text (`from`): only the first block can.
    PartialAfterFirst { index: usize },
}

impl std::fmt::Display for LiveMisfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KeepPastEnd { keep, had } => write!(f, "keep {keep} is past {had} blocks"),
            Self::TypeChanged { index } => write!(f, "block {index} changes its type"),
            Self::WrongFrom { index, from, len } => {
                write!(f, "block {index} has {len} UTF-16 units, not {from}")
            }
            Self::PartialAfterFirst { index } => {
                write!(f, "block {index} adds text but is not the first block")
            }
        }
    }
}

impl std::error::Error for LiveMisfit {}

/// The length of `s` in UTF-16 code units, as the server (JavaScript) counts it.
fn utf16_len(s: &str) -> usize {
    if s.is_ascii() {
        return s.len();
    }
    s.chars().map(char::len_utf16).sum()
}

fn partial_from(item: &LiveBlockItem) -> Option<usize> {
    match item {
        LiveBlockItem::Text { from, .. } | LiveBlockItem::Thinking { from, .. } => *from,
        LiveBlockItem::ToolCall { .. } | LiveBlockItem::Unknown => None,
    }
}

fn live_item_to_client_block(item: &LiveBlockItem) -> ClientBlock {
    match item {
        LiveBlockItem::Text { text, .. } => ClientBlock::Text { text: text.clone() },
        LiveBlockItem::Thinking {
            text,
            redacted,
            partial,
            ..
        } => ClientBlock::Thinking {
            text: text.clone(),
            redacted: *redacted,
            partial: *partial,
        },
        LiveBlockItem::ToolCall {
            id,
            name,
            args,
            clipped,
            partial,
        } => ClientBlock::ToolCall {
            id: id.clone(),
            name: name.clone(),
            args: args.clone(),
            clipped: clipped.clone(),
            partial: *partial,
        },
        LiveBlockItem::Unknown => ClientBlock::Unknown,
    }
}

/// Applies a live message to `blocks`: a whole message (`keep: None`), or what changed
/// (`keep: Some(k)`, web `live.js` `liveMessage`).
///
/// A delta keeps the first `keep` blocks and puts its blocks after them. Its first block can add
/// text to block `keep` (`from` is the length of that block in UTF-16 units). A delta that does not
/// fit returns [`LiveMisfit`] and changes nothing.
pub fn apply_live_message_delta(
    blocks: &mut Vec<ClientBlock>,
    payload: &LiveMessagePayload,
) -> Result<(), LiveMisfit> {
    let Some(keep) = payload.keep else {
        blocks.clear();
        blocks.extend(payload.blocks.iter().map(live_item_to_client_block));
        return Ok(());
    };

    if keep > blocks.len() {
        return Err(LiveMisfit::KeepPastEnd {
            keep,
            had: blocks.len(),
        });
    }
    let (first_from, rest) = match payload.blocks.split_first() {
        Some((first, rest)) => (partial_from(first), rest),
        None => (None, &[][..]),
    };
    if let Some(offset) = rest.iter().position(|item| partial_from(item).is_some()) {
        return Err(LiveMisfit::PartialAfterFirst {
            index: keep + 1 + offset,
        });
    }
    if let Some(from) = first_from {
        let had = match (&payload.blocks[0], blocks.get(keep)) {
            (LiveBlockItem::Text { .. }, Some(ClientBlock::Text { text }))
            | (LiveBlockItem::Thinking { .. }, Some(ClientBlock::Thinking { text, .. })) => text,
            _ => return Err(LiveMisfit::TypeChanged { index: keep }),
        };
        let len = utf16_len(had);
        if len != from {
            return Err(LiveMisfit::WrongFrom {
                index: keep,
                from,
                len,
            });
        }
    }

    let whole = if first_from.is_some() {
        blocks.truncate(keep + 1);
        match (payload.blocks.first(), blocks.get_mut(keep)) {
            (Some(LiveBlockItem::Text { text: added, .. }), Some(ClientBlock::Text { text })) => {
                text.push_str(added)
            }
            (
                Some(LiveBlockItem::Thinking {
                    text: added,
                    redacted,
                    partial,
                    ..
                }),
                Some(ClientBlock::Thinking {
                    text,
                    redacted: had_redacted,
                    partial: had_partial,
                }),
            ) => {
                text.push_str(added);
                // The server sends neither with an added text: the block keeps its own.
                if redacted.is_some() {
                    *had_redacted = *redacted;
                }
                if partial.is_some() {
                    *had_partial = *partial;
                }
            }
            _ => {}
        }
        rest
    } else {
        blocks.truncate(keep);
        &payload.blocks[..]
    };
    blocks.extend(whole.iter().map(live_item_to_client_block));
    Ok(())
}

/// Why an incoming view payload could not be applied cleanly and requires a full resync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMisfit {
    Live(LiveMisfit),
    /// `orderFrom` does not match the order prefix this room holds (a gap or stale prefix).
    OrderFromMismatch {
        order_from: usize,
        order_len: usize,
        full: bool,
    },
    /// `orderFrom` was sent without an `order` array.
    OrderFromWithoutOrder { order_from: usize },
}

fn check_order_from(room: &RoomState, view: &ViewPayload) -> Result<(), ViewMisfit> {
    let Some(from) = view.order_from else {
        return Ok(());
    };
    if view.order.is_none() {
        return Err(ViewMisfit::OrderFromWithoutOrder { order_from: from });
    }
    if from == 0 {
        return Ok(());
    }
    let same_room = room.header.id == view.conversation.id
        && (room.header.id != 0 || !room.order.is_empty() || !room.entries.is_empty());
    let fits = same_room
        && if view.full {
            room.order.len() >= from
        } else {
            room.order.len() == from
        };
    if !fits {
        return Err(ViewMisfit::OrderFromMismatch {
            order_from: from,
            order_len: room.order.len(),
            full: view.full,
        });
    }
    Ok(())
}

/// Applies a view to `room`. A live message delta or `orderFrom` prefix that does not fit returns
/// [`ViewMisfit`], and the caller asks for a full view (ST-08, P-272).
pub(super) fn apply_view_payload(
    room: &mut RoomState,
    view: ViewPayload,
) -> Result<(), ViewMisfit> {
    if let Err(err) = check_order_from(room, &view) {
        room.entries.clear();
        room.entry_revs.clear();
        room.order.clear();
        room.live_blocks.clear();
        room.entries_rev = room.entries_rev.wrapping_add(1);
        room.full_view_rev = room.full_view_rev.wrapping_add(1);
        return Err(err);
    }

    let same_room = room.header.id == view.conversation.id
        && (room.header.id != 0 || !room.order.is_empty() || !room.entries.is_empty());
    room.header = view.conversation;
    room.missing = None;
    let first_before = room.order.first().copied();

    let nothing_new = view.full
        && same_room
        && view.order_from == Some(room.order.len())
        && view.order.as_ref().is_some_and(Vec::is_empty)
        && view.entries.is_empty();
    let mut mutated = false;

    if view.full {
        if !nothing_new {
            room.full_view_rev = room.full_view_rev.wrapping_add(1);
        }
        room.live_blocks.clear();
        if !same_room || view.order.is_none() {
            room.entries.clear();
            room.entry_revs.clear();
            room.order.clear();
            mutated = true;
        } else if !nothing_new {
            // A light (`partial`) entry held from an earlier interrupted view goes so only whole
            // kept entries carry across a full view (web `view-merge.js`).
            let stale_partials: Vec<u64> = room
                .entries
                .iter()
                .filter_map(|(&id, entry)| is_entry_partial(entry).then_some(id))
                .collect();
            for id in stale_partials {
                room.entries.remove(&id);
                room.entry_revs.remove(&id);
                mutated = true;
            }
        }

        room.inbox = view.inbox.unwrap_or_default();
        room.held = view.held.unwrap_or_default();
        room.subagents = view.subagents.unwrap_or_default();
        room.subagents_held = view.subagents_held.unwrap_or(false);
        room.linked_reports_held = view.linked_reports_held.unwrap_or(false);
        room.artifacts = view.artifacts.unwrap_or_default();
        room.trust = view.trust;
        room.authors = view.authors.unwrap_or_default();
        room.reactions = view.reactions.unwrap_or_default();
        room.pins = view.pins.unwrap_or_default();
        room.turns = view.turns.unwrap_or_default();
        room.plan = view.plan;
        room.branch = view.branch.flatten();
        room.workspace_unavailable = view.workspace_unavailable.flatten();
        room.goal = view.goal.flatten();
        room.watch = view.watch.flatten();
        room.schedules = view.schedules.unwrap_or_default();
        room.surfaces = view.surfaces.unwrap_or_default();
        if let Some(gone) = view.surfaces_gone {
            for sid in gone {
                room.surfaces.remove(&sid);
            }
        }
        room.decisions = view.decisions.unwrap_or_default();
        room.linked_peers = view.linked_peers.unwrap_or_default();
        room.artifacts_ended = view.artifacts_ended.unwrap_or_default();
    } else {
        // Incremental frame: retain slow-changing optional fields when omitted (None).
        if let Some(v) = view.inbox {
            room.inbox = v;
        }
        if let Some(v) = view.held {
            room.held = v;
        }
        if let Some(v) = view.subagents {
            room.subagents = v;
        }
        if let Some(v) = view.subagents_held {
            room.subagents_held = v;
        }
        if let Some(v) = view.linked_reports_held {
            room.linked_reports_held = v;
        }
        if let Some(v) = view.artifacts {
            room.artifacts = v;
        }
        if let Some(v) = view.trust {
            room.trust = Some(v);
        }
        if let Some(v) = view.authors {
            room.authors = v;
        }
        if let Some(v) = view.reactions {
            room.reactions = v;
        }
        if let Some(v) = view.pins {
            room.pins = v;
        }
        if let Some(v) = view.turns {
            room.turns = v;
        }
        if let Some(v) = view.plan {
            room.plan = Some(v);
        }
        if let Some(v) = view.branch {
            room.branch = v;
        }
        if let Some(v) = view.workspace_unavailable {
            room.workspace_unavailable = v;
        }
        if let Some(v) = view.goal {
            room.goal = v;
        }
        if let Some(v) = view.watch {
            room.watch = v;
        }
        if let Some(v) = view.schedules {
            room.schedules = v;
        }
        if let Some(v) = view.surfaces {
            room.surfaces.extend(v);
        }
        if let Some(gone) = view.surfaces_gone {
            for sid in gone {
                room.surfaces.remove(&sid);
            }
        }
        if let Some(v) = view.decisions {
            room.decisions = v;
        }
        if let Some(v) = view.linked_peers {
            room.linked_peers = v;
        }
        if let Some(v) = view.artifacts_ended {
            room.artifacts_ended = v;
        }
    }

    if !nothing_new && !view.entries.is_empty() {
        for entry in view.entries {
            let eid = entry.id();
            // A light (`partial`) entry does not replace a whole entry already held (web `view-merge.js`).
            if is_entry_partial(&entry)
                && room
                    .entries
                    .get(&eid)
                    .is_some_and(|had| !is_entry_partial(had))
            {
                continue;
            }
            let rev = room.entry_revs.entry(eid).or_insert(0);
            *rev = rev.wrapping_add(1);
            room.entries.insert(eid, entry);
            mutated = true;
        }
    }

    if !nothing_new {
        if let Some(order_slice) = view.order {
            if let Some(from) = view.order_from {
                let start = from.min(room.order.len());
                room.order.truncate(start);
                room.order.extend(order_slice);
            } else {
                room.order = order_slice;
            }
            let keep: HashSet<u64> = room.order.iter().copied().collect();
            room.entries.retain(|id, _| keep.contains(id));
            room.entry_revs.retain(|id, _| keep.contains(id));
            mutated = true;
        } else if view.full && room.order.is_empty() && !room.entries.is_empty() {
            let mut ids: Vec<u64> = room.entries.keys().copied().collect();
            ids.sort_unstable();
            room.order = ids;
            mutated = true;
        }
    }

    if mutated {
        room.entries_rev = room.entries_rev.wrapping_add(1);
    }

    // A new first row of the order is a new context (a compaction): the history loaded before it
    // ends at the old context, so it goes, and "Show earlier history" asks again from the new start.
    if room.order.first().copied() != first_before {
        room.history_entries.clear();
        room.history_has_more = false;
        room.history_next_before = None;
    }

    // A run with no message yet (a new attempt) has no blocks: the next message comes whole.
    let fit = match view
        .live
        .generation
        .as_ref()
        .and_then(|g| g.message.as_ref())
    {
        Some(msg) => apply_live_message_delta(&mut room.live_blocks, msg).map_err(ViewMisfit::Live),
        None => {
            room.live_blocks.clear();
            Ok(())
        }
    };

    room.live = view.live;
    room.agent = view.agent;
    room.stats = view.stats;
    room.clients = view.clients;
    room.viewers = view.viewers;
    room.approvals = view.approvals;
    fit
}

/// Entries that a room the person left keeps: those of the newest rows of its order (ST-16, web
/// `view-cache.js` `KEPT_PER_SESSION`).
pub const KEPT_PER_ROOM: usize = 1500;

/// What the rooms that the person left can keep in all, as the length of their entries in JSON
/// (ST-16, web `view-cache.js` `KEPT_CHARS`, which counts UTF-16 units; this counts bytes).
pub const KEPT_BYTES: usize = 16_000_000;

/// Chat messages that a room keeps, the newest (ST-16, web `people-state.js` `CHAT_LIMIT`).
pub const CHAT_LIMIT: usize = 500;

/// Keeps the newest [`CHAT_LIMIT`] messages of `chat`.
pub(super) fn cap_chat(chat: &mut Vec<ChatMessage>) {
    if chat.len() > CHAT_LIMIT {
        chat.drain(..chat.len() - CHAT_LIMIT);
    }
}

/// Records that a view for room `shown` came (ST-16, web `view-cache.js` `keepView`, `trimKept`).
///
/// When another room showed last, the person switched rooms. Each room that the person left
/// (not `shown` and not the active session) keeps the entries of its newest [`KEPT_PER_ROOM`]
/// rows and loses its pre-compaction history (web `navigate`: `history: null`). While the left
/// rooms keep more than [`KEPT_BYTES`] in all, the room that showed longest ago goes.
pub(super) fn note_room_shown(state: &mut AppState, shown: ConversationId) {
    let newest = state
        .rooms
        .values()
        .map(|room| room.visited)
        .max()
        .unwrap_or(0);
    let Some(room) = state.rooms.get_mut(&shown) else {
        return;
    };
    if newest != 0 && room.visited == newest {
        return;
    }
    room.visited = newest + 1;

    let active = state.active_session;
    let mut left: Vec<(u64, ConversationId, usize)> = Vec::new();
    for (&id, room) in &mut state.rooms {
        if id == shown || Some(id) == active {
            continue;
        }
        keep_newest(room);
        left.push((room.visited, id, kept_size(room)));
    }
    let mut total: usize = left.iter().map(|&(_, _, size)| size).sum();
    if total <= KEPT_BYTES {
        return;
    }
    left.sort_unstable();
    for (_, id, size) in left {
        if total <= KEPT_BYTES {
            break;
        }
        if size == 0 {
            continue;
        }
        state.rooms.remove(&id);
        total -= size;
    }
}

/// Drops the history of a left room, and its entries before its newest [`KEPT_PER_ROOM`] rows
/// (web `view-cache.js` `newestOf`). The order stays: "Show earlier" loads the rows again.
fn keep_newest(room: &mut RoomState) {
    if !room.history_entries.is_empty()
        || room.history_has_more
        || room.history_next_before.is_some()
    {
        room.history_entries = Vec::new();
        room.history_has_more = false;
        room.history_next_before = None;
    }
    if room.entries.len() <= KEPT_PER_ROOM {
        return;
    }
    let from = room.order.len().saturating_sub(KEPT_PER_ROOM);
    let keep: HashSet<u64> = room.order[from..].iter().copied().collect();
    room.entries.retain(|id, _| keep.contains(id));
    room.entry_revs.retain(|id, _| keep.contains(id));
    room.entries.shrink_to_fit();
    room.entry_revs.shrink_to_fit();
    room.entries_rev = room.entries_rev.wrapping_add(1);
}

/// Counts the bytes written to it, and keeps none.
struct ByteCount(usize);

impl std::io::Write for ByteCount {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The length of the room's entries in JSON (web `view-cache.js` `keptSize`). It is measured
/// again only after the entries change (`entries_rev`).
fn kept_size(room: &mut RoomState) -> usize {
    if let Some((rev, size)) = room.kept_size
        && rev == room.entries_rev
    {
        return size;
    }
    let mut count = ByteCount(0);
    for entry in room.entries.values() {
        // A write to `ByteCount` does not fail, and an entry always serializes.
        let _ = serde_json::to_writer(&mut count, entry);
    }
    room.kept_size = Some((room.entries_rev, count.0));
    count.0
}

/// Merges a page of earlier context entries asked `before` the anchor `before` into room
/// `conv_id` (ST-16, web `actions.js` `loadEarlier`).
///
/// A page for a room that is not the active session (the person left it) changes nothing. Else
/// [`apply_context_page`] rules apply, and a whole entry of the page replaces a light (`partial`)
/// entry that the room holds. Returns `true` when the page was applied.
pub fn merge_context_page(
    state: &mut AppState,
    conv_id: ConversationId,
    before: u64,
    entries: Vec<ClientEntry>,
) -> bool {
    if state.active_session != Some(conv_id) {
        return false;
    }
    let Some(room) = state.rooms.get_mut(&conv_id) else {
        return false;
    };
    if earlier_anchor(room) != Some(before) {
        return false;
    }
    let (whole, rest): (Vec<ClientEntry>, Vec<ClientEntry>) =
        entries.into_iter().partition(|entry| {
            !is_entry_partial(entry)
                && room
                    .entries
                    .get(&entry.id())
                    .is_some_and(is_entry_partial)
        });
    let applied = apply_context_page(room, before, rest);
    if !whole.is_empty() {
        for entry in whole {
            let eid = entry.id();
            let rev = room.entry_revs.entry(eid).or_insert(0);
            *rev = rev.wrapping_add(1);
            room.entries.insert(eid, entry);
        }
        room.entries_rev = room.entries_rev.wrapping_add(1);
    }
    applied
}

impl RoomState {
    /// The session a linked session's address names, when this person may open it (`linkedPeers`).
    pub fn linked_session(&self, address: &str) -> Option<pp_protocol::types::ConversationId> {
        self.linked_peers.get(address).copied()
    }

    /// Who allowed or denied the tool call `call_id`, when the view names one (`decisions`).
    pub fn decision(&self, call_id: &str) -> Option<&pp_protocol::types::ToolDecision> {
        self.decisions.get(call_id)
    }

    /// Whether version `version` of artifact `id` was deleted (web `rich.js` `InlineArtifact`): the
    /// artifact is listed as deleted (`artifactsEnded`) at or above that version, and `artifacts` no
    /// longer has that version. Uses `SessionArtifact::version_list` when the server sent it; falls
    /// back to `current - versions + 1 ..= current` only when `version_list` is empty.
    pub fn artifact_deleted(
        &self,
        id: &str,
        version: u32,
        artifacts: &[pp_protocol::types::SessionArtifact],
    ) -> bool {
        let Some(&ended) = self.artifacts_ended.get(id) else {
            return false;
        };
        let has_version = artifacts.iter().any(|artifact| {
            if artifact.id != id {
                return false;
            }
            if !artifact.version_list.is_empty() {
                return artifact.version_list.contains(&version);
            }
            version <= artifact.current
                && (artifact.versions == 0
                    || version > artifact.current.saturating_sub(artifact.versions))
        });
        u64::from(version) <= ended && !has_version
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClientEntry, ServerEvent, SessionArtifact, SessionListItem, ViewPayload,
    };
    use serde_json::json;

    use crate::{AppState, apply_server_event};

    use super::*;

    const ROOM: u64 = 7;

    fn view(value: serde_json::Value) -> ServerEvent {
        let mut value = value;
        value["conversation"] = json!({"id": ROOM, "title": "T", "cwd": "/w"});
        let payload: ViewPayload = serde_json::from_value(value).expect("view payload");
        ServerEvent::View(Box::new(payload))
    }

    fn user(id: u64) -> serde_json::Value {
        json!({"kind": "user", "id": id, "text": format!("row {id}")})
    }

    fn room(state: &AppState) -> &RoomState {
        state.rooms.get(&ROOM).expect("room")
    }

    fn assistant_calls(id: u64, calls: &[&str]) -> serde_json::Value {
        let blocks: Vec<_> = calls
            .iter()
            .map(|id| json!({"type": "toolCall", "id": id, "name": "bash", "args": {}}))
            .collect();
        json!({"kind": "assistant", "id": id, "blocks": blocks})
    }

    #[test]
    fn paired_calls_follow_replacements_order_trims_and_resync() {
        let mut state = AppState::default();
        apply_server_event(
            &mut state,
            view(json!({
                "full": true, "order": [1, 2],
                "entries": [assistant_calls(1, &["a", "a", "b", ""]), assistant_calls(2, &["a"])]
            })),
        );
        assert!(room(&state).entries.has_paired_call("a"));
        assert!(room(&state).entries.has_paired_call("b"));
        assert!(!room(&state).entries.has_paired_call(""));
        assert_eq!(room(&state).entries.unfinished_call_count(), 5);

        apply_server_event(
            &mut state,
            view(json!({"full": false, "entries": [assistant_calls(1, &["c"])]})),
        );
        assert!(room(&state).entries.has_paired_call("a"));
        assert!(!room(&state).entries.has_paired_call("b"));
        assert!(room(&state).entries.has_paired_call("c"));
        assert_eq!(room(&state).entries.unfinished_call_count(), 2);

        apply_server_event(&mut state, view(json!({"full": false, "order": [1]})));
        assert!(!room(&state).entries.has_paired_call("a"));
        assert!(room(&state).entries.has_paired_call("c"));

        apply_server_event(
            &mut state,
            view(json!({"full": false, "orderFrom": 2, "order": []})),
        );
        assert!(state.resync_needed);
        assert!(!room(&state).entries.has_paired_call("c"));
        assert_eq!(room(&state).entries.unfinished_call_count(), 0);
    }

    #[test]
    fn unfinished_calls_ignore_empty_results_and_wait_for_last_duplicate_result_removal() {
        let mut entries = crate::RoomEntries::default();
        let result = |id, call_id: &str| ClientEntry::ToolResult {
            id,
            call_id: call_id.into(),
            name: "bash".into(),
            text: String::new(),
            is_error: false,
            at: None,
            details: None,
            clipped: None,
            images: None,
            partial: None,
        };
        entries.insert(2, result(2, "a"));
        entries.insert(3, result(3, "a"));
        entries.insert(4, result(4, ""));
        let calls = assistant_calls(1, &["a", "a", ""]);
        entries.insert(1, serde_json::from_value(calls).expect("assistant"));
        assert_eq!(entries.unfinished_call_count(), 1);
        entries.remove(&2);
        assert_eq!(entries.unfinished_call_count(), 1);
        entries.insert(3, result(3, "other"));
        assert_eq!(entries.unfinished_call_count(), 3);
        entries.insert(5, result(5, "a"));
        assert_eq!(entries.unfinished_call_count(), 1);
        entries.retain(|id, _| *id == 1);
        assert_eq!(entries.unfinished_call_count(), 3);
    }

    #[test]
    fn paired_calls_survive_snapshot_collection_and_ignore_orphan_results() {
        let mut state = AppState::default();
        crate::apply_demo_scene(&mut state, "chat");
        let demo = &state.rooms[&101].entries;
        assert!(demo.has_paired_call("call_read_1"));
        let mut restored: crate::RoomEntries =
            demo.values().cloned().map(|e| (e.id(), e)).collect();
        assert!(restored.has_paired_call("call_read_1"));
        restored.remove(&2);
        assert!(restored.contains_key(&3), "the result remains loaded");
        assert!(!restored.has_paired_call("call_read_1"));
        assert!(!restored.has_paired_call("call_edit_2"));
    }

    fn three_fields() -> serde_json::Value {
        json!({
            "full": true,
            "decisions": {"call_1": {"allow": true, "by": "Ada", "userId": "u1", "at": 5}},
            "linkedPeers": {"session-abc": 12},
            "artifactsEnded": {"dash": 3},
        })
    }

    #[test]
    fn b110b_p275_full_view_keeps_decisions_linked_peers_and_artifacts_ended() {
        let mut state = AppState::default();
        apply_server_event(&mut state, view(three_fields()));
        let room = room(&state);
        let decision = room.decision("call_1").expect("decision");
        assert!(decision.allow);
        assert_eq!(decision.by, "Ada");
        assert!(room.decision("call_2").is_none());
        assert_eq!(room.linked_session("session-abc"), Some(12));
        assert_eq!(room.linked_session("session-xyz"), None);
        assert_eq!(room.artifacts_ended.get("dash"), Some(&3));
    }

    #[test]
    fn b110b_p275_delta_without_the_fields_keeps_them() {
        let mut state = AppState::default();
        apply_server_event(&mut state, view(three_fields()));
        apply_server_event(&mut state, view(json!({"full": false})));
        let room = room(&state);
        assert!(room.decision("call_1").is_some_and(|d| d.allow));
        assert_eq!(room.linked_session("session-abc"), Some(12));
        assert_eq!(room.artifacts_ended.get("dash"), Some(&3));
    }

    #[test]
    fn b110b_p275_delta_with_new_decisions_replaces_them() {
        let mut state = AppState::default();
        apply_server_event(&mut state, view(three_fields()));
        apply_server_event(
            &mut state,
            view(json!({
                "full": false,
                "decisions": {"call_2": {"allow": false, "by": "Lancet", "at": 9, "ask": true}},
            })),
        );
        let room = room(&state);
        assert!(
            room.decision("call_1").is_none(),
            "the new map replaces the old one"
        );
        let decision = room.decision("call_2").expect("decision");
        assert!(!decision.allow && decision.ask);
        assert_eq!(room.linked_session("session-abc"), Some(12));
        assert_eq!(room.artifacts_ended.get("dash"), Some(&3));
    }

    #[test]
    fn b110b_p275_full_view_without_the_fields_empties_them() {
        let mut state = AppState::default();
        apply_server_event(&mut state, view(three_fields()));
        apply_server_event(&mut state, view(json!({"full": true})));
        let room = room(&state);
        assert!(room.decisions.is_empty());
        assert!(room.linked_peers.is_empty());
        assert!(room.artifacts_ended.is_empty());
    }

    fn artifact(id: &str, current: u32, versions: u32) -> SessionArtifact {
        SessionArtifact {
            id: id.into(),
            current,
            versions,
            ..SessionArtifact::default()
        }
    }

    #[test]
    fn b110b_p275_artifact_deleted_when_its_version_is_gone() {
        let mut state = AppState::default();
        apply_server_event(&mut state, view(three_fields()));
        let room = room(&state);
        assert!(room.artifact_deleted("dash", 2, &[]));
        assert!(room.artifact_deleted("dash", 3, &[artifact("other", 2, 2)]));
        // Made again after the delete: its versions go on after 3, and 2 stays deleted.
        assert!(room.artifact_deleted("dash", 2, &[artifact("dash", 4, 1)]));
        assert!(
            !room.artifact_deleted("dash", 4, &[]),
            "a version above the end is not deleted"
        );
        assert!(
            !room.artifact_deleted("chart", 1, &[]),
            "an artifact never deleted"
        );
    }

    #[test]
    fn b110b_p275_artifact_not_deleted_while_its_version_is_listed() {
        let mut state = AppState::default();
        apply_server_event(&mut state, view(three_fields()));
        let room = room(&state);
        assert!(!room.artifact_deleted("dash", 2, &[artifact("dash", 3, 3)]));
        assert!(!room.artifact_deleted("dash", 2, &[artifact("dash", 2, 0)]));
    }

    fn with_history(state: &mut AppState) {
        let room = state.rooms.get_mut(&ROOM).expect("room");
        room.history_entries = (1..=3)
            .map(|id| serde_json::from_value::<ClientEntry>(user(id)).expect("entry"))
            .collect();
        room.history_has_more = true;
        room.history_next_before = Some(1);
    }

    #[test]
    fn b110b_t07_full_view_with_a_new_first_row_drops_the_history() {
        let mut state = AppState::default();
        apply_server_event(
            &mut state,
            view(json!({"full": true, "order": [4, 5], "entries": [user(4), user(5)]})),
        );
        with_history(&mut state);

        // Same context again (a reconnect): the history stays.
        apply_server_event(
            &mut state,
            view(json!({"full": true, "order": [4, 5, 6], "entries": [user(4), user(5), user(6)]})),
        );
        assert_eq!(room(&state).history_entries.len(), 3);

        // A compaction: the context starts at a new row.
        apply_server_event(
            &mut state,
            view(json!({"full": true, "order": [7, 8], "entries": [user(7), user(8)]})),
        );
        let room = room(&state);
        assert!(room.history_entries.is_empty());
        assert!(!room.history_has_more);
        assert_eq!(room.history_next_before, None);
    }

    #[test]
    fn b110b_t07_delta_with_a_new_first_row_drops_the_history() {
        let mut state = AppState::default();
        apply_server_event(
            &mut state,
            view(json!({"full": true, "order": [4, 5], "entries": [user(4), user(5)]})),
        );
        with_history(&mut state);

        apply_server_event(
            &mut state,
            view(json!({"full": false, "order": [6], "orderFrom": 2, "entries": [user(6)]})),
        );
        assert_eq!(
            room(&state).history_entries.len(),
            3,
            "an appended row keeps the history"
        );

        apply_server_event(
            &mut state,
            view(json!({"full": false, "order": [9], "orderFrom": 0, "entries": [user(9)]})),
        );
        let room = room(&state);
        assert!(room.history_entries.is_empty());
        assert!(!room.history_has_more);
        assert_eq!(room.history_next_before, None);
    }

    #[test]
    fn b110b_p276_sessions_event_keeps_card_linked_reports_and_worktree_released() {
        let item: SessionListItem = serde_json::from_value(json!({
            "id": 12, "title": "Worker", "cwd": "/w", "waiting": true,
            "card": {"title": "Pick a plan", "at": 1_700_000_000_000_u64, "conversationId": 14},
            "linkedReports": false,
            "worktreeReleased": {"branch": "pocket/w-1", "source": "/w", "at": 1, "state": "released", "trigger": "accept"},
        }))
        .expect("session list item");
        let mut state = AppState::default();
        apply_server_event(&mut state, ServerEvent::Sessions(vec![item]));
        let kept = &state.sessions[0];
        assert_eq!(
            kept.card.as_ref().map(|card| card.title.as_str()),
            Some("Pick a plan")
        );
        assert_eq!(kept.linked_reports, Some(false));
        assert!(
            kept.worktree_released
                .as_ref()
                .is_some_and(|w| w.is_released())
        );
    }

    fn text(text: &str) -> ClientBlock {
        ClientBlock::Text { text: text.into() }
    }

    fn delta(value: serde_json::Value) -> LiveMessagePayload {
        serde_json::from_value(value).expect("live message")
    }

    fn live_view(message: serde_json::Value) -> ServerEvent {
        view(
            json!({"full": false, "live": {"busy": true, "generation": {"attempt": 1, "message": message}}}),
        )
    }

    /// ST-08: the proof of the issue. A delta that adds at 12 to a 5-character block made
    /// `"Hello world"`; it is refused and the block stays.
    #[test]
    fn t13_st08_delta_with_a_wrong_from_is_refused() {
        let mut blocks = vec![text("Hello")];
        let result = apply_live_message_delta(
            &mut blocks,
            &delta(json!({"keep": 0, "blocks": [{"type": "text", "from": 12, "text": " world"}]})),
        );
        assert_eq!(
            result,
            Err(LiveMisfit::WrongFrom {
                index: 0,
                from: 12,
                len: 5
            })
        );
        assert_eq!(blocks, vec![text("Hello")]);
    }

    #[test]
    fn t13_st08_delta_with_keep_past_the_blocks_is_refused() {
        let mut blocks = vec![text("Hello")];
        let result = apply_live_message_delta(
            &mut blocks,
            &delta(json!({"keep": 3, "blocks": [{"type": "text", "text": "late"}]})),
        );
        assert_eq!(result, Err(LiveMisfit::KeepPastEnd { keep: 3, had: 1 }));
        assert_eq!(blocks, vec![text("Hello")]);
    }

    #[test]
    fn t13_st08_delta_that_changes_the_block_type_is_refused() {
        let thinking = ClientBlock::Thinking {
            text: "Plan".into(),
            redacted: None,
            partial: None,
        };
        let mut blocks = vec![thinking.clone(), text("Hi")];
        let result = apply_live_message_delta(
            &mut blocks,
            &delta(json!({"keep": 0, "blocks": [{"type": "text", "from": 4, "text": "!"}]})),
        );
        assert_eq!(result, Err(LiveMisfit::TypeChanged { index: 0 }));
        assert_eq!(blocks, vec![thinking.clone(), text("Hi")]);

        // Text added to a block that is not there.
        let result = apply_live_message_delta(
            &mut blocks,
            &delta(json!({"keep": 2, "blocks": [{"type": "text", "from": 0, "text": "new"}]})),
        );
        assert_eq!(result, Err(LiveMisfit::TypeChanged { index: 2 }));

        // Only the first block can add text.
        let result = apply_live_message_delta(
            &mut blocks,
            &delta(json!({"keep": 1, "blocks": [
                {"type": "text", "from": 2, "text": "!"},
                {"type": "text", "from": 0, "text": "?"},
            ]})),
        );
        assert_eq!(result, Err(LiveMisfit::PartialAfterFirst { index: 2 }));
        assert_eq!(blocks, vec![thinking, text("Hi")]);
    }

    /// ST-08: the server counts in UTF-16 units. An emoji is 2 units (a surrogate pair) and 4
    /// UTF-8 bytes; a count in characters (4) or bytes (7) does not fit.
    #[test]
    fn t13_st08_emoji_delta_in_utf16_units_applies() {
        let mut blocks = vec![text("Hi 👋")];
        for wrong in [4, 7] {
            let result = apply_live_message_delta(
                &mut blocks,
                &delta(
                    json!({"keep": 0, "blocks": [{"type": "text", "from": wrong, "text": "!"}]}),
                ),
            );
            assert!(result.is_err(), "from {wrong} must not fit");
        }
        apply_live_message_delta(
            &mut blocks,
            &delta(json!({"keep": 0, "blocks": [
                {"type": "text", "from": 5, "text": " 🎉 ok"},
                {"type": "toolCall", "id": "c1", "name": "bash", "args": {}},
            ]})),
        )
        .expect("the delta fits");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0], text("Hi 👋 🎉 ok"));
        assert!(matches!(&blocks[1], ClientBlock::ToolCall { id, .. } if id == "c1"));

        // Whole blocks after `keep` replace the ones the window had.
        apply_live_message_delta(
            &mut blocks,
            &delta(json!({"keep": 1, "blocks": [{"type": "text", "text": "done"}]})),
        )
        .expect("the delta fits");
        assert_eq!(blocks, vec![text("Hi 👋 🎉 ok"), text("done")]);
    }

    /// ST-08: a misfit in a view keeps the blocks and asks for a full view; a fit does not.
    #[test]
    fn t13_st08_misfit_view_keeps_the_blocks_and_asks_for_a_resync() {
        let mut state = AppState::default();
        apply_server_event(
            &mut state,
            live_view(json!({"blocks": [{"type": "text", "text": "Hello"}]})),
        );
        apply_server_event(
            &mut state,
            live_view(
                json!({"keep": 0, "blocks": [{"type": "text", "from": 5, "text": " there"}]}),
            ),
        );
        assert!(!state.resync_needed);
        assert_eq!(room(&state).live_blocks, vec![text("Hello there")]);

        apply_server_event(
            &mut state,
            live_view(json!({"keep": 0, "blocks": [{"type": "text", "from": 30, "text": "!"}]})),
        );
        assert!(state.resync_needed, "a misfit asks for a full view");
        assert_eq!(room(&state).live_blocks, vec![text("Hello there")]);
        assert!(room(&state).live.busy, "the rest of the view is applied");
    }

    /// ST-08: a run whose attempt has no message yet (a retry) shows no blocks of the attempt
    /// before; the next message comes whole.
    #[test]
    fn t13_st08_generation_without_a_message_clears_the_blocks() {
        let mut state = AppState::default();
        apply_server_event(
            &mut state,
            live_view(json!({"blocks": [{"type": "text", "text": "First try"}]})),
        );
        assert_eq!(room(&state).live_blocks, vec![text("First try")]);

        apply_server_event(
            &mut state,
            view(json!({"full": false, "live": {"busy": true, "generation": {"attempt": 2}}})),
        );
        assert!(room(&state).live_blocks.is_empty());
        assert!(!state.resync_needed);

        apply_server_event(
            &mut state,
            live_view(json!({"blocks": [{"type": "text", "text": "Second"}]})),
        );
        assert_eq!(room(&state).live_blocks, vec![text("Second")]);
    }

    #[test]
    fn t32_x70_artifact_deleted_uses_exact_version_list() {
        let mut state = AppState::default();
        apply_server_event(
            &mut state,
            view(json!({
                "full": true,
                "artifacts": [{
                    "id": "dash",
                    "title": "Metrics Dashboard",
                    "type": "text/html",
                    "versions": [
                        {"version": 1, "size": 100, "createdAt": 1},
                        {"version": 5, "size": 200, "createdAt": 2}
                    ]
                }],
                "artifactsEnded": {"dash": 5},
            })),
        );
        let room = room(&state);
        assert!(
            !room.artifact_deleted("dash", 1, &room.artifacts),
            "v1 is in the server's exact version list and must not be marked deleted"
        );
        assert!(
            room.artifact_deleted("dash", 4, &room.artifacts),
            "v4 is absent from the exact version list [1, 5] and must be marked deleted"
        );
        assert!(
            room.artifact_deleted("dash", 2, &room.artifacts),
            "v2 is absent from the exact version list [1, 5] and must be marked deleted"
        );
        assert!(
            !room.artifact_deleted("dash", 5, &room.artifacts),
            "v5 is in the exact version list and must not be marked deleted"
        );
        assert!(
            !room.artifact_deleted("dash", 6, &room.artifacts),
            "v6 is above artifactsEnded and must not be marked deleted"
        );
    }

    /// P-272: protocol-6 `orderFrom` keeps the existing prefix and entries on both incremental
    /// updates and `have`-resumed full views, completes light (`partial`) entries without
    /// downgrading whole entries, and requests a full resync on a gap.
    #[test]
    fn b210a_p272_order_from_keeps_prefix() {
        let mut state = AppState::default();

        // 1. Light first view (p>=5): entry 2 arrives partial, followed by whole update.
        apply_server_event(
            &mut state,
            view(json!({
                "full": true,
                "order": [1, 2],
                "entries": [
                    user(1),
                    {
                        "kind": "assistant",
                        "id": 2,
                        "partial": true,
                        "blocks": [{"type": "thinking", "text": "", "partial": true}]
                    }
                ]
            })),
        );
        assert!(is_entry_partial(room(&state).entries.get(&2).unwrap()));

        apply_server_event(
            &mut state,
            view(json!({
                "full": false,
                "entries": [
                    {
                        "kind": "assistant",
                        "id": 2,
                        "blocks": [
                            {"type": "thinking", "text": "Full thought"},
                            {"type": "text", "text": "Full answer"}
                        ]
                    }
                ]
            })),
        );
        assert!(!is_entry_partial(room(&state).entries.get(&2).unwrap()));

        // 2. Incremental `orderFrom` keeps prefix [1, 2] and appends [3].
        apply_server_event(
            &mut state,
            view(json!({
                "full": false,
                "order": [3],
                "orderFrom": 2,
                "entries": [user(3)]
            })),
        );
        assert_eq!(room(&state).order, vec![1, 2, 3]);
        assert!(room(&state).entries.contains_key(&1));
        assert!(room(&state).entries.contains_key(&2));
        assert!(room(&state).entries.contains_key(&3));

        // 3. `have`-resumed `full: true` view with `orderFrom: 3` keeps prefix [1, 2, 3] and
        //    kept entries, appending [4].
        apply_server_event(
            &mut state,
            view(json!({
                "full": true,
                "order": [4],
                "orderFrom": 3,
                "entries": [user(4)]
            })),
        );
        assert!(!state.resync_needed);
        assert_eq!(room(&state).order, vec![1, 2, 3, 4]);
        assert_eq!(room(&state).entries.len(), 4);

        // 4. `have`-resumed `full: true` with nothing new keeps entries and order untouched.
        let rev_before = room(&state).entries_rev;
        apply_server_event(
            &mut state,
            view(json!({
                "full": true,
                "order": [],
                "orderFrom": 4,
                "entries": []
            })),
        );
        assert_eq!(room(&state).entries_rev, rev_before);
        assert_eq!(room(&state).order, vec![1, 2, 3, 4]);
        assert_eq!(room(&state).entries.len(), 4);

        // 5. Reconnect `full: true` with a light (`partial`) copy of already-whole entry 2 does
        //    not overwrite the whole copy.
        apply_server_event(
            &mut state,
            view(json!({
                "full": true,
                "order": [1, 2, 3, 4],
                "entries": [
                    {
                        "kind": "assistant",
                        "id": 2,
                        "partial": true,
                        "blocks": [{"type": "thinking", "text": "", "partial": true}]
                    }
                ]
            })),
        );
        assert!(!is_entry_partial(room(&state).entries.get(&2).unwrap()));

        // 6. A gap (`orderFrom` past current order length) clears the room and flags resync.
        apply_server_event(
            &mut state,
            view(json!({
                "full": true,
                "order": [9],
                "orderFrom": 8,
                "entries": [user(9)]
            })),
        );
        assert!(state.resync_needed, "orderFrom gap must request a full resync");
        assert!(room(&state).order.is_empty());
        assert!(room(&state).entries.is_empty());
    }

    fn t15_view_of(conv: u64, value: serde_json::Value) -> ServerEvent {
        let mut value = value;
        value["conversation"] = json!({"id": conv, "title": "T", "cwd": "/w"});
        let payload: ViewPayload = serde_json::from_value(value).expect("view payload");
        ServerEvent::View(Box::new(payload))
    }

    /// Shows room `conv` as the person does: it becomes the active session, then its view comes.
    fn t15_show(state: &mut AppState, conv: u64, value: serde_json::Value) {
        state.active_session = Some(conv);
        apply_server_event(state, t15_view_of(conv, value));
    }

    fn t15_ids(room: &RoomState) -> Vec<u64> {
        let mut ids: Vec<u64> = room.entries.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// ST-16 (web `view-merge.js` `mergeView`): a full view of the same session, as after a
    /// reconnect, brings only the newest entries. The entries loaded before with "Show earlier"
    /// stay, and the anchor of the next earlier page does not move back.
    #[test]
    fn t15_st16_full_view_keeps_older_loaded_entries() {
        let mut state = AppState::default();
        let order: Vec<u64> = (1..=200).collect();
        let newest: Vec<serde_json::Value> = (121..=200).map(user).collect();
        t15_show(
            &mut state,
            ROOM,
            json!({"full": true, "order": order, "entries": newest}),
        );
        let earlier = (61..=120)
            .map(|id| serde_json::from_value::<ClientEntry>(user(id)).expect("entry"))
            .collect();
        let room_mut = state.rooms.get_mut(&ROOM).expect("room");
        assert!(crate::apply_context_page(room_mut, 121, earlier));
        assert_eq!(crate::loaded_from(room(&state)), 60);

        // The reconnect: 5 new rows, and only the newest 65 entries come.
        let order: Vec<u64> = (1..=205).collect();
        let newest: Vec<serde_json::Value> = (141..=205).map(user).collect();
        t15_show(
            &mut state,
            ROOM,
            json!({"full": true, "order": order, "entries": newest}),
        );
        let room = room(&state);
        assert_eq!(t15_ids(room), (61..=205).collect::<Vec<_>>());
        assert_eq!(crate::loaded_from(room), 60);
        assert_eq!(crate::earlier_anchor(room), Some(61));
    }

    fn t15_big_room(state: &mut AppState) {
        let order: Vec<u64> = (1..=2000).collect();
        let entries: Vec<serde_json::Value> = (1..=2000).map(user).collect();
        t15_show(
            state,
            ROOM,
            json!({"full": true, "order": order, "entries": entries}),
        );
    }

    /// ST-16 (web `view-cache.js` `KEPT_PER_SESSION`): a room the person left keeps at most its
    /// newest 1500 entries, and its pre-compaction history goes (web `navigate`: `history: null`).
    /// The room that shows keeps all of its entries.
    #[test]
    fn t15_st16_room_prunes_over_limit() {
        let mut state = AppState::default();
        t15_big_room(&mut state);
        with_history(&mut state);
        t15_show(
            &mut state,
            ROOM,
            json!({
                "full": false,
                "entries": [assistant_calls(500, &["old", "shared"]), assistant_calls(501, &["shared"])]
            }),
        );
        assert!(room(&state).entries.has_paired_call("old"));
        assert_eq!(room(&state).entries.len(), 2000, "the shown room keeps all");
        assert_eq!(room(&state).history_entries.len(), 3);

        t15_show(
            &mut state,
            8,
            json!({"full": true, "order": [1], "entries": [user(1)]}),
        );
        let left = room(&state);
        assert!(!left.entries.has_paired_call("old"));
        assert!(left.entries.has_paired_call("shared"));
        assert_eq!(left.entries.len(), 1500);
        assert_eq!(t15_ids(left), (501..=2000).collect::<Vec<_>>());
        assert_eq!(left.order.len(), 2000, "the order stays whole");
        assert_eq!(crate::loaded_from(left), 500);
        assert!(left.history_entries.is_empty());
        assert!(!left.history_has_more);
        assert_eq!(left.entry_revs.len(), 1500);
    }

    fn t15_huge_room(state: &mut AppState, conv: u64) {
        let text = "x".repeat(6_000_000);
        t15_show(
            state,
            conv,
            json!({"full": true, "order": [1], "entries": [{"kind": "user", "id": 1, "text": text}]}),
        );
    }

    /// ST-16 (web `view-cache.js` `trimKept`): the rooms the person left may keep about 16 M
    /// characters in all. Over that, the room shown longest ago goes first. The room that shows
    /// stays.
    #[test]
    fn t15_st16_rooms_over_budget_evict_least_recent() {
        let mut state = AppState::default();
        for conv in [1, 2, 3] {
            t15_huge_room(&mut state, conv);
        }
        assert_eq!(state.rooms.len(), 3, "12 M characters left: all stay");
        t15_show(
            &mut state,
            4,
            json!({"full": true, "order": [1], "entries": [user(1)]}),
        );
        let mut kept: Vec<u64> = state.rooms.keys().copied().collect();
        kept.sort_unstable();
        assert_eq!(kept, vec![2, 3, 4], "18 M characters left: room 1 goes");

        // Room 2 shows again: it stays, and the least recent left room now is 3.
        t15_show(&mut state, 2, json!({"full": false}));
        t15_huge_room(&mut state, 5);
        assert_eq!(state.rooms.len(), 4, "rooms 3, 2 and 4 left: 12 M characters");
        t15_huge_room(&mut state, 6);
        let mut kept: Vec<u64> = state.rooms.keys().copied().collect();
        kept.sort_unstable();
        assert_eq!(kept, vec![2, 4, 5, 6]);
    }

    fn t15_chat(full: bool, ids: std::ops::RangeInclusive<u32>) -> ServerEvent {
        let messages: Vec<serde_json::Value> = ids
            .map(|n| json!({"id": format!("m{n}"), "name": "Ada", "text": format!("hi {n}"), "at": n}))
            .collect();
        let chat = serde_json::from_value(json!({
            "conversationId": ROOM,
            "full": full,
            "messages": messages,
        }))
        .expect("chat event");
        ServerEvent::Chat(chat)
    }

    /// ST-16 (web `people-state.js` `CHAT_LIMIT`): a room keeps its newest 500 chat messages.
    #[test]
    fn t15_st16_chat_is_capped() {
        let mut state = AppState::default();
        apply_server_event(&mut state, t15_chat(true, 1..=600));
        let chat = &room(&state).chat;
        assert_eq!(chat.len(), 500);
        assert_eq!(chat[0].id, "m101");
        assert_eq!(chat[499].id, "m600");

        apply_server_event(&mut state, t15_chat(false, 601..=610));
        let chat = &room(&state).chat;
        assert_eq!(chat.len(), 500);
        assert_eq!(chat[0].id, "m111");
        assert_eq!(chat[499].id, "m610");
    }
}
