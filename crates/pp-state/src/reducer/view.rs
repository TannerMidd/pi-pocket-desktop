use pp_protocol::types::{ClientBlock, LiveBlockItem, LiveMessagePayload, ViewPayload};

use crate::state::RoomState;

/// Converts a UTF-16 code unit offset (as emitted by JS/Node servers) into a valid
/// UTF-8 byte boundary inside `s`, clamping cleanly to `s.len()`.
fn utf16_offset_to_byte_index(s: &str, utf16_offset: usize) -> usize {
    if s.is_ascii() {
        return utf16_offset.min(s.len());
    }
    let mut utf16_seen = 0usize;
    for (byte_idx, ch) in s.char_indices() {
        if utf16_seen >= utf16_offset {
            return byte_idx;
        }
        utf16_seen += ch.len_utf16();
    }
    s.len()
}

/// Replaces the tail of `existing` starting at offset `from` with `delta`.
fn splice_text(existing: &mut String, from: usize, delta: &str) {
    let byte_idx = utf16_offset_to_byte_index(existing, from);
    existing.truncate(byte_idx);
    existing.push_str(delta);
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

/// Applies either a full block replacement (`keep: None`) or an incremental delta
/// (`keep: Some(k)`, splicing `from`-offset `Text` / `Thinking` updates) to `blocks`.
pub fn apply_live_message_delta(blocks: &mut Vec<ClientBlock>, payload: &LiveMessagePayload) {
    let Some(keep) = payload.keep else {
        blocks.clear();
        blocks.reserve(payload.blocks.len());
        for item in &payload.blocks {
            blocks.push(live_item_to_client_block(item));
        }
        return;
    };

    let base = keep.min(blocks.len());
    for (offset, item) in payload.blocks.iter().enumerate() {
        let idx = base + offset;
        match item {
            LiveBlockItem::Text {
                from: Some(from),
                text,
            } => {
                if let Some(ClientBlock::Text { text: existing }) = blocks.get_mut(idx) {
                    splice_text(existing, *from, text);
                } else {
                    let block = ClientBlock::Text { text: text.clone() };
                    if idx < blocks.len() {
                        blocks[idx] = block;
                    } else {
                        blocks.push(block);
                    }
                }
            }
            LiveBlockItem::Thinking {
                from: Some(from),
                text,
                redacted,
                partial,
            } => {
                if let Some(ClientBlock::Thinking {
                    text: existing,
                    redacted: existing_redacted,
                    partial: existing_partial,
                }) = blocks.get_mut(idx)
                {
                    splice_text(existing, *from, text);
                    *existing_redacted = *redacted;
                    *existing_partial = *partial;
                } else {
                    let block = ClientBlock::Thinking {
                        text: text.clone(),
                        redacted: *redacted,
                        partial: *partial,
                    };
                    if idx < blocks.len() {
                        blocks[idx] = block;
                    } else {
                        blocks.push(block);
                    }
                }
            }
            other => {
                let block = live_item_to_client_block(other);
                if idx < blocks.len() {
                    blocks[idx] = block;
                } else {
                    blocks.push(block);
                }
            }
        }
    }

    let final_len = base + payload.blocks.len();
    if blocks.len() > final_len {
        blocks.truncate(final_len);
    }
}

pub(super) fn apply_view_payload(room: &mut RoomState, view: ViewPayload) {
    room.header = view.conversation;
    let first_before = room.order.first().copied();

    if view.full {
        room.entries.clear();
        room.entry_revs.clear();
        room.order.clear();
        room.live_blocks.clear();
        room.entries_rev = room.entries_rev.wrapping_add(1);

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

    if !view.entries.is_empty() {
        room.entries_rev = room.entries_rev.wrapping_add(1);
        for entry in view.entries {
            let eid = entry.id();
            let rev = room.entry_revs.entry(eid).or_insert(0);
            *rev = rev.wrapping_add(1);
            room.entries.insert(eid, entry);
        }
    }

    if let Some(order_slice) = view.order {
        if let Some(from) = view.order_from {
            let start = from.min(room.order.len());
            room.order.truncate(start);
            room.order.extend(order_slice);
        } else {
            room.order = order_slice;
        }
    } else if view.full && room.order.is_empty() && !room.entries.is_empty() {
        let mut ids: Vec<u64> = room.entries.keys().copied().collect();
        ids.sort_unstable();
        room.order = ids;
    }

    // A new first row of the order is a new context (a compaction): the history loaded before it
    // ends at the old context, so it goes, and "Show earlier history" asks again from the new start.
    if room.order.first().copied() != first_before {
        room.history_entries.clear();
        room.history_has_more = false;
        room.history_next_before = None;
    }

    if let Some(generation) = &view.live.generation {
        if let Some(msg) = &generation.message {
            apply_live_message_delta(&mut room.live_blocks, msg);
        }
    } else {
        room.live_blocks.clear();
    }

    room.live = view.live;
    room.agent = view.agent;
    room.stats = view.stats;
    room.clients = view.clients;
    room.viewers = view.viewers;
    room.approvals = view.approvals;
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
    /// longer has that version. `SessionArtifact` keeps only the count and the newest version, so a
    /// listed artifact has the versions `current - versions + 1 ..= current`.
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
            artifact.id == id
                && version <= artifact.current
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
}
