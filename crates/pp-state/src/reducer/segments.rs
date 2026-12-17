use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ClientBlock, ClientEntry, ClientToolSlot};
use serde_json::Value;

use crate::state::RoomState;

/// A single thinking block or tool execution inside a collapsible `ActivityGroup`.
#[derive(Debug, Clone)]
pub enum ActivityItem<'a> {
    Thinking {
        entry_id: u64,
        block_index: usize,
        text: &'a str,
        redacted: bool,
        partial: bool,
    },
    Tool {
        entry_id: u64,
        call_id: &'a str,
        name: &'a str,
        args: &'a Value,
        result: Option<&'a ClientEntry>,
        live_slot: Option<&'a ClientToolSlot>,
        is_error: bool,
        is_running: bool,
    },
    OrphanToolResult {
        entry: &'a ClientEntry,
    },
}

/// High-level segmented transcript items for clean rendering in the conversation pane.
#[derive(Debug, Clone)]
pub enum TranscriptSegment<'a> {
    Entry(&'a ClientEntry),
    ActivityGroup {
        id: String,
        items: Vec<ActivityItem<'a>>,
        total_tools: usize,
        has_error: bool,
        has_running: bool,
    },
}

struct PendingGroup<'a> {
    id: Option<String>,
    items: Vec<ActivityItem<'a>>,
    total_tools: usize,
    has_error: bool,
    has_running: bool,
}

impl<'a> PendingGroup<'a> {
    fn new() -> Self {
        Self {
            id: None,
            items: Vec::new(),
            total_tools: 0,
            has_error: false,
            has_running: false,
        }
    }

    fn ensure_id(&mut self, entry_id: u64) {
        if self.id.is_none() {
            self.id = Some(format!("group-{entry_id}"));
        }
    }

    fn flush(&mut self, out: &mut Vec<TranscriptSegment<'a>>) {
        if self.items.is_empty() {
            return;
        }
        out.push(TranscriptSegment::ActivityGroup {
            id: self.id.take().unwrap_or_else(|| "group-0".to_string()),
            items: std::mem::take(&mut self.items),
            total_tools: self.total_tools,
            has_error: self.has_error,
            has_running: self.has_running,
        });
        self.total_tools = 0;
        self.has_error = false;
        self.has_running = false;
    }
}

