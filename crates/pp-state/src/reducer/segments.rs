use std::collections::{HashMap, HashSet};
use std::ops::Range;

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

/// One part of the transcript in block order, as the web's `itemsOf` (`web/turns.js`) builds it.
///
/// An assistant entry that has thinking or tool calls splits into parts: each run of words is a
/// `Reply` with the range of its blocks, and its thinking and calls go into activity groups. An
/// activity group stays open across Pi's answers until words, an answer's end (a failure or a stop),
/// or another row close it. An entry with no thinking and no calls stays one `Segment(Entry)`.
#[derive(Debug, Clone)]
pub enum TranscriptPart<'a> {
    Segment(TranscriptSegment<'a>),
    /// Words of an assistant entry: `blocks` is a range of `entry`'s blocks. An empty range at the
    /// end of the blocks is the answer's end only (a failure or a stop after its last step).
    Reply {
        entry: &'a ClientEntry,
        blocks: Range<usize>,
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

    /// A group is named by the place where it starts, so its name stays the same as rows come in.
    fn ensure_id(&mut self, entry_id: u64, block_index: usize) {
        if self.id.is_none() {
            self.id = Some(if block_index == 0 {
                format!("group-{entry_id}")
            } else {
                format!("group-{entry_id}-{block_index}")
            });
        }
    }

    fn is_open(&self) -> bool {
        !self.items.is_empty()
    }

    fn flush(&mut self, out: &mut Vec<TranscriptPart<'a>>) {
        if self.items.is_empty() {
            self.id = None;
            return;
        }
        out.push(TranscriptPart::Segment(TranscriptSegment::ActivityGroup {
            id: self.id.take().unwrap_or_else(|| "group-0".to_string()),
            items: std::mem::take(&mut self.items),
            total_tools: self.total_tools,
            has_error: self.has_error,
            has_running: self.has_running,
        }));
        self.total_tools = 0;
        self.has_error = false;
        self.has_running = false;
    }
}

/// Which result belongs to which call, found in transcript order (`room.order`), never in the
/// order of a `HashMap`.
struct Pairing<'a> {
    /// `(assistant entry id, block index)` of a call -> its result entry.
    results: HashMap<(u64, usize), &'a ClientEntry>,
    /// Ids of the result entries that are shown with their call.
    consumed: HashSet<u64>,
    /// The last call that uses each call id: a live tool slot belongs to it only.
    last_call: HashMap<&'a str, (u64, usize)>,
}

/// A result pairs with a call before it that has no result yet. When a provider uses an id more
/// than once, the result goes to the newest answer that waits on that id, and inside one answer to
/// its first waiting call: each call gets the result that follows it.
fn pair_results(room: &RoomState) -> Pairing<'_> {
    struct Waiting {
        entry_id: u64,
        block_index: usize,
        answer: usize,
    }

    let mut waiting: HashMap<&str, Vec<Waiting>> = HashMap::new();
    let mut pairing = Pairing {
        results: HashMap::new(),
        consumed: HashSet::new(),
        last_call: HashMap::new(),
    };
    let mut answer = 0usize;

    for entry_id in &room.order {
        let Some(entry) = room.entries.get(entry_id) else {
            continue;
        };
        match entry {
            ClientEntry::Assistant { id, blocks, .. } => {
                answer += 1;
                for (block_index, block) in blocks.iter().enumerate() {
                    if let ClientBlock::ToolCall { id: call_id, .. } = block
                        && !call_id.is_empty()
                    {
                        waiting.entry(call_id.as_str()).or_default().push(Waiting {
                            entry_id: *id,
                            block_index,
                            answer,
                        });
                        pairing
                            .last_call
                            .insert(call_id.as_str(), (*id, block_index));
                    }
                }
            }
            ClientEntry::ToolResult { id, call_id, .. } if !call_id.is_empty() => {
                let Some(calls) = waiting.get_mut(call_id.as_str()) else {
                    continue;
                };
                let Some(newest) = calls.last().map(|w| w.answer) else {
                    continue;
                };
                let Some(at) = calls.iter().position(|w| w.answer == newest) else {
                    continue;
                };
                let call = calls.remove(at);
                pairing
                    .results
                    .insert((call.entry_id, call.block_index), entry);
                pairing.consumed.insert(*id);
            }
            _ => {}
        }
    }

    pairing
}

