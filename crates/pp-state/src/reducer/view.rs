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
