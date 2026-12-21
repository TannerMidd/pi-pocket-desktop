mod summary;
mod thinking;

use pp_protocol::types::ClientEntry;
use pp_state::{ActivityItem, FoldedLessons, RoomState, ThinkingMode, ToolCallsPref};
use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Kit, headless};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

use self::summary::{format_activity_summary, format_group_duration};
pub(crate) use self::thinking::render_thinking_item;
use self::thinking::render_thinking_line;
use super::inline_artifact::{
    InlineArtifactRef, published as published_inline_artifact, render_inline_artifact_card,
};
use super::motion;
use super::tools::{
    is_clipped_value, memory_extension_enabled, render_folded_waiting_lesson_card,
    render_standalone_tool_result, render_tool_card, request_memory_once,
};
use super::{TranscriptMetrics, activity_group_is_live};

// ---------------------------------------------------------------------------
// Activity Groups & Rich Tool Cards
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_activity_group(
    s: &DesktopState,
    room: &RoomState,
    group_id: &str,
    seg_idx: usize,
    items: &[ActivityItem<'_>],
    total_tools: usize,
    has_error: bool,
    has_running: bool,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if let [
        ActivityItem::Thinking {
            entry_id,
            block_index,
            text: thought,
            redacted,
            partial,
        },
    ] = items
    {
        return render_lone_thought(
            s,
            room,
            group_id,
            seg_idx,
            items,
            (*entry_id, *block_index),
            thought,
            *redacted,
            *partial,
            pane_key,
            k,
            t,
        );
    }

    let toggle_key = format!("{}:{group_id}", room.header.id);
    let stay_open_group = s.app.tool_calls == ToolCallsPref::StayOpen
        && items.iter().enumerate().any(|(idx, item)| match item {
            ActivityItem::Tool {
                entry_id, call_id, ..
            } => {
                let sk = motion::tool_step_key(*entry_id, idx, call_id);
                s.transcript_motion
                    .should_stay_open_call(pane_key, call_id, &sk)
            }
            _ => false,
        });
    let visible_items: Vec<(usize, &ActivityItem<'_>)> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| !motion::is_hidden_running_tool(room, s.app.tool_calls, item))
        .collect();
    let visible_has_running = if s.app.tool_calls == ToolCallsPref::OnlyWhenFinished {
        visible_items.iter().any(|(_, item)| {
            matches!(
                item,
                ActivityItem::Tool {
                    is_running: true,
                    ..
                }
            )
        })
    } else {
        has_running
    };
    let visible_total_tools = if s.app.tool_calls == ToolCallsPref::OnlyWhenFinished {
        visible_items
            .iter()
            .filter(|(_, item)| {
                matches!(
                    item,
                    ActivityItem::Tool { .. } | ActivityItem::OrphanToolResult { .. }
                )
            })
            .count()
    } else {
        total_tools
    };
    let default_open = !s.app.fold_activity || visible_has_running || has_error || stay_open_group;
    let is_expanded = default_open ^ s.app.expanded_groups.contains(&toggle_key);

    let status_icon = if visible_has_running {
        el().key(format!("{pane_key}-ag-{seg_idx}-{group_id}-icon"))
            .size(7.0, 7.0)
            .radius(3.5)
            .fill(t.brand)
            .a11y_hidden()
    } else if has_error {
        icons::svg(&icons::ALERT, 12.5, t.err)
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-icon"))
            .a11y_hidden()
    } else {
        icons::svg(&icons::CHECK, 12.5, t.ok)
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-icon"))
            .a11y_hidden()
    };

    let summary_items: Vec<ActivityItem<'_>> =
        visible_items.iter().map(|(_, item)| (*item).clone()).collect();
    let summary_text = format_activity_summary(
        &summary_items,
        visible_total_tools,
        s.app.thinking_mode,
    );
    let is_live = activity_group_is_live(&summary_items, visible_has_running);
    let group_time = format_group_duration(s, room, &summary_items, is_live);

    // Pending lessons saved/changed/forgotten in this folded group (`web/transcript-activity.js`
    // `lessonAt`, `web/sheets/memory.js` `FoldedLessons`, P-055).
    let mut waiting_lesson_ids: Vec<&str> = Vec::new();
    if !is_expanded && memory_extension_enabled(s, room) {
        let mut seen_ids: Vec<&str> = Vec::new();
        for item in items {
            if let ActivityItem::Tool {
                name,
                result,
                live_slot,
                ..
            } = item
                && *name == "memory"
            {
                let res_details = result.and_then(|entry| match entry {
                    ClientEntry::ToolResult { details, .. } => details.as_ref(),
                    _ => None,
                });
                let slot_details = live_slot.and_then(|slot| slot.details.as_ref());
                let lesson_id = res_details
                    .or(slot_details)
                    .and_then(|d| d.get("lesson"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty());
                if let Some(lid) = lesson_id
                    && !seen_ids.contains(&lid)
                {
                    seen_ids.push(lid);
                }
            }
        }
        if !seen_ids.is_empty() {
            if let Some(mem) = room.memory.as_ref() {
                for lid in seen_ids {
                    if mem
                        .lessons
                        .iter()
                        .any(|each| each.id == lid && (each.pending || each.proposal.is_some()))
                    {
                        waiting_lesson_ids.push(lid);
                    }
                }
            } else {
                request_memory_once(s, room.header.id);
            }
        }
    }
    let lesson_badge_text = (!waiting_lesson_ids.is_empty()
        && s.app.folded_lessons == FoldedLessons::Badge)
        .then(|| {
            let n = waiting_lesson_ids.len();
            if n == 1 {
                "1 lesson waits".to_string()
            } else {
                format!("{n} lessons wait")
            }
        });

    let mut hdr_label = match &group_time {
        Some(dur) => format!("{summary_text} {dur}"),
        None => summary_text.clone(),
    };
    if let Some(badge) = &lesson_badge_text {
        hdr_label.push_str(&format!(" · {badge}"));
    }
    let chevron_icon = if is_expanded {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    let toggle_key_press = toggle_key.clone();
    let mut header_pill = row()
        .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-hdr"))
        .w_fit()
        .max_w_full()
        .min_w(0.0)
        .min_h(26.0)
        .items_center()
        .gap(7.0)
        .px(11.0)
        .py(5.0)
        .radius(t.r_pill)
        .fill(if is_expanded { t.card } else { t.well })
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .border(
            1.0,
            if has_error {
                mix(t.hair, t.err, 0.45)
            } else if visible_has_running {
                mix(t.hair, t.brand, 0.45)
            } else {
                t.hair
            },
        )
        .child(status_icon)
        .child(
            text(summary_text)
                .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-sum"))
                .font(k.ty.small_medium)
                .color(t.muted)
                .fluid()
                .truncate(),
        );

    if let Some(badge) = lesson_badge_text {
        header_pill = header_pill.child(
            row()
                .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-lessons-badge"))
                .items_center()
                .gap(5.0)
                .px(7.0)
                .py(1.5)
                .radius(t.r_pill)
                .fill(t.warn_soft)
                .a11y_hidden()
                .child(el().size(6.0, 6.0).radius(3.0).fill(t.warn))
                .child(text(badge).font(k.ty.small_medium).color(t.warn)),
        );
    }

    if let Some(dur) = group_time {
        header_pill = header_pill.child(
            text(dur)
                .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-time"))
                .font(k.ty.small)
                .color(if is_live { t.muted } else { t.faint }),
        );
    }

    header_pill = header_pill.child(
        icons::svg(chevron_icon, 12.0, t.faint)
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-chev"))
            .a11y_hidden(),
    );

    let header_pill =
        headless::Button::new(kit_focus_ring(header_pill.cursor(Cursor::Pointer).hit(), k))
            .label(hdr_label)
            .expanded(is_expanded)
            .press_on_return(true)
            .on_press(move |state: &mut DesktopState| {
                if !state.app.expanded_groups.remove(&toggle_key_press) {
                    state.app.expanded_groups.insert(toggle_key_press.clone());
                }
            })
            .build();

    // Render inline `ui` Pocket Surfaces and `artifact` (`inline: true`) cards directly at their
    // tool-call anchor (matching Web `InlineRow`), even when surrounding tool activity is folded.
    enum InlineCard<'a> {
        Surface(&'a pp_protocol::types::SurfaceView),
        Artifact(InlineArtifactRef),
        Widget(El),
    }

    let mut inline_cards: Vec<InlineCard<'_>> = Vec::new();
    for item in items {
        if let ActivityItem::Tool {
            name: "widget",
            args,
            result: Some(ClientEntry::ToolResult { id, is_error: false, details, .. }),
            is_error: false,
            is_running: false,
            ..
        } = item {
            let data = details.as_ref().unwrap_or(&Value::Null);
            if let Some(thing) = data["thing"]
                .as_str()
                .or_else(|| args["thing"].as_str())
                .filter(|v| v.starts_with("thg_"))
            {
                let name = data["name"].as_str().or_else(|| args["name"].as_str()).unwrap_or(thing);
                let version = data["version"].as_u64().or_else(|| args["version"].as_u64());
                inline_cards.push(InlineCard::Widget(super::entry::widget_button(
                    format!("{pane_key}-widget-open-{id}"), thing, name, version, k, t,
                )));
            }
        }
        if let Some(art) = published_inline_artifact(item) {
            inline_cards.push(InlineCard::Artifact(art));
            continue;
        }
        if let ActivityItem::Tool {
            call_id,
            name,
            is_error,
            ..
        } = item
            && *name == "ui"
            && !*is_error
            && let Some(surface) = room
                .surfaces
                .values()
                .find(|sv| !sv.call_id.is_empty() && sv.call_id == *call_id)
        {
            inline_cards.push(InlineCard::Surface(surface));
        }
    }

    let reduced_motion = motion::is_reduced(s);
    let mut group_col = col()
        .key(format!("{pane_key}-seg-grp-{group_id}"))
        .w_full()
        .min_w(0.0)
        .child(header_pill);
    if !reduced_motion {
        group_col = group_col.growth(motion::tool_card_growth_for(s));
    }

    for card in inline_cards {
        match card {
            InlineCard::Widget(button) => group_col = group_col.child(button.mt(metrics.block_gap)),
            InlineCard::Surface(surface) => {
                let surf_card = crate::ui::surfaces::render_surface_card(
                    s,
                    room.header.id,
                    surface,
                    pane_key,
                    k,
                )
                .mt(metrics.block_gap);
                group_col = group_col.child(motion::with_segment_entrance(
                    surf_card,
                    s,
                    pane_key,
                    &motion::inline_surface_key(&surface.id),
                ));
            }
            InlineCard::Artifact(art) => {
                let art_card = render_inline_artifact_card(
                    s,
                    room.header.id,
                    &art,
                    pane_key,
                    k,
                    t,
                )
                .mt(metrics.block_gap);
                group_col = group_col.child(motion::with_segment_entrance(
                    art_card,
                    s,
                    pane_key,
                    &motion::inline_artifact_key(&art.call_id),
                ));
            }
        }
    }

    if !waiting_lesson_ids.is_empty() && s.app.folded_lessons == FoldedLessons::Card {
        let mut lessons_col = col()
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-lessons"))
            .w_full()
            .min_w(0.0)
            .mt(metrics.block_gap)
            .gap(6.0);
        for lid in &waiting_lesson_ids {
            let card_key = format!("{pane_key}-ag-{seg_idx}-{group_id}-lesson-{lid}");
            if let Some(card) = render_folded_waiting_lesson_card(s, room, lid, card_key, k, t) {
                lessons_col = lessons_col.child(card);
            }
        }
        group_col = group_col.child(lessons_col);
    }

    let mut rail_wrap = col()
        .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-rail-wrap"))
        .w_full()
        .min_w(0.0)
        .transition(rune::Transition::none());
    if !reduced_motion {
        rail_wrap = rail_wrap.fold_glide(motion::tool_body_spring_for(s));
    }
    if is_expanded {
        let mut rail = col()
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-rail"))
            .min_w(0.0)
            .mt(metrics.block_gap)
            .ml(10.0)
            .pl(14.0)
            .py(2.0)
            .gap(metrics.block_gap)
            .border_sides([0.0, 0.0, 0.0, 2.0], t.hair_strong);

        let mut rendered_any = false;
        for &(item_idx, item) in &visible_items {
            match item {
                ActivityItem::Thinking {
                    entry_id,
                    block_index,
                    text: thought,
                    redacted,
                    partial,
                } => {
                    if let Some(node) = render_thinking_item(
                        s,
                        room.header.id,
                        format!("thought-{entry_id}-{block_index}"),
                        thought,
                        *redacted,
                        *partial,
                        pane_key,
                        k,
                        t,
                    ) {
                        rail = rail.child(motion::with_segment_entrance(
                            node,
                            s,
                            pane_key,
                            &motion::thinking_step_key(*entry_id, *block_index),
                        ));
                        rendered_any = true;
                    }
                }
                ActivityItem::Tool {
                    entry_id,
                    call_id,
                    name,
                    args,
                    result,
                    live_slot,
                    is_error,
                    is_running,
                } => {
                    let tool_card = render_tool_card(
                        s,
                        room,
                        *entry_id,
                        item_idx,
                        call_id,
                        name,
                        args,
                        *result,
                        *live_slot,
                        *is_error,
                        *is_running,
                        pane_key,
                        k,
                        t,
                    );
                    rail = rail.child(motion::with_segment_entrance(
                        tool_card,
                        s,
                        pane_key,
                        &motion::tool_step_key(*entry_id, item_idx, call_id),
                    ));
                    rendered_any = true;
                }
                ActivityItem::OrphanToolResult { entry } => {
                    if let ClientEntry::ToolResult {
                        id,
                        call_id,
                        name,
                        text: body,
                        is_error,
                        details,
                        clipped,
                        images,
                        ..
                    } = entry
                    {
                        let result_card = render_standalone_tool_result(
                            s,
                            room,
                            *id,
                            call_id,
                            name,
                            body,
                            *is_error,
                            details.as_ref(),
                            clipped.as_ref().is_some_and(is_clipped_value),
                            images.unwrap_or(0),
                            pane_key,
                            k,
                            t,
                        );
                        rail = rail.child(motion::with_segment_entrance(
                            result_card,
                            s,
                            pane_key,
                            &motion::orphan_tool_key(*id),
                        ));
                        rendered_any = true;
                    }
                }
            }
        }

        if rendered_any {
            rail_wrap = rail_wrap.child(rail);
        } else {
            rail_wrap = rail_wrap.h(0.0);
        }
    } else {
        rail_wrap = rail_wrap.h(0.0);
    }
    group_col = group_col.child(rail_wrap);

    group_col
}

/// A thought alone is the group's own line, not a step under a line that says the same (web
/// `ActivityGroup` `lone`, `activityOpen`): one click opens its words. It starts open on Show
/// thinking Open, unless Keep activity folded holds it shut or its words are still coming.
#[allow(clippy::too_many_arguments)]
fn render_lone_thought(
    s: &DesktopState,
    room: &RoomState,
    group_id: &str,
    seg_idx: usize,
    items: &[ActivityItem<'_>],
    (entry_id, block_index): (u64, usize),
    thought: &str,
    redacted: bool,
    partial: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let time = format_group_duration(s, room, items, partial).map(|dur| {
        text(dur)
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-time"))
            .font(k.ty.small)
            .color(if partial { t.muted } else { t.faint })
    });
    let default_open = s.app.thinking_mode == ThinkingMode::Open
        && !s.app.fold_activity
        && !partial
        && !thought.trim().is_empty();
    let line = render_thinking_line(
        s,
        room.header.id,
        format!("thought-{entry_id}-{block_index}"),
        thought,
        redacted,
        partial,
        default_open,
        time,
        pane_key,
        k,
        t,
    );
    let group = col()
        .key(format!("{pane_key}-seg-grp-{group_id}"))
        .w_full()
        .min_w(0.0);
    match line {
        Some(line) => group.child(line),
        None => group,
    }
}

#[cfg(test)]
mod par6_p055_tests {
    use pp_protocol::types::{
        ClientBlock, ClientEntry, ConversationHeader, MemoryLesson, MemoryView, ServerEvent,
        SessionListItem, ViewPayload,
    };
    use pp_state::{AppAction, ConnectionStatus, FoldedLessons, RoomState};
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc::unbounded_channel;

    use crate::app_state::DesktopState;
    use crate::worker::{BackendCommand, BackendEvent};

    fn state_with_folded_memory_lesson() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let (tx, rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        st.app.server_meta.extensions = vec!["pocket-memory".into()];
        st.app.user.role = "owner".into();
        st.app.fold_activity = true;
        st.app.folded_lessons = FoldedLessons::Card;

        let mut room = RoomState::default();
        room.header.id = 55;
        room.header.title = "Memory test".into();
        room.memory = Some(MemoryView {
            owner: true,
            project: None,
            lessons: vec![MemoryLesson {
                id: "les-1".into(),
                text: "Always check load average before cargo.".into(),
                scope: "project".into(),
                project_name: Some("ppd".into()),
                pending: true,
                proposal: None,
                ..MemoryLesson::default()
            }],
            ..MemoryView::default()
        });
        let call_entry = ClientEntry::Assistant {
            id: 1,
            at: Some(1000),
            blocks: vec![ClientBlock::ToolCall {
                id: "tc-mem-1".into(),
                name: "memory".into(),
                args: json!({"action": "save"}),
                clipped: None,
                partial: None,
            }],
            model: None,
            provider: None,
            stop_reason: None,
            error: None,
            partial: None,
        };
        let res_entry = ClientEntry::ToolResult {
            id: 2,
            at: Some(1005),
            call_id: "tc-mem-1".into(),
            name: "memory".into(),
            text: "Saved pending lesson.".into(),
            is_error: false,
            details: Some(json!({"lesson": "les-1"})),
            clipped: None,
            images: None,
            partial: None,
        };
        room.order = vec![1, 2];
        room.entries.insert(1, call_entry);
        room.entries.insert(2, res_entry);
        st.app.rooms.insert(55, room);
        st.app.active_session = Some(55);
        (st, rx)
    }

    #[test]
    fn par6_p055_folded_lessons_card_and_badge() {
        let (st, mut rx) = state_with_folded_memory_lesson();
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);

        // Card mode: waiting lesson card with Approve/Discard renders under folded activity group.
        let approve_key = rt
            .elements()
            .into_iter()
            .find_map(|e| {
                (!e.exiting)
                    .then_some(e.key)
                    .flatten()
                    .filter(|k| k.ends_with("-lesson-les-1-approve"))
            })
            .expect("FoldedLessons::Card must render Approve button under folded group");
        assert!(
            !rt.elements().iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.ends_with("-lessons-badge"))),
            "Card mode must not render count badge"
        );

        // Clicking Approve dispatches AppAction::ApproveMemory.
        rt.click(&approve_key);
        rt.frame(0.25);
        let mut approved = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::ApproveMemory { id: 55, ref lesson_id, .. })
                if lesson_id == "les-1"
            ) {
                approved = true;
            }
        }
        assert!(
            approved,
            "Approve button on folded lesson card must dispatch ApproveMemory"
        );

        // Badge mode: hides card and shows count badge on folded header pill.
        rt.update(|s, _| {
            s.app.folded_lessons = FoldedLessons::Badge;
        });
        rt.frame(0.5);
        assert!(
            rt.elements().iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.ends_with("-lessons-badge"))),
            "FoldedLessons::Badge must render lessons-badge on folded header pill"
        );
        assert!(
            !rt.elements().iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.ends_with("-lesson-les-1"))),
            "FoldedLessons::Badge must not render inline card"
        );
        let hdr = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.ends_with("-hdr")))
            .expect("folded header button present");
        let hdr_name = hdr.accessible_name.or(hdr.label).unwrap_or_default();
        assert!(
            hdr_name.contains("1 lesson waits"),
            "folded header accessible label must include badge text, got {hdr_name:?}"
        );

        // Once approved (pending=false), neither card nor badge shows when folded.
        rt.update(|s, _| {
            if let Some(mem) = s.app.rooms.get_mut(&55).and_then(|r| r.memory.as_mut()) {
                mem.lessons[0].pending = false;
            }
            s.app.folded_lessons = FoldedLessons::Card;
        });
        rt.frame(0.75);
        assert!(
            !rt.elements().iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.ends_with("-lesson-les-1"))),
            "approved lesson must disappear from folded activity group"
        );
    }

    #[test]
    fn par6_p055_wait_for_updates_holds_changed_session_until_view() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "https://pocket.example.test".into(),
        };
        st.app.connection_id = Some("conn-1".into());
        st.app.wait_for_updates = true;
        st.app.sessions = vec![
            SessionListItem {
                id: 1,
                title: Some("Alpha".into()),
                updated_at: 100,
                ended_at: Some(90),
                busy: false,
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 2,
                title: Some("Beta".into()),
                updated_at: 200,
                ended_at: None,
                busy: false,
                ..SessionListItem::default()
            },
        ];
        let mut r1 = RoomState::default();
        r1.header.id = 1;
        r1.header.title = "Alpha".into();
        let mut r2 = RoomState::default();
        r2.header.id = 2;
        r2.header.title = "Beta".into();
        st.app.rooms.insert(1, r1);
        st.app.rooms.insert(2, r2);
        st.app.active_session = Some(1);

        // Leave session 1 -> records snapshot (updated_at=100).
        st.select_session(2);
        assert_eq!(st.session_hold.holding, None);

        // Returning to session 1 with no changes shows it immediately without holding.
        st.select_session(1);
        assert_eq!(st.session_hold.holding, None);

        // Leave session 1 again, then session 1 updates while away.
        st.select_session(2);
        st.app.sessions[0].updated_at = 250;

        // Returning with wait_for_updates=true holds behind loading view until fresh View arrives.
        st.select_session(1);
        assert_eq!(st.session_hold.holding, Some(1));

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-holding-updates-1")),
            "holding session must render primary-holding-updates-1 loading view"
        );

        // Fresh ServerEvent::View clears hold and renders the room normally.
        let view = ViewPayload {
            conversation: ConversationHeader {
                id: 1,
                title: "Alpha".into(),
                ..ConversationHeader::default()
            },
            ..ViewPayload::default()
        };
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(view))));
        });
        assert_eq!(rt.state.session_hold.holding, None);
        rt.frame(0.25);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-holding-updates-1")),
            "fresh View must clear holding loading view"
        );
    }
}
