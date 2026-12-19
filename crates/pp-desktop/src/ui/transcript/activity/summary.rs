
use pp_protocol::types::ClientEntry;
use pp_state::{ActivityItem, RoomState, ThinkingMode};

use crate::app_state::DesktopState;

use super::super::live::{format_live_duration, live_now_ms};
use super::super::tools::friendly_tool_label;

pub(super) fn format_activity_summary(
    items: &[ActivityItem<'_>],
    total_tools: usize,
    thinking_mode: ThinkingMode,
) -> String {
    let mut tool_names: Vec<String> = Vec::new();
    let mut thought_count = 0usize;

    for item in items {
        match item {
            ActivityItem::Thinking { .. } => {
                if thinking_mode != ThinkingMode::Off {
                    thought_count += 1;
                }
            }
            ActivityItem::Tool { name, args, .. } => {
                let label = friendly_tool_label(name, args);
                if !label.is_empty() && !tool_names.contains(&label) {
                    tool_names.push(label);
                }
            }
            ActivityItem::OrphanToolResult {
                entry: ClientEntry::ToolResult { name, .. },
            } => {
                if !name.is_empty() && !tool_names.iter().any(|n| n == name) {
                    tool_names.push(name.clone());
                }
            }
            ActivityItem::OrphanToolResult { .. } => {}
        }
    }

    let step_count = if total_tools > 0 {
        total_tools
    } else {
        thought_count.max(items.len())
    };
    let step_word = if step_count == 1 { "step" } else { "steps" };

    if !tool_names.is_empty() {
        let joined = if tool_names.len() > 4 {
            format!("{} +{}", tool_names[..4].join(", "), tool_names.len() - 4)
        } else {
            tool_names.join(", ")
        };
        format!("{step_count} {step_word} · {joined}")
    } else if thought_count > 0 {
        if thought_count == 1 {
            "1 thought".to_string()
        } else {
            format!("{thought_count} thoughts")
        }
    } else {
        format!("{step_count} {step_word}")
    }
}

fn entry_at_ms(entry: &ClientEntry) -> Option<u64> {
    match entry {
        ClientEntry::Assistant { at, .. }
        | ClientEntry::ToolResult { at, .. }
        | ClientEntry::User { at, .. } => *at,
        _ => None,
    }
}

/// Computes `(start_ms, end_ms)` for an activity group, matching Web `ActivityGroup`
/// (`pi-pocket/web/transcript-activity.js:1380-1403`):
/// - `start_ms`: timestamp of the first item's entry.
/// - `end_ms`: maximum timestamp across every item's entry and paired tool result.
fn group_time_bounds(room: &RoomState, items: &[ActivityItem<'_>]) -> (Option<u64>, Option<u64>) {
    let start = items.first().and_then(|item| match item {
        ActivityItem::Thinking { entry_id, .. } | ActivityItem::Tool { entry_id, .. } => {
            room.entries.get(entry_id).and_then(entry_at_ms)
        }
        ActivityItem::OrphanToolResult { entry } => entry_at_ms(entry),
    });

    let mut end: Option<u64> = None;
    for item in items {
        match item {
            ActivityItem::Thinking { entry_id, .. } => {
                if let Some(at) = room.entries.get(entry_id).and_then(entry_at_ms) {
                    end = Some(end.map_or(at, |prev| prev.max(at)));
                }
            }
            ActivityItem::Tool {
                entry_id, result, ..
            } => {
                if let Some(at) = room.entries.get(entry_id).and_then(entry_at_ms) {
                    end = Some(end.map_or(at, |prev| prev.max(at)));
                }
                if let Some(at) = result.and_then(entry_at_ms) {
                    end = Some(end.map_or(at, |prev| prev.max(at)));
                }
            }
            ActivityItem::OrphanToolResult { entry } => {
                if let Some(at) = entry_at_ms(entry) {
                    end = Some(end.map_or(at, |prev| prev.max(at)));
                }
            }
        }
    }

    (start, end)
}

/// Formats the activity group's duration matching Web `GroupTime`
/// (`pi-pocket/web/transcript-activity.js:1195-1231` and `pi-pocket/web/ui.js:1108-1120`).
///
/// While `is_live`, measures from `start` to the frame-clock timestamp derived from `s.now_secs`.
/// When finished, measures from `start` to `end` (when `end > start`). Returns `None` when
/// timestamps are missing or do not establish a duration.
pub(super) fn format_group_duration(
    s: &DesktopState,
    room: &RoomState,
    items: &[ActivityItem<'_>],
    is_live: bool,
) -> Option<String> {
    let (start, end) = group_time_bounds(room, items);
    let start = start?;
    let until = if is_live {
        let local_now = live_now_ms(s, room);
        let server_now = s.app.seen_clock.server_now(local_now).unwrap_or(local_now);
        if server_now < start {
            return None;
        }
        server_now
    } else {
        let end = end?;
        if end <= start {
            return None;
        }
        end
    };

    Some(format_live_duration(until - start))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientBlock, ClientEntry, ClientToolSlot};
    use pp_state::ThinkingMode;
    use rune::{ElementInfo, Env, Runtime};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;

    const START_MS: u64 = 1_700_000_000_000;

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn find_by_key(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn room_with_group(
        entries: Vec<ClientEntry>,
        live_tools: Vec<ClientToolSlot>,
        busy: bool,
    ) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.thinking_mode = ThinkingMode::Folded;
        st.app.fold_activity = false;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.history_entries.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = busy;
        room.live.generation = None;
        room.live.tools = live_tools;
        for entry in entries {
            let id = entry.id();
            room.entries.insert(id, entry);
            room.order.push(id);
        }
        room.entries_rev = room.entries_rev.wrapping_add(1);
        st
    }

    #[test]
    fn b217b_p089_finished_group_shows_elapsed_duration() {
        let st = room_with_group(
            vec![
                ClientEntry::Assistant {
                    id: 1,
                    blocks: vec![ClientBlock::ToolCall {
                        id: "c-1".into(),
                        name: "read".into(),
                        args: json!({ "path": "src/lib.rs" }),
                        clipped: None,
                        partial: None,
                    }],
                    stop_reason: Some("toolUse".into()),
                    error: None,
                    model: Some("claude-sonnet-4-6".into()),
                    provider: Some("anthropic".into()),
                    at: Some(START_MS),
                    partial: None,
                },
                ClientEntry::ToolResult {
                    id: 2,
                    call_id: "c-1".into(),
                    name: "read".into(),
                    text: "ok".into(),
                    is_error: false,
                    at: Some(START_MS + 10_000),
                    details: None,
                    clipped: None,
                    images: None,
                    partial: None,
                },
            ],
            Vec::new(),
            false,
        );
        let rt = run(st, (1280.0, 800.0));
        let time_el = find_by_key(&rt, "primary-ag-0-group-1-time")
            .expect("finished group with times 10s apart must render a time element");
        assert_eq!(time_el.text.as_deref(), Some("10s"));
        assert_no_horizontal_overflow(&rt, "primary-ag-0-group-1-hdr", "B2-17b group header");
    }

    #[test]
    fn b217b_p089_finished_group_formats_minutes_like_web() {
        let st = room_with_group(
            vec![
                ClientEntry::Assistant {
                    id: 1,
                    blocks: vec![ClientBlock::ToolCall {
                        id: "c-1".into(),
                        name: "bash".into(),
                        args: json!({ "command": "cargo test" }),
                        clipped: None,
                        partial: None,
                    }],
                    stop_reason: Some("toolUse".into()),
                    error: None,
                    model: Some("claude-sonnet-4-6".into()),
                    provider: Some("anthropic".into()),
                    at: Some(START_MS),
                    partial: None,
                },
                ClientEntry::ToolResult {
                    id: 2,
                    call_id: "c-1".into(),
                    name: "bash".into(),
                    text: "ok".into(),
                    is_error: false,
                    at: Some(START_MS + 64_000),
                    details: None,
                    clipped: None,
                    images: None,
                    partial: None,
                },
            ],
            Vec::new(),
            false,
        );
        let rt = run(st, (1280.0, 800.0));
        let time_el = find_by_key(&rt, "primary-ag-0-group-1-time")
            .expect("finished group with 64s span must render a time element");
        assert_eq!(time_el.text.as_deref(), Some("1m 04s"));
    }

    #[test]
    fn b217b_p089_live_group_uses_now_secs_for_duration() {
        let mut st = room_with_group(
            vec![ClientEntry::Assistant {
                id: 1,
                blocks: vec![ClientBlock::ToolCall {
                    id: "c-1".into(),
                    name: "bash".into(),
                    args: json!({ "command": "sleep 5" }),
                    clipped: None,
                    partial: None,
                }],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(START_MS),
                partial: None,
            }],
            vec![ClientToolSlot {
                call_id: "c-1".into(),
                task_id: None,
                name: "bash".into(),
                status: "running".into(),
                output: None,
                details: None,
            }],
            true,
        );
        st.live_clock_anchor.set(Some((START_MS, 0.0)));
        st.now_secs = 3.0;

        let rt = run(st, (1280.0, 800.0));
        let time_el = find_by_key(&rt, "primary-ag-0-group-1-time")
            .expect("live group with start time must render elapsed duration");
        assert_eq!(time_el.text.as_deref(), Some("3s"));
    }

    #[test]
    fn b217b_p089_missing_times_render_no_time_element() {
        let st = room_with_group(
            vec![
                ClientEntry::Assistant {
                    id: 1,
                    blocks: vec![ClientBlock::ToolCall {
                        id: "c-1".into(),
                        name: "read".into(),
                        args: json!({ "path": "src/lib.rs" }),
                        clipped: None,
                        partial: None,
                    }],
                    stop_reason: Some("toolUse".into()),
                    error: None,
                    model: Some("claude-sonnet-4-6".into()),
                    provider: Some("anthropic".into()),
                    at: None,
                    partial: None,
                },
                ClientEntry::ToolResult {
                    id: 2,
                    call_id: "c-1".into(),
                    name: "read".into(),
                    text: "ok".into(),
                    is_error: false,
                    at: None,
                    details: None,
                    clipped: None,
                    images: None,
                    partial: None,
                },
            ],
            Vec::new(),
            false,
        );
        let rt = run(st, (1280.0, 800.0));
        assert!(
            find_by_key(&rt, "primary-ag-0-group-1-time").is_none(),
            "group without timestamps must render no time element"
        );
    }

    #[test]
    fn b217b_p089_live_duration_ticks_with_now_secs_and_single_timestamp_finished_hides() {
        let mut st = room_with_group(
            vec![ClientEntry::Assistant {
                id: 1,
                blocks: vec![ClientBlock::Thinking {
                    text: "Still working.".into(),
                    redacted: None,
                    partial: Some(true),
                }],
                stop_reason: None,
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(START_MS),
                partial: None,
            }],
            Vec::new(),
            true,
        );
        st.live_clock_anchor.set(Some((START_MS, 0.0)));
        st.now_secs = 3.0;

        let items = [pp_state::ActivityItem::Thinking {
            entry_id: 1,
            block_index: 0,
            text: "Still working.",
            redacted: false,
            partial: true,
        }];
        let room = st.app.rooms.get(&101).expect("room 101");
        assert_eq!(
            super::format_group_duration(&st, room, &items, true).as_deref(),
            Some("3s")
        );

        st.now_secs = 8.0;
        let room = st.app.rooms.get(&101).expect("room 101");
        assert_eq!(
            super::format_group_duration(&st, room, &items, true).as_deref(),
            Some("8s")
        );

        // Finished group with only a single entry timestamp (end == start) shows nothing.
        assert_eq!(super::format_group_duration(&st, room, &items, false), None);
    }
}
