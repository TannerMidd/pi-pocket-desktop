
use pp_protocol::types::ConversationId;
use pp_state::RoomState;
use rune::{El, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

use super::super::util::{format_duration_ms, truncate_chars};
use super::super::wells::render_mono_well;
use super::body::BodyStep;
use super::{maybe_append_load_full, render_ask_answers_dl};

#[allow(clippy::too_many_arguments)]
pub(super) fn try_render_agents_early_body(
    mut body: El,
    _room: &RoomState,
    conv_id: ConversationId,
    entry_id: u64,
    stable_id: &str,
    lower: &str,
    args: &Value,
    details: Option<&Value>,
    result_id: Option<u64>,
    result_text: &str,
    call_clipped: bool,
    result_clipped: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> BodyStep {
    // Special tool: `ask` completed answers (<dl>-style Q&A summary)
    if lower == "ask"
        && let Some(answers) = details
            .and_then(|d| d.get("answers"))
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
    {
        body = body.child(render_ask_answers_dl(
            format!("{pane_key}-tc-{stable_id}-ask-ans"),
            answers,
            k,
            t,
        ));
        return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
    }

    // Special tool: `codemode` (code snippet preview + nested inner tool-call timeline)
    if lower == "codemode" {
        if let Some(code) = args.get("code").and_then(Value::as_str).filter(|c| !c.trim().is_empty()) {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-cm-code"),
                code,
                k,
                t,
            ));
        }
        let nested = details
            .and_then(|d| d.get("calls").or_else(|| d.get("steps")))
            .and_then(Value::as_array);
        if let Some(calls) = nested
            && !calls.is_empty()
        {
            let mut timeline = col()
                .key(format!("{pane_key}-tc-{stable_id}-cm-calls"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(4.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair);

            for (c_idx, call_val) in calls.iter().enumerate() {
                let st = call_val
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("ok");
                let st_icon = match st {
                    "ok" | "done" => icons::svg(&icons::CHECK, 12.0, t.ok),
                    "running" => el().size(6.0, 6.0).radius(t.r_pill).fill(t.brand),
                    "cancelled" | "canceled" => icons::svg(&icons::CLOSE, 11.5, t.muted),
                    _ => icons::svg(&icons::ALERT, 12.0, t.err),
                };
                let cname = call_val
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("call");
                let dur = call_val
                    .get("durationMs")
                    .and_then(Value::as_u64)
                    .map(format_duration_ms);
                let err_txt = call_val.get("error").and_then(Value::as_str);

                let mut item_row = row()
                    .key(format!("{pane_key}-tc-{stable_id}-cm-{c_idx}"))
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(7.0)
                    .child(st_icon)
                    .child(text(cname).font(k.ty.mono).color(t.text).truncate());

                if let Some(d) = dur {
                    item_row = item_row.child(text(d).font(k.ty.small).color(t.faint));
                }
                if let Some(e) = err_txt.filter(|s| !s.trim().is_empty()) {
                    item_row = item_row.child(
                        text(truncate_chars(e, 100))
                            .font(k.ty.small)
                            .color(t.err)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    );
                }
                timeline = timeline.child(item_row);
            }
            body = body.child(timeline);
        }
        if !result_text.is_empty() {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-cm-out"),
                result_text,
                k,
                t,
            ));
        }
        return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
    }

    // Special tool: `transcript_search` & `transcript_read` (clickable `e#<id>` hit rows)
    if matches!(lower, "transcript_search" | "transcript_read") {
        let hits_arr = details
            .and_then(|d| d.get("hits").or_else(|| d.get("entries")))
            .and_then(Value::as_array);
        if let Some(hits) = hits_arr
            && !hits.is_empty()
        {
            let mut hit_list = col()
                .key(format!("{pane_key}-tc-{stable_id}-hits"))
                .w_full()
                .min_w(0.0)
                .gap(5.0);

            for (h_idx, hit) in hits.iter().enumerate() {
                let Some(hit_eid) = hit
                    .get("entryId")
                    .or_else(|| hit.get("entry_id"))
                    .and_then(Value::as_u64)
                else {
                    continue;
                };
                let role_lbl = hit
                    .get("roleLabel")
                    .or_else(|| hit.get("role"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let clipped_hit = hit
                    .get("clipped")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let snippet = hit
                    .get("snippet")
                    .or_else(|| hit.get("preview"))
                    .and_then(Value::as_str)
                    .map(|s| truncate_chars(s.trim(), 200))
                    .unwrap_or_default();
                let mut chip_content = row()
                    .key(format!("{pane_key}-tc-{stable_id}-hit-chip-{h_idx}"))
                    .min_h(24.0)
                    .items_center()
                    .gap(5.0)
                    .px(8.0)
                    .py(3.0)
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .hover_fill(t.brand.alpha(0.24))
                    .border(1.0, t.brand.alpha(0.38))
                    .child(text(format!("e#{hit_eid}")).font(k.ty.mono).color(t.brand));

                if !role_lbl.is_empty() {
                    chip_content = chip_content.child(
                        text(format!("· {role_lbl}"))
                            .font(k.ty.small)
                            .color(t.muted),
                    );
                }
                if clipped_hit {
                    chip_content = chip_content.child(text("clipped").font(k.ty.small).color(t.faint));
                }

                let chip = sheet_button(
                    chip_content,
                    format!("Jump to e#{hit_eid}"),
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        st.jump_to_transcript_entry(conv_id, hit_eid);
                        st.app.push_notice("info", format!("Jumped to e#{hit_eid}"));
                    },
                );

                let mut hit_row = row()
                    .key(format!("{pane_key}-tc-{stable_id}-hit-{h_idx}"))
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(8.0)
                    .child(chip);

                if !snippet.is_empty() {
                    hit_row = hit_row.child(
                        text(snippet)
                            .font(k.ty.small)
                            .color(t.muted)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    );
                }
                hit_list = hit_list.child(hit_row);
            }
            body = body.child(hit_list);
            return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
        }
    }

    BodyStep::Continue(body)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_render_subagent_brief(
    mut body: El,
    lower: &str,
    args: &Value,
    stable_id: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> BodyStep {
    // Subagent message preview
    if lower == "subagent"
        && let Some(msg) = args.get("message").and_then(Value::as_str).filter(|m| !m.trim().is_empty())
    {
        body = body.child(
            col().key(format!("{pane_key}-tc-{stable_id}-submsg"))
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(msg)
                        .font(k.ty.ui)
                        .color(t.body)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
        return BodyStep::Done(body);
    }
    BodyStep::Continue(body)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        ClientBlock, ClientEntry, HistoryPageResponse, ServerEvent,
    };
    use pp_state::ThinkingMode;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn press_at(rt: &mut Runtime<DesktopState>, x: f32, y: f32, now: f64) {
        rt.pointer_move(x, y);
        rt.frame(now);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for step in 0..3 {
            rt.frame(now + 0.05 + step as f64 * 0.05);
        }
    }

    fn user_entry(id: u64, text: &str) -> ClientEntry {
        ClientEntry::User {
            id,
            text: text.to_string(),
            images: 0,
            from: None,
            files: None,
            presentation: None,
            at: Some(1_700_000_000_000 + id * 1_000),
        }
    }

    fn room_with_history_tool(
        call_id: &str,
        tool_name: &str,
        args: serde_json::Value,
        details: serde_json::Value,
        extra_active_entries: Vec<ClientEntry>,
        history_entries: Vec<ClientEntry>,
    ) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.thinking_mode = ThinkingMode::Folded;
        st.app.fold_activity = false;

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        let conv = room.header.id;
        room.entries.clear();
        room.order.clear();
        room.history_entries = history_entries;
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();

        for entry in extra_active_entries {
            let eid = entry.id();
            room.order.push(eid);
            room.entries.insert(eid, entry);
        }

        room.entries.insert(
            20,
            ClientEntry::Assistant {
                id: 20,
                blocks: vec![ClientBlock::ToolCall {
                    id: call_id.to_string(),
                    name: tool_name.to_string(),
                    args,
                    clipped: None,
                    partial: None,
                }],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(1_700_000_020_000),
                partial: None,
            },
        );
        room.entries.insert(
            21,
            ClientEntry::ToolResult {
                id: 21,
                call_id: call_id.to_string(),
                name: tool_name.to_string(),
                text: "found".to_string(),
                is_error: false,
                at: Some(1_700_000_021_000),
                details: Some(details),
                clipped: None,
                images: None,
                partial: None,
            },
        );
        room.order.push(20);
        room.order.push(21);
        room.entries_rev = room.entries_rev.wrapping_add(1);
        st.app.expanded_tools.insert(format!("{conv}:{call_id}"));
        (st, cmd_rx)
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn history_page_around(around: u64, entries: Vec<ClientEntry>) -> HistoryPageResponse {
        let mut page = HistoryPageResponse {
            entries,
            has_more: false,
            next_before: None,
            extra: HashMap::new(),
        };
        pp_state::tag_history_page(&mut page, None, Some(around));
        page
    }

    #[inline(never)]
    fn assert_loaded_search_hit_chip_sets_scroll_target() {
        let (st, mut cmd_rx) = room_with_history_tool(
            "tc_search",
            "transcript_search",
            json!({ "query": "earlier" }),
            json!({
                "totalHits": 1,
                "hits": [{
                    "entryId": 10,
                    "roleLabel": "You",
                    "snippet": "Earlier active question"
                }]
            }),
            vec![user_entry(10, "Earlier active question")],
            Vec::new(),
        );
        let mut rt = run(st, (960.0, 700.0));
        assert_no_horizontal_overflow(&rt, "", "b216d_p095_search_hit_chip");

        let chip_rect = rect_of(&rt, "primary-tc-20-0-tc_search-hit-chip-0");
        press_at(
            &mut rt,
            chip_rect[0] + chip_rect[2] * 0.5,
            chip_rect[1] + chip_rect[3] * 0.5,
            1.5,
        );

        assert_eq!(rt.state.highlighted_entry_id, Some(10));
        assert_eq!(
            rt.state.scroll_to_entry_id,
            Some(10),
            "clicking a loaded transcript_search hit chip must set scroll_to_entry_id"
        );
        let cmds = drain_cmds(&mut cmd_rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadEarlierHistory { .. })),
            "already-loaded active entry must not re-fetch history, got {cmds:?}"
        );
    }

    #[inline(never)]
    fn assert_unloaded_read_hit_chip_loads_history_then_sets_scroll_target() {
        let (st, mut cmd_rx) = room_with_history_tool(
            "tc_read",
            "transcript_read",
            json!({ "entryId": 3 }),
            json!({
                "entries": [{
                    "entryId": 3,
                    "roleLabel": "You",
                    "snippet": "Pre-compaction prompt"
                }]
            }),
            Vec::new(),
            Vec::new(),
        );
        let mut rt = run(st, (960.0, 700.0));

        let chip_rect = rect_of(&rt, "primary-tc-20-0-tc_read-hit-chip-0");
        press_at(
            &mut rt,
            chip_rect[0] + chip_rect[2] * 0.5,
            chip_rect[1] + chip_rect[3] * 0.5,
            1.5,
        );

        assert_eq!(rt.state.highlighted_entry_id, Some(3));
        assert_eq!(
            rt.state.scroll_to_entry_id, None,
            "unloaded history hit must wait for HistoryLoaded before setting scroll_to_entry_id"
        );
        let cmds = drain_cmds(&mut cmd_rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadEarlierHistory {
                    id: 101,
                    before: None,
                    around: Some(3),
                    until: None,
                }
            )),
            "clicking an unloaded hit chip must request LoadEarlierHistory around 3, got {cmds:?}"
        );

        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::Server(ServerEvent::HistoryLoaded {
                conversation_id: 101,
                page: history_page_around(3, vec![user_entry(3, "Pre-compaction prompt")]),
            }));
        });
        assert_eq!(
            rt.state.scroll_to_entry_id,
            Some(3),
            "HistoryLoaded containing the requested entry must set scroll_to_entry_id"
        );

        rt.frame(2.0);
        let hist_rect = rect_of(&rt, "primary-entry-3");
        assert!(
            hist_rect[2] > 0.0 && hist_rect[3] > 0.0,
            "loaded history entry primary-entry-3 must mount with non-zero rect: {hist_rect:?}"
        );
    }

    #[inline(never)]
    fn assert_already_loaded_history_hit_chip_sets_scroll_target_without_refetch() {
        let (st, mut cmd_rx) = room_with_history_tool(
            "tc_search_hist",
            "transcript_search",
            json!({ "query": "archived" }),
            json!({
                "totalHits": 1,
                "hits": [{
                    "entryId": 3,
                    "roleLabel": "You",
                    "snippet": "Already loaded history entry"
                }]
            }),
            Vec::new(),
            vec![user_entry(3, "Already loaded history entry")],
        );
        let mut rt = run(st, (960.0, 700.0));

        let chip_rect = rect_of(&rt, "primary-tc-20-0-tc_search_hist-hit-chip-0");
        press_at(
            &mut rt,
            chip_rect[0] + chip_rect[2] * 0.5,
            chip_rect[1] + chip_rect[3] * 0.5,
            1.5,
        );

        assert_eq!(rt.state.highlighted_entry_id, Some(3));
        assert_eq!(
            rt.state.scroll_to_entry_id,
            Some(3),
            "clicking a chip for an already-loaded history entry must set scroll_to_entry_id"
        );
        let cmds = drain_cmds(&mut cmd_rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadEarlierHistory { .. })),
            "already-loaded history entry must not re-fetch history, got {cmds:?}"
        );
    }

    #[inline(never)]
    fn assert_hit_chip_keyboard_accessible_and_activates_on_return() {
        let (st, _cmd_rx) = room_with_history_tool(
            "tc_kb",
            "transcript_search",
            json!({ "query": "keyboard" }),
            json!({
                "totalHits": 1,
                "hits": [{
                    "entryId": 10,
                    "roleLabel": "You",
                    "snippet": "Keyboard jump target"
                }]
            }),
            vec![user_entry(10, "Keyboard jump target")],
            Vec::new(),
        );
        let mut rt = run(st, (960.0, 700.0));

        let chip_info = rt
            .elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-tc-20-0-tc_kb-hit-chip-0"))
            .expect("hit chip element must exist")
            .clone();
        assert_eq!(chip_info.role, "button");
        assert!(chip_info.focusable, "hit chip must be keyboard focusable");
        assert!(
            chip_info
                .label
                .as_deref()
                .is_some_and(|l| l.contains("e#10")),
            "hit chip accessible name must identify e#10, got {:?}",
            chip_info.label
        );

        let mut clock = 1.25;
        let mut reached = false;
        for _ in 0..100 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("primary-tc-20-0-tc_kb-hit-chip-0") {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "hit chip must be reachable via Tab (last focus: {:?})",
            rt.presented_focus_key()
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);

        assert_eq!(rt.state.highlighted_entry_id, Some(10));
        assert_eq!(rt.state.scroll_to_entry_id, Some(10));
    }

    #[inline(never)]
    fn assert_history_failure_and_session_switch_cancel_pending_scroll() {
        let (st, _cmd_rx) = room_with_history_tool(
            "tc_fail",
            "transcript_read",
            json!({ "entryId": 3 }),
            json!({
                "entries": [{
                    "entryId": 3,
                    "roleLabel": "You",
                    "snippet": "Failing history load"
                }]
            }),
            Vec::new(),
            Vec::new(),
        );
        let mut rt = run(st, (960.0, 700.0));

        let chip_rect = rect_of(&rt, "primary-tc-20-0-tc_fail-hit-chip-0");
        press_at(
            &mut rt,
            chip_rect[0] + chip_rect[2] * 0.5,
            chip_rect[1] + chip_rect[3] * 0.5,
            1.5,
        );

        // A failed history page must clear the pending scroll request.
        rt.state
            .apply_backend_event(BackendEvent::HistoryPageFailed { conv_id: 101 });
        rt.state.apply_backend_event(BackendEvent::Server(
            ServerEvent::HistoryLoaded {
                conversation_id: 101,
                page: history_page_around(3, vec![user_entry(3, "Late page")]),
            },
        ));
        assert_eq!(
            rt.state.scroll_to_entry_id, None,
            "late HistoryLoaded after HistoryPageFailed must not trigger a stale scroll"
        );

        // Clear loaded history and trigger again, then switch sessions before HistoryLoaded arrives.
        rt.update(|st, _| {
            st.app
                .rooms
                .get_mut(&101)
                .expect("room 101")
                .history_entries
                .clear();
        });
        rt.frame(2.0);
        press_at(
            &mut rt,
            chip_rect[0] + chip_rect[2] * 0.5,
            chip_rect[1] + chip_rect[3] * 0.5,
            2.5,
        );
        rt.state.app.active_session = Some(102);
        rt.state.apply_backend_event(BackendEvent::Server(
            ServerEvent::HistoryLoaded {
                conversation_id: 101,
                page: history_page_around(3, vec![user_entry(3, "Other session page")]),
            },
        ));
        assert_eq!(
            rt.state.scroll_to_entry_id, None,
            "HistoryLoaded for an inactive session must not set scroll_to_entry_id"
        );
    }

    #[test]
    fn b216d_p095_hit_chip_sets_scroll_target() {
        assert_loaded_search_hit_chip_sets_scroll_target();
        assert_unloaded_read_hit_chip_loads_history_then_sets_scroll_target();
        assert_already_loaded_history_hit_chip_sets_scroll_target_without_refetch();
    }

    #[test]
    fn b216d_p095_hit_chip_keyboard_and_failure_paths() {
        assert_hit_chip_keyboard_accessible_and_activates_on_return();
        assert_history_failure_and_session_switch_cancel_pending_scroll();
    }
}
