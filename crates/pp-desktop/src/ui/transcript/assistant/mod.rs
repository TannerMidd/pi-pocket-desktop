mod actions;
mod reactions;
mod recovery;


use pp_protocol::types::{
    ClientBlock, ClientEntry,
};
use pp_state::{
    AppAction, RoomState,
    SendMode,
};
use rune::{Cursor, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, full_entry_markdown};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::markdown::reply_md;

use super::util::extract_quote_excerpt;
use super::TranscriptMetrics;
use super::activity::render_thinking_item;
use self::actions::render_answer_actions;
use self::recovery::render_turn_recovery_error;

// ---------------------------------------------------------------------------
// Assistant Entries, Coral `π` Avatar, Inline Footer, & TurnRecovery
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_assistant_entry(
    s: &DesktopState,
    room: &RoomState,
    entry: &ClientEntry,
    id: u64,
    blocks: &[ClientBlock],
    stop_reason: Option<&str>,
    error: Option<&str>,
    model: Option<&str>,
    at: Option<u64>,
    is_latest: bool,
    answer_end: bool,
    room_busy: bool,
    has_ask_someone: bool,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let mut thoughts_col = col()
        .key(format!("{pane_key}-asst-{id}-thoughts"))
        .w_full()
        .min_w(0.0)
        .gap(4.0);
    let mut has_thoughts = false;

    let mut body_col = col()
        .key(format!("{pane_key}-asst-{id}-body"))
        .grow(1.0)
        .min_w(0.0)
        .gap(metrics.block_gap);
    let mut has_reply_body = false;
    let mut quote_source = String::new();

    for (idx, block) in blocks.iter().enumerate() {
        match block {
            ClientBlock::Thinking {
                text: thought,
                redacted,
                partial,
            } => {
                if let Some(node) = render_thinking_item(
                    s,
                    room.header.id,
                    format!("asst-thought-{id}-{idx}"),
                    thought,
                    redacted.unwrap_or(false),
                    partial.unwrap_or(false),
                    pane_key,
                    k,
                    t,
                ) {
                    thoughts_col = thoughts_col.child(node);
                    has_thoughts = true;
                }
            }
            ClientBlock::Text { text: md } if !md.trim().is_empty() => {
                if quote_source.is_empty() {
                    quote_source = extract_quote_excerpt(md);
                }
                let md_el = reply_md(md, s, Some(room.header.id), k)
                    .key(format!("{pane_key}-md-{id}-{idx}"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .windowed(md.len() > 2048)
                    .build(k);
                body_col = body_col.child(md_el);
                has_reply_body = true;
            }
            ClientBlock::Text { .. } | ClientBlock::ToolCall { .. } | ClientBlock::Unknown => {}
        }
    }

    let is_error_stop = error.is_some_and(|e| !e.trim().is_empty()) || stop_reason == Some("error");
    let is_aborted = stop_reason == Some("aborted");

    if is_error_stop {
        let err_msg = error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or("The model request failed.");
        let mut err_card = col()
            .key(format!("{pane_key}-asst-{id}-err"))
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(10.0)
            .gap(8.0)
            .radius(t.r_card)
            .fill(t.err_soft)
            .border(1.0, t.err)
            .child(
                row()
                    .key(format!("{pane_key}-asst-{id}-err-hdr"))
                    .items_center()
                    .gap(6.0)
                    .child(icons::svg(&icons::ALERT, 14.5, t.err))
                    .child(text("Model request failed").font(k.ty.ui_medium).color(t.err)),
            )
            .child(
                text(err_msg)
                    .font(k.ty.ui)
                    .color(t.text)
                    .wrap()
                    .wrap_anywhere()
                    .selectable(true)
                    .selection_color(k.selection()),
            );

        if is_latest && !room_busy {
            err_card = err_card.child(render_turn_recovery_error(
                room,
                id,
                err_msg,
                pane_key,
                k,
                t,
            ));
        }

        body_col = body_col.child(err_card);
        has_reply_body = true;
    }

    if is_aborted {
        let mut stopped_row = row()
            .key(format!("{pane_key}-asst-{id}-aborted"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(10.0)
            .pt(2.0)
            .child(text("Stopped.").font(k.ty.small).color(t.muted));

        if is_latest && !room_busy {
            let conv_id = room.header.id;
            stopped_row = stopped_row.child(
                row()
                    .key(format!("{pane_key}-asst-{id}-continue"))
                    .items_center()
                    .gap(5.0)
                    .px(10.0)
                    .py(4.0)
                    .radius(t.r_control)
                    .fill(t.card_raised)
                    .hover_fill(k.c.hover)
                    .press_fill(k.c.pressed)
                    .border(1.0, t.hair_strong)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.dispatch(AppAction::Submit {
                            id: conv_id,
                            text: "Continue".to_string(),
                            mode: SendMode::FollowUp,
                        });
                    })
                    .child(text("Continue").font(k.ty.small_medium).color(t.text))
                    .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.text)),
            );
        }

        body_col = body_col.child(stopped_row);
        has_reply_body = true;
    }

    if !has_thoughts && !has_reply_body {
        return None;
    }

    // Only a final answer carries its actions: the last run of its words (web `item.end`), and
    // not a step between tool calls (`stopReason == "toolUse"`, web `AnswerEnd`, X-118).
    if has_reply_body && answer_end && stop_reason != Some("toolUse") {
        let full_md = full_entry_markdown(entry);
        body_col = body_col.child(render_answer_actions(
            s,
            room,
            id,
            model,
            at,
            full_md,
            quote_source,
            has_ask_someone,
            pane_key,
            k,
            t,
        ));
    }

    let mut outer = col()
        .key(format!("{pane_key}-asst-{id}"))
        .w_full()
        .min_w(0.0)
        .gap(6.0);

    if has_thoughts {
        outer = outer.child(thoughts_col);
    }

    if has_reply_body {
        // Crisp coral `π` avatar glyph on the left margin, aligned cleanly with the first paragraph.
        let pi_avatar = el()
            .key(format!("{pane_key}-asst-{id}-pi"))
            .w(22.0)
            .pt(1.0)
            .child(
                text("π")
                    .font(TextStyle::new(15.0, 700.0).lh(22.0))
                    .color(t.brand),
            );

        outer = outer.child(
            row()
                .key(format!("{pane_key}-asst-{id}-row"))
                .w_full()
                .min_w(0.0)
                .items_start()
                .gap(8.0)
                .child(pi_avatar)
                .child(body_col),
        );
    }

    Some(outer)
}

