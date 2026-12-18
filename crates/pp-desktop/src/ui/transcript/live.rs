use std::collections::HashSet;

use pp_protocol::types::{
    ClientBlock, ClientEntry, ClientToolSlot,
};
use pp_state::{
    AppAction, RoomState,
};
use rune::{Color, Cursor, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::ui::markdown::reply_md;

use super::util::truncate_chars;
use super::wells::{render_ansi_well, status_pill};
use super::TranscriptMetrics;
use super::activity::render_thinking_item;
use super::tools::{extract_tool_subject, friendly_tool_label, tool_icon};

// ---------------------------------------------------------------------------
// Live Streaming Section
// ---------------------------------------------------------------------------

pub(super) fn render_live_section(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut section = col()
        .key(format!("{pane_key}-live-sec"))
        .w_full()
        .min_w(0.0)
        .gap(metrics.block_gap);

    let mut paired_calls: HashSet<&str> = HashSet::new();
    for entry in room.entries.values() {
        if let ClientEntry::Assistant { blocks, .. } = entry {
            for b in blocks {
                if let ClientBlock::ToolCall { id, .. } = b
                    && !id.is_empty()
                {
                    paired_calls.insert(id.as_str());
                }
            }
        }
    }

    for (idx, block) in room.live_blocks.iter().enumerate() {
        match block {
            ClientBlock::Thinking {
                text: thought,
                redacted,
                partial,
            } => {
                if let Some(node) = render_thinking_item(
                    s,
                    room.header.id,
                    format!("live-thought-{idx}"),
                    thought,
                    redacted.unwrap_or(false),
                    partial.unwrap_or(true),
                    pane_key,
                    k,
                    t,
                ) {
                    section = section.child(node);
                }
            }
            ClientBlock::Text { text: txt } if !txt.trim().is_empty() => {
                let md = reply_md(txt, s, Some(room.header.id), k)
                    .streaming(true)
                    .key(format!("{pane_key}-live-{idx}"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .build(k);
                let pi_avatar = el()
                    .key(format!("{pane_key}-live-{idx}-pi"))
                    .w(22.0)
                    .pt(1.0)
                    .child(
                        text("π")
                            .font(TextStyle::new(15.0, 700.0).lh(22.0))
                            .color(t.brand),
                    );
                section = section.child(
                    row()
                        .key(format!("{pane_key}-live-{idx}-row"))
                        .w_full()
                        .min_w(0.0)
                        .items_start()
                        .gap(8.0)
                        .child(pi_avatar)
                        .child(col().grow(1.0).min_w(0.0).child(md)),
                );
            }
            ClientBlock::ToolCall {
                id, name, args, ..
            } => {
                let already_in_slots = room.live.tools.iter().any(|slot| slot.call_id == *id);
                if !already_in_slots {
                    let (icon, icon_color) = tool_icon(name, t);
                    let display_name = friendly_tool_label(name, args);
                    let subj = extract_tool_subject(name, args);
                    section = section.child(
                        row()
                            .key(format!("{pane_key}-live-tc-{idx}"))
                            .w_full()
                            .min_w(0.0)
                            .items_center()
                            .gap(8.0)
                            .px(10.0)
                            .py(7.0)
                            .radius(t.r_card)
                            .fill(t.card)
                            .border(1.0, mix(t.hair, t.brand, 0.4))
                            .child(icons::svg(icon, 13.5, icon_color))
                            .child(text(display_name).font(k.ty.ui_medium).color(t.text).truncate())
                            .child(
                                text(subj)
                                    .font(k.ty.mono)
                                    .color(t.muted)
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(status_pill(
                                format!("{pane_key}-live-tc-{idx}-st"),
                                "preparing",
                                t.brand,
                                t.brand_soft,
                                k,
                                t,
                            )),
                    );
                }
            }
            ClientBlock::Text { .. } | ClientBlock::Unknown => {}
        }
    }

    for (idx, slot) in room.live.tools.iter().enumerate() {
        if !slot.call_id.is_empty() && paired_calls.contains(slot.call_id.as_str()) {
            continue;
        }
        section = section.child(render_live_tool_slot(slot, idx, pane_key, k, t));
    }

    section = section.child(render_live_line(s, room, pane_key, k, t));
    section
}

fn render_live_tool_slot(
    slot: &ClientToolSlot,
    idx: usize,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slot_id = if slot.call_id.is_empty() {
        format!("slot-{idx}")
    } else {
        slot.call_id.clone()
    };
    let (icon, icon_color) = tool_icon(&slot.name, t);
    let (st_label, st_fg, st_bg, border_tint) =
        if slot.status.eq_ignore_ascii_case("waiting_approval") {
            ("approval", t.warn, t.warn_soft, t.warn)
        } else if slot.status.eq_ignore_ascii_case("error")
            || slot.status.eq_ignore_ascii_case("failed")
        {
            ("error", t.err, t.err_soft, t.err)
        } else if slot.status.eq_ignore_ascii_case("done") {
            ("done", t.ok, t.ok_soft, t.ok)
        } else {
            ("running", t.brand, t.brand_soft, t.brand)
        };

    let header = row()
        .key(format!("{pane_key}-lt-{slot_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .child(icons::svg(icon, 13.5, icon_color))
        .child(text(slot.name.as_str()).font(k.ty.ui_medium).color(t.text).truncate())
        .child(el().grow(1.0))
        .child(status_pill(
            format!("{pane_key}-lt-{slot_id}-st"),
            st_label,
            st_fg,
            st_bg,
            k,
            t,
        ));

    let mut card = col()
        .key(format!("{pane_key}-lt-{slot_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, mix(t.hair, border_tint, 0.45))
        .clip_rounded(t.r_card)
        .child(header);

    if let Some(output) = slot.output.as_deref().filter(|o| !o.trim().is_empty()) {
        card = card.child(
            col()
                .key(format!("{pane_key}-lt-{slot_id}-body"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .pt(2.0)
                .pb(10.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(render_ansi_well(
                    format!("{pane_key}-lt-{slot_id}-ansi"),
                    output,
                    k,
                    t,
                )),
        );
    }

    card
}

fn render_live_line(
    _s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;

    let is_thinking_tail = matches!(
        room.live_blocks.last(),
        Some(ClientBlock::Thinking { partial, .. }) if partial.unwrap_or(true)
    );

    let (dot_color, status_text): (Color, String) = if !room.approvals.is_empty() {
        (t.warn, "Waiting for approval".to_string())
    } else if let Some(limit) = &room.live.limit {
        let detail = if !limit.reason.trim().is_empty() {
            format!("Rate limited · {}", truncate_chars(&limit.reason, 48))
        } else if !limit.provider.trim().is_empty() {
            format!("Rate limited ({})", limit.provider)
        } else {
            "Rate limited".to_string()
        };
        (t.warn, detail)
    } else if !room.live.compactions.is_empty() {
        (t.spark, "Compacting…".to_string())
    } else if room
        .live
        .generation
        .as_ref()
        .and_then(|g| g.retry.as_ref())
        .is_some()
    {
        (t.warn, "Retrying…".to_string())
    } else if is_thinking_tail {
        (t.brand, "Thinking…".to_string())
    } else if !room.live.tools.is_empty() {
        let running_names: Vec<&str> = room
            .live
            .tools
            .iter()
            .map(|tl| tl.name.as_str())
            .filter(|n| !n.is_empty())
            .take(2)
            .collect();
        if running_names.is_empty() {
            (t.brand, "Working…".to_string())
        } else {
            (t.brand, format!("Running {}…", running_names.join(", ")))
        }
    } else {
        (t.brand, "Working…".to_string())
    };

    let mut pill = row()
        .key(format!("{pane_key}-liveline"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(9.0)
        .px(12.0)
        .py(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, mix(t.hair, dot_color, 0.32))
        .child(
            el().key(format!("{pane_key}-liveline-dot"))
                .size(8.0, 8.0)
                .radius(t.r_pill)
                .fill(dot_color),
        )
        .child(text(status_text).font(k.ty.ui_medium).color(t.text).truncate());

    if let Some(tps) = room.stats.tokens_per_sec.filter(|v| *v > 0.0) {
        pill = pill.child(
            text(format!("{tps:.0} tok/s"))
                .font(k.ty.small)
                .color(t.faint),
        );
    }

    pill = pill.child(el().grow(1.0)).child(
        row()
            .key(format!("{pane_key}-liveline-stop"))
            .items_center()
            .gap(5.0)
            .px(9.0)
            .py(4.0)
            .radius(t.r_control)
            .fill(t.err_soft)
            .hover_fill(mix(t.err_soft, t.err, 0.22))
            .border(1.0, mix(t.hair, t.err, 0.5))
            .cursor(Cursor::Pointer)
            .on_press(move |state: &mut DesktopState| {
                state.dispatch(AppAction::Abort(conv_id));
            })
            .child(icons::svg(&icons::STOP, 11.5, t.err))
            .child(text("Stop").font(k.ty.small_medium).color(t.err)),
    );

    pill
}