fn says(block: &ClientBlock) -> bool {
    matches!(block, ClientBlock::Text { text } if !text.trim().is_empty())
}

/// Splits the transcript into parts in block order (see `TranscriptPart`), as the web does.
pub fn build_transcript_parts(room: &RoomState) -> Vec<TranscriptPart<'_>> {
    let pairing = pair_results(room);

    let mut live_tools_by_call_id: HashMap<&str, &ClientToolSlot> = HashMap::new();
    for slot in &room.live.tools {
        if !slot.call_id.is_empty() {
            live_tools_by_call_id.insert(slot.call_id.as_str(), slot);
        }
    }

    let mut parts: Vec<TranscriptPart<'_>> = Vec::new();
    let mut pending = PendingGroup::new();

    for entry_id in &room.order {
        let Some(entry) = room.entries.get(entry_id) else {
            continue;
        };

        match entry {
            ClientEntry::Assistant {
                id,
                blocks,
                error,
                stop_reason,
                ..
            } => {
                let has_activity = blocks.iter().any(|b| {
                    matches!(
                        b,
                        ClientBlock::Thinking { .. } | ClientBlock::ToolCall { .. }
                    )
                });
                let has_end = error.as_deref().is_some_and(|e| !e.trim().is_empty())
                    || matches!(stop_reason.as_deref(), Some("error" | "aborted"));
                let has_words = blocks.iter().any(says);

                if !has_activity {
                    if has_words || has_end || !pending.is_open() {
                        // Words close the open group; a blank answer inside a group leaves it open.
                        pending.flush(&mut parts);
                        parts.push(TranscriptPart::Segment(TranscriptSegment::Entry(entry)));
                    }
                    continue;
                }

                // The run of words being read: from its first words to its last words so far.
                let mut words: Option<Range<usize>> = None;
                for (block_index, block) in blocks.iter().enumerate() {
                    match block {
                        ClientBlock::Thinking {
                            text,
                            redacted,
                            partial,
                        } => {
                            if let Some(range) = words.take() {
                                parts.push(TranscriptPart::Reply {
                                    entry,
                                    blocks: range,
                                });
                            }
                            pending.ensure_id(*id, block_index);
                            pending.items.push(ActivityItem::Thinking {
                                entry_id: *id,
                                block_index,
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
                            if let Some(range) = words.take() {
                                parts.push(TranscriptPart::Reply {
                                    entry,
                                    blocks: range,
                                });
                            }
                            let result = pairing.results.get(&(*id, block_index)).copied();
                            let live_slot = (pairing.last_call.get(call_id.as_str())
                                == Some(&(*id, block_index)))
                            .then(|| live_tools_by_call_id.get(call_id.as_str()).copied())
                            .flatten();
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

                            pending.ensure_id(*id, block_index);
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
                        block if says(block) => match words.as_mut() {
                            Some(range) => range.end = block_index + 1,
                            None => {
                                pending.flush(&mut parts);
                                words = Some(block_index..block_index + 1);
                            }
                        },
                        ClientBlock::Text { .. } | ClientBlock::Unknown => {}
                    }
                }

                let ends_in_words = words.is_some();
                if let Some(range) = words {
                    parts.push(TranscriptPart::Reply {
                        entry,
                        blocks: range,
                    });
                }
                if has_end {
                    // How it ended (a failure, a stop) shows after its last step and ends the group.
                    pending.flush(&mut parts);
                    if !ends_in_words {
                        parts.push(TranscriptPart::Reply {
                            entry,
                            blocks: blocks.len()..blocks.len(),
                        });
                    }
                }
            }
            ClientEntry::ToolResult { id, is_error, .. } => {
                if pairing.consumed.contains(id) {
                    // Shown with its call inside the activity group.
                    continue;
                }
                pending.ensure_id(*id, 0);
                pending.total_tools += 1;
                pending.has_error |= *is_error;
                pending.items.push(ActivityItem::OrphanToolResult { entry });
            }
            _ => {
                pending.flush(&mut parts);
                parts.push(TranscriptPart::Segment(TranscriptSegment::Entry(entry)));
            }
        }
    }

    pending.flush(&mut parts);
    parts
}

/// Collapses consecutive assistant thinking blocks, tool calls, and their corresponding
/// tool results into structured `TranscriptSegment::ActivityGroup`s while leaving
/// user turns, assistant prose responses, shell commands, and notices intact.
///
/// Built from `build_transcript_parts`: an assistant entry with words draws once, as an `Entry`
/// at the place of its first words, and draws its own thinking there. So its thinking leaves the
/// groups, and two groups that then meet join into one.
pub fn build_transcript_segments(room: &RoomState) -> Vec<TranscriptSegment<'_>> {
    let parts = build_transcript_parts(room);
    let replied: HashSet<u64> = parts
        .iter()
        .filter_map(|part| match part {
            TranscriptPart::Reply { entry, .. } => Some(entry.id()),
            TranscriptPart::Segment(_) => None,
        })
        .collect();

    let mut shown: HashSet<u64> = HashSet::new();
    let mut segments: Vec<TranscriptSegment<'_>> = Vec::new();
    for part in parts {
        match part {
            TranscriptPart::Reply { entry, .. } => {
                if shown.insert(entry.id()) {
                    segments.push(TranscriptSegment::Entry(entry));
                }
            }
            TranscriptPart::Segment(TranscriptSegment::ActivityGroup {
                id,
                items,
                total_tools,
                has_error,
                has_running,
            }) => {
                let items: Vec<ActivityItem<'_>> = items
                    .into_iter()
                    .filter(|item| {
                        !matches!(item, ActivityItem::Thinking { entry_id, .. } if replied.contains(entry_id))
                    })
                    .collect();
                if items.is_empty() {
                    continue;
                }
                if let Some(TranscriptSegment::ActivityGroup {
                    items: last_items,
                    total_tools: last_tools,
                    has_error: last_error,
                    has_running: last_running,
                    ..
                }) = segments.last_mut()
                {
                    last_items.extend(items);
                    *last_tools += total_tools;
                    *last_error |= has_error;
                    *last_running |= has_running;
                } else {
                    segments.push(TranscriptSegment::ActivityGroup {
                        id,
                        items,
                        total_tools,
                        has_error,
                        has_running,
                    });
                }
            }
            TranscriptPart::Segment(segment) => segments.push(segment),
        }
    }
    segments
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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

    fn words(text: &str) -> ClientBlock {
        ClientBlock::Text {
            text: text.to_string(),
        }
    }

    fn thinking(text: &str) -> ClientBlock {
        ClientBlock::Thinking {
            text: text.to_string(),
            redacted: None,
            partial: None,
        }
    }

    fn call(id: &str) -> ClientBlock {
        ClientBlock::ToolCall {
            id: id.to_string(),
            name: "bash".to_string(),
            args: json!({ "command": "ls" }),
            clipped: None,
            partial: None,
        }
    }

    fn assistant(id: u64, blocks: Vec<ClientBlock>) -> ClientEntry {
        ClientEntry::Assistant {
            id,
            blocks,
            stop_reason: None,
            error: None,
            model: None,
            provider: None,
            at: None,
            partial: None,
        }
    }

    fn result(id: u64, call_id: &str) -> ClientEntry {
        ClientEntry::ToolResult {
            id,
            call_id: call_id.to_string(),
            name: "bash".to_string(),
            text: format!("output {id}"),
            is_error: false,
            at: None,
            details: None,
            clipped: None,
            images: None,
            partial: None,
        }
    }

    fn room(entries: Vec<ClientEntry>) -> RoomState {
        let mut room = RoomState::default();
        for entry in entries {
            room.order.push(entry.id());
            room.entries.insert(entry.id(), entry);
        }
        room
    }

    /// A short, comparable picture of the parts: `E1` entry, `R2[0..1]` reply, `G(tools=2)`.
    fn picture(parts: &[TranscriptPart<'_>]) -> Vec<String> {
        parts
            .iter()
            .map(|part| match part {
                TranscriptPart::Segment(TranscriptSegment::Entry(entry)) => {
                    format!("E{}", entry.id())
                }
                TranscriptPart::Segment(TranscriptSegment::ActivityGroup {
                    total_tools, ..
                }) => {
                    format!("G(tools={total_tools})")
                }
                TranscriptPart::Reply { entry, blocks } => {
                    format!("R{}[{}..{}]", entry.id(), blocks.start, blocks.end)
                }
            })
            .collect()
    }

    fn segment_picture(segments: &[TranscriptSegment<'_>]) -> Vec<String> {
        segments
            .iter()
            .map(|segment| match segment {
                TranscriptSegment::Entry(entry) => format!("E{}", entry.id()),
                TranscriptSegment::ActivityGroup {
                    total_tools, items, ..
                } => {
                    format!("G(tools={total_tools}, items={})", items.len())
                }
            })
            .collect()
    }

    fn result_ids(segments: &[TranscriptSegment<'_>]) -> Vec<(u64, usize, Option<u64>)> {
        segments
            .iter()
            .filter_map(|segment| match segment {
                TranscriptSegment::ActivityGroup { items, .. } => Some(items),
                TranscriptSegment::Entry(_) => None,
            })
            .flatten()
            .filter_map(|item| match item {
                ActivityItem::Tool {
                    entry_id, result, ..
                } => Some((*entry_id, 0, result.map(ClientEntry::id))),
                ActivityItem::OrphanToolResult { entry } => Some((0, 1, Some(entry.id()))),
                ActivityItem::Thinking { .. } => None,
            })
            .collect()
    }

    /// REVIEW-ST case: words before a call are a reply above the group, and the group stays open
    /// across the next tool-only answer until words close it.
    fn t11_review_room() -> RoomState {
        room(vec![
            user(1),
            assistant(2, vec![words("I will run the tests first."), call("c-a")]),
            result(3, "c-a"),
            assistant(4, vec![call("c-b")]),
            result(5, "c-b"),
            assistant(6, vec![words("All tests pass.")]),
        ])
    }

    #[test]
    fn t11_st07_words_before_calls_come_first_and_one_group_holds_both_steps() {
        let room = t11_review_room();
        assert_eq!(
            picture(&build_transcript_parts(&room)),
            ["E1", "R2[0..1]", "G(tools=2)", "E6"]
        );
        assert_eq!(
            segment_picture(&build_transcript_segments(&room)),
            ["E1", "E2", "G(tools=2, items=2)", "E6"]
        );
    }

    #[test]
    fn t11_st07_parts_keep_block_order_inside_one_answer() {
        // Words, a step, words, a step: two replies of one answer, each before its own step.
        let room = room(vec![
            user(1),
            assistant(
                2,
                vec![
                    thinking("plan"),
                    words("First."),
                    call("c1"),
                    words("Then."),
                    words("And more."),
                    call("c2"),
                ],
            ),
            result(3, "c1"),
            result(4, "c2"),
            assistant(5, vec![call("c3")]),
            result(6, "c3"),
            user(7),
        ]);
        assert_eq!(
            picture(&build_transcript_parts(&room)),
            [
                "E1",
                "G(tools=0)",
                "R2[1..2]",
                "G(tools=1)",
                "R2[3..5]",
                "G(tools=2)",
                "E7"
            ]
        );
        // The answer draws once, with its own thinking; its steps meet in one group.
        assert_eq!(
            segment_picture(&build_transcript_segments(&room)),
            ["E1", "E2", "G(tools=3, items=3)", "E7"]
        );
    }

    #[test]
    fn t11_st07_a_failure_after_steps_ends_the_group() {
        let mut failed = assistant(2, vec![call("c1")]);
        if let ClientEntry::Assistant { error, .. } = &mut failed {
            *error = Some("overloaded".to_string());
        }
        let room = room(vec![
            user(1),
            failed,
            result(3, "c1"),
            assistant(4, vec![call("c2")]),
            result(5, "c2"),
        ]);
        assert_eq!(
            picture(&build_transcript_parts(&room)),
            ["E1", "G(tools=1)", "R2[1..1]", "G(tools=1)"]
        );
        // A blank answer inside a group does not split it.
        let blank = room_with_blank();
        assert_eq!(
            segment_picture(&build_transcript_segments(&blank)),
            ["E1", "G(tools=2, items=2)", "E6"]
        );
    }

    fn room_with_blank() -> RoomState {
        room(vec![
            user(1),
            assistant(2, vec![call("c1")]),
            result(3, "c1"),
            assistant(4, vec![words("  ")]),
            assistant(5, vec![call("c2")]),
            assistant(6, vec![words("Done.")]),
        ])
    }

    #[test]
    fn t11_st07_group_names_are_unique_and_stable() {
        let room = room(vec![
            user(1),
            assistant(2, vec![thinking("a"), words("First."), call("c1")]),
            result(3, "c1"),
        ]);
        let ids: Vec<String> = build_transcript_parts(&room)
            .iter()
            .filter_map(|part| match part {
                TranscriptPart::Segment(TranscriptSegment::ActivityGroup { id, .. }) => {
                    Some(id.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(ids, ["group-2", "group-2-2"]);
    }

    /// Two calls with the id `c1`, each followed by its own result.
    fn t11_reused_id_room() -> RoomState {
        room(vec![
            user(1),
            assistant(2, vec![call("c1")]),
            result(3, "c1"),
            assistant(4, vec![call("c1")]),
            result(5, "c1"),
            assistant(6, vec![words("Done.")]),
        ])
    }

    #[test]
    fn t11_st19_reused_call_id_pairs_each_call_with_the_result_after_it() {
        for _ in 0..20 {
            let room = t11_reused_id_room();
            let segments = build_transcript_segments(&room);
            assert_eq!(
                result_ids(&segments),
                [(2, 0, Some(3)), (4, 0, Some(5))],
                "each call shows the result that follows it, on every run"
            );
        }
    }

    #[test]
    fn t11_st19_parallel_calls_with_one_id_pair_in_order() {
        let room = room(vec![
            user(1),
            assistant(2, vec![call("c1"), call("c1")]),
            result(3, "c1"),
            result(4, "c1"),
        ]);
        for _ in 0..20 {
            let segments = build_transcript_segments(&room);
            let paired: Vec<Option<u64>> = segments
                .iter()
                .filter_map(|segment| match segment {
                    TranscriptSegment::ActivityGroup { items, .. } => Some(items),
                    TranscriptSegment::Entry(_) => None,
                })
                .flatten()
                .map(|item| match item {
                    ActivityItem::Tool { result, .. } => result.map(ClientEntry::id),
                    _ => None,
                })
                .collect();
            assert_eq!(paired, [Some(3), Some(4)]);
        }
    }

    #[test]
    fn t11_st19_a_call_that_never_ran_does_not_take_a_later_result() {
        // The first call was stopped and has no result; the same id is used again and runs.
        let room = room(vec![
            user(1),
            assistant(2, vec![call("c1")]),
            user(3),
            assistant(4, vec![call("c1")]),
            result(5, "c1"),
        ]);
        let segments = build_transcript_segments(&room);
        assert_eq!(result_ids(&segments), [(2, 0, None), (4, 0, Some(5))]);
    }
}
