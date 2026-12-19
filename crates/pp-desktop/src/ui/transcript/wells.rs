
use rune::{Color, El, col, el, text};
use rune_kit::{AnsiLog, AnsiLogView, Kit};

use crate::theme_kit::{PocketTokens, mix};

use super::util::{MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES, MAX_DIFF_LINES, cap_output};

// ---------------------------------------------------------------------------
// Output Wells & Formatting Helpers
// ---------------------------------------------------------------------------

pub(crate) fn render_ansi_well(key: String, raw: &str, k: &Kit, t: &PocketTokens) -> El {
    let (capped, hidden_lines) = cap_output(raw, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);
    let log = AnsiLog::parse(&capped);
    let view = AnsiLogView::new(&log)
        .plain()
        .wrap_anywhere(true)
        .internal_scroll(false)
        .pad_x(10.0)
        .pad_y(8.0)
        .build(k);

    let mut box_el = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row)
        .child(view);

    if hidden_lines > 0 {
        box_el = box_el.child(
            el().key(format!("{key}-more"))
                .w_full()
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden_lines} more lines omitted"))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    box_el
}

pub(crate) fn render_mono_well(key: String, raw: &str, k: &Kit, t: &PocketTokens) -> El {
    let (capped, hidden_lines) = cap_output(raw, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);

    let mut box_el = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row)
        .child(
            col().key(format!("{key}-txt"))
                .w_full()
                .px(10.0)
                .py(8.0)
                .child(
                    text(capped)
                        .font(k.ty.mono)
                        .color(t.body)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );

    if hidden_lines > 0 {
        box_el = box_el.child(
            el().key(format!("{key}-more"))
                .w_full()
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden_lines} more lines omitted"))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    box_el
}

pub(crate) fn render_diff_well(key: String, lines: &[String], k: &Kit, t: &PocketTokens) -> El {
    let total = lines.len();
    let shown = total.min(MAX_DIFF_LINES);
    let hidden = total.saturating_sub(shown);

    let mut stack = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row)
        .selection_group(true);

    for (idx, line) in lines.iter().take(shown).enumerate() {
        let (fg, bg) = if line.starts_with("@@") {
            (t.link, mix(t.well, t.link, 0.09))
        } else if line.starts_with('+') && !line.starts_with("+++") {
            (t.ok, t.ok_soft)
        } else if line.starts_with('-') && !line.starts_with("---") {
            (t.err, t.err_soft)
        } else {
            (t.muted, Color::TRANSPARENT)
        };

        let display_line = if line.is_empty() { " " } else { line.as_str() };

        stack = stack.child(
            col().key(format!("{key}-l-{idx}"))
                .w_full()
                .px(10.0)
                .py(1.0)
                .fill(bg)
                .child(
                    text(display_line)
                        .font(k.ty.mono)
                        .color(fg)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    if hidden > 0 {
        stack = stack.child(
            el().key(format!("{key}-more"))
                .w_full()
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden} more diff lines omitted"))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    stack
}

pub(crate) fn status_pill(
    key: String,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    el().key(key)
        .px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .child(text(label).font(k.ty.small_medium).color(fg))
}

