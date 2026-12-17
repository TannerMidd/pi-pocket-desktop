
use pp_protocol::types::ConversationId;
use pp_state::ThinkingMode;
use rune::{Color, Cursor, El, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;

use super::super::util::truncate_chars;

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_thinking_item(
    s: &DesktopState,
    conv_id: ConversationId,
    thought_id: String,
    thought: &str,
    redacted: bool,
    partial: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if s.app.thinking_mode == ThinkingMode::Off {
        return None;
    }

    let trimmed = thought.trim();
    if trimmed.is_empty() && !redacted && !partial {
        return None;
    }

    let toggle_key = format!("{conv_id}:{thought_id}");
    let default_open = s.app.thinking_mode == ThinkingMode::Open;
    let is_open = default_open ^ s.app.expanded_thoughts.contains(&toggle_key);

    let preview = if redacted {
        "Redacted reasoning".to_string()
    } else {
        let first_line = trimmed.lines().next().unwrap_or("");
        truncate_chars(first_line, 96)
    };

    let header_label = if partial { "Thinking…" } else { "Thought" };
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    let toggle_press = toggle_key.clone();
    let mut hdr = row()
        .key(format!("{pane_key}-{thought_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .px(6.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_thoughts.remove(&toggle_press) {
                state.app.expanded_thoughts.insert(toggle_press.clone());
            }
        })
        .child(icons::svg(chevron_icon, 12.0, t.muted))
        .child(text(header_label).font(k.ty.small_medium).color(t.muted));

    if !is_open && !preview.is_empty() {
        hdr = hdr.child(
            text(preview)
                .font(k.ty.small.italic())
                .color(t.faint)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }

    let mut container = col()
        .key(format!("{pane_key}-{thought_id}"))
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(hdr);

    if is_open {
        let body_text = if redacted {
            "Reasoning content was redacted by the model provider."
        } else if trimmed.is_empty() {
            "…"
        } else {
            trimmed
        };
        container = container.child(
            col().key(format!("{pane_key}-{thought_id}-body"))
                .w_full()
                .px(11.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(mix(t.pane, t.well, 0.65))
                .border(1.0, t.hair)
                .child(
                    text(body_text)
                        .font(k.ty.ui.italic())
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    Some(container)
}

