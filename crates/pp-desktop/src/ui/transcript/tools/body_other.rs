
use rune::{El, col, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::theme_kit::PocketTokens;

use super::super::wells::{render_ansi_well, render_mono_well};
use super::format_tool_args_summary;

#[allow(clippy::too_many_arguments)]
pub(super) fn append_other_args(
    mut body: El,
    name: &str,
    args: &Value,
    stable_id: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if let Some(arg_summary) = format_tool_args_summary(name, args) {
        body = body.child(
            col().key(format!("{pane_key}-tc-{stable_id}-args"))
                .w_full()
                .px(10.0)
                .py(6.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(arg_summary)
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    body
}

pub(super) fn append_fallback_result(
    mut body: El,
    result_text: &str,
    stable_id: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if !result_text.is_empty() {
        if result_text.contains('\x1b') {
            body = body.child(render_ansi_well(
                format!("{pane_key}-tc-{stable_id}-ansi"),
                result_text,
                k,
                t,
            ));
        } else {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-out"),
                result_text,
                k,
                t,
            ));
        }
    }

    body
}