/// Collapses consecutive assistant thinking blocks, tool calls, and their corresponding
/// tool results into structured `TranscriptSegment::ActivityGroup`s while leaving
/// user turns, assistant prose responses, shell commands, and notices intact.
pub fn build_transcript_segments(room: &RoomState) -> Vec<TranscriptSegment<'_>> {
    let mut results_by_call_id: HashMap<&str, &ClientEntry> = HashMap::new();
    for entry in room.entries.values() {
        if let ClientEntry::ToolResult { call_id, .. } = entry
            && !call_id.is_empty()
        {
            results_by_call_id.insert(call_id.as_str(), entry);
        }
    }

    let mut live_tools_by_call_id: HashMap<&str, &ClientToolSlot> = HashMap::new();
    for slot in &room.live.tools {
        if !slot.call_id.is_empty() {
            live_tools_by_call_id.insert(slot.call_id.as_str(), slot);
        }
    }

    let mut consumed_results: HashSet<&str> = HashSet::new();
    let mut segments: Vec<TranscriptSegment<'_>> = Vec::new();
    let mut pending = PendingGroup::new();

    for entry_id in &room.order {
        let Some(entry) = room.entries.get(entry_id) else {
            continue;
        };

        match entry {
            ClientEntry::Assistant {
                id, blocks, error, ..
            } => {
                let has_text = blocks
                    .iter()
                    .any(|b| matches!(b, ClientBlock::Text { text } if !text.trim().is_empty()));
                let has_tools = blocks
                    .iter()
                    .any(|b| matches!(b, ClientBlock::ToolCall { .. }));
                let has_activity = blocks
                    .iter()
                    .any(|b| matches!(b, ClientBlock::Thinking { .. } | ClientBlock::ToolCall { .. }));

                if !has_text && error.is_none() && has_activity {
                    // Pure thinking/tool-calling turn: absorb entirely into the current ActivityGroup.
                    pending.ensure_id(*id);
                    for (block_idx, block) in blocks.iter().enumerate() {
                        match block {
                            ClientBlock::Thinking {
                                text,
                                redacted,
                                partial,
                            } => {
                                pending.items.push(ActivityItem::Thinking {
                                    entry_id: *id,
                                    block_index: block_idx,
                                    text: text.as_str(),
                                    redacted: redacted.unwrap_or(false),
                                    partial: partial.unwrap_or(false),
                                });
                            }
                            ClientBlock::ToolCall {
                                id: call_id,
                                name,
                                args,
                                partial,
                                ..
                            } => {
                                let result = results_by_call_id.get(call_id.as_str()).copied();
                                if result.is_some() {
                                    consumed_results.insert(call_id.as_str());
                                }
                                let live_slot =
                                    live_tools_by_call_id.get(call_id.as_str()).copied();
                                let is_error = matches!(
                                    result,
                                    Some(ClientEntry::ToolResult { is_error: true, .. })
                                );
                                let is_running = result.is_none()
                                    && (partial.unwrap_or(false)
                                        || live_slot.is_some_and(|s| {
                                            s.status.is_empty()
                                                || s.status.eq_ignore_ascii_case("running")
                                        }));

                                pending.total_tools += 1;
                                pending.has_error |= is_error;
                                pending.has_running |= is_running;
                                pending.items.push(ActivityItem::Tool {
                                    entry_id: *id,
                                    call_id: call_id.as_str(),
                                    name: name.as_str(),
                                    args,
                                    result,
                                    live_slot,
                                    is_error,
                                    is_running,
                                });
                            }
                            ClientBlock::Text { .. } | ClientBlock::Unknown => {}
                        }
                    }
                } else if has_tools && (has_text || error.is_some()) {
                    // Mixed turn containing both tools and prose: group the tools first, then emit the entry.
                    pending.ensure_id(*id);
                    for (block_idx, block) in blocks.iter().enumerate() {
                        match block {
                            ClientBlock::Thinking {
                                text,
                                redacted,
                                partial,
                            } => {
                                pending.items.push(ActivityItem::Thinking {
                                    entry_id: *id,
                                    block_index: block_idx,
                                    text: text.as_str(),
                                    redacted: redacted.unwrap_or(false),
                                    partial: partial.unwrap_or(false),
                                });
                            }
                            ClientBlock::ToolCall {
                                id: call_id,
                                name,
                                args,
                                partial,
                                ..
                            } => {
                                let result = results_by_call_id.get(call_id.as_str()).copied();
                                if result.is_some() {
                                    consumed_results.insert(call_id.as_str());
                                }
                                let live_slot =
                                    live_tools_by_call_id.get(call_id.as_str()).copied();
                                let is_error = matches!(
                                    result,
                                    Some(ClientEntry::ToolResult { is_error: true, .. })
                                );
                                let is_running = result.is_none()
                                    && (partial.unwrap_or(false)
                                        || live_slot.is_some_and(|s| {
                                            s.status.is_empty()
                                                || s.status.eq_ignore_ascii_case("running")
                                        }));

                                pending.total_tools += 1;
                                pending.has_error |= is_error;
                                pending.has_running |= is_running;
                                pending.items.push(ActivityItem::Tool {
                                    entry_id: *id,
                                    call_id: call_id.as_str(),
                                    name: name.as_str(),
                                    args,
                                    result,
                                    live_slot,
                                    is_error,
                                    is_running,
                                });
                            }
                            ClientBlock::Text { .. } | ClientBlock::Unknown => {}
                        }
                    }
                    pending.flush(&mut segments);
                    segments.push(TranscriptSegment::Entry(entry));
                } else {
                    pending.flush(&mut segments);
                    segments.push(TranscriptSegment::Entry(entry));
                }
            }
            ClientEntry::ToolResult {
                id,
                call_id,
                is_error,
                ..
            } => {
                if !call_id.is_empty() && consumed_results.contains(call_id.as_str()) {
                    // Already paired with its ToolCall inside the ActivityGroup.
                    continue;
                }
                pending.ensure_id(*id);
                pending.total_tools += 1;
                pending.has_error |= *is_error;
                pending
                    .items
                    .push(ActivityItem::OrphanToolResult { entry });
            }
            _ => {
                pending.flush(&mut segments);
                segments.push(TranscriptSegment::Entry(entry));
            }
        }
    }

    pending.flush(&mut segments);
    segments
}
