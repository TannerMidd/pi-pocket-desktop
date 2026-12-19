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
    let lower = name.to_ascii_lowercase();

    // Browser calls show the full multi-line script when expanded (P-097, web/transcript-activity.js:847).
    if lower == "browser"
        && let Some(script) = args
            .get("script")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    {
        body = body.child(render_mono_well(
            format!("{pane_key}-tc-{stable_id}-script"),
            script,
            k,
            t,
        ));
        return body;
    }

    // Artifact calls show the full content or edits payload when expanded (web/transcript-activity.js:839).
    if matches!(lower.as_str(), "artifact" | "artifact_inline") {
        if let Some(content) = args
            .get("content")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-art-content"),
                content,
                k,
                t,
            ));
            return body;
        }
        if let Some(edits) = args.get("edits").filter(|v| !v.is_null())
            && let Ok(pretty) = serde_json::to_string_pretty(edits)
        {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-art-edits"),
                &pretty,
                k,
                t,
            ));
            return body;
        }
    }

    if let Some(arg_summary) = format_tool_args_summary(name, args) {
        body = body.child(
            col().key(format!("{pane_key}-tc-{stable_id}-args"))
                .w_full()
                .min_w(0.0)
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
