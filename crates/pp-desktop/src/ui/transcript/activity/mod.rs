mod summary;
mod thinking;


use pp_protocol::types::ClientEntry;
use pp_state::{ActivityItem, RoomState, ThinkingMode};
use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

use super::{TranscriptMetrics, activity_group_is_live};
use super::inline_artifact::{
    InlineArtifactRef, published as published_inline_artifact, render_inline_artifact_card,
};
use super::tools::{is_clipped_value, render_standalone_tool_result, render_tool_card};
use self::summary::{format_activity_summary, format_group_duration};
pub(crate) use self::thinking::render_thinking_item;
use self::thinking::render_thinking_line;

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
    let default_open = !s.app.fold_activity || has_running || has_error;
    let is_expanded = default_open ^ s.app.expanded_groups.contains(&toggle_key);

    let status_icon = if has_running {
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

    let summary_text = format_activity_summary(items, total_tools, s.app.thinking_mode);
    let is_live = activity_group_is_live(items, has_running);
    let group_time = format_group_duration(s, room, items, is_live);
    let hdr_label = match &group_time {
        Some(dur) => format!("{summary_text} {dur}"),
        None => summary_text.clone(),
    };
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
            } else if has_running {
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

    let header_pill = headless::Button::new(kit_focus_ring(
        header_pill.cursor(Cursor::Pointer).hit(),
        k,
    ))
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
    }

    let mut inline_cards: Vec<InlineCard<'_>> = Vec::new();
    for item in items {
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

    let mut group_col = col()
        .key(format!("{pane_key}-seg-grp-{group_id}"))
        .w_full()
        .min_w(0.0)
        .gap(metrics.block_gap)
        .child(header_pill);

    for card in &inline_cards {
        match card {
            InlineCard::Surface(surface) => {
                group_col = group_col.child(crate::ui::surfaces::render_surface_card(
                    s,
                    room.header.id,
                    surface,
                    pane_key,
                    k,
                ));
            }
            InlineCard::Artifact(art) => {
                group_col = group_col.child(render_inline_artifact_card(
                    s,
                    room.header.id,
                    art,
                    pane_key,
                    k,
                    t,
                ));
            }
        }
    }

    if is_expanded {
        let mut rail = col()
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-rail"))
            .min_w(0.0)
            .ml(10.0)
            .pl(14.0)
            .py(2.0)
            .gap(metrics.block_gap)
            .border_sides([0.0, 0.0, 0.0, 2.0], t.hair_strong);

        let mut rendered_any = false;
        for (item_idx, item) in items.iter().enumerate() {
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
                        rail = rail.child(node);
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
                    rail = rail.child(render_tool_card(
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
                        rail = rail.child(render_standalone_tool_result(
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
                        ));
                        rendered_any = true;
                    }
                }
            }
        }

        if rendered_any {
            group_col = group_col.child(rail);
        }
    }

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
