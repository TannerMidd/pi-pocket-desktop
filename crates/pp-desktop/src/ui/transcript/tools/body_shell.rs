
use pp_protocol::types::ConversationId;
use rune::{El, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::theme_kit::PocketTokens;

use super::super::wells::render_ansi_well;
use super::body::BodyStep;
use super::maybe_append_load_full;

#[allow(clippy::too_many_arguments)]
pub(super) fn try_render_shell_body(
    mut body: El,
    conv_id: ConversationId,
    entry_id: u64,
    stable_id: &str,
    lower: &str,
    args: &Value,
    result_id: Option<u64>,
    result_text: &str,
    call_clipped: bool,
    result_clipped: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> BodyStep {
    // Standard `bash` / `shell`
    if matches!(
        lower,
        "bash" | "shell" | "sh" | "exec" | "terminal"
    ) {
        if let Some(cmd) = args
            .get("command")
            .or_else(|| args.get("cmd"))
            .and_then(Value::as_str)
            .filter(|c| !c.trim().is_empty())
        {
            body = body.child(
                row()
                    .key(format!("{pane_key}-tc-{stable_id}-cmd"))
                    .w_full()
                    .min_w(0.0)
                    .items_start()
                    .gap(6.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text("$").font(k.ty.mono).color(t.brand))
                    .child(
                        text(cmd)
                            .font(k.ty.mono)
                            .color(t.text)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .wrap_anywhere()
                            .selectable(true)
                            .selection_color(k.selection()),
                    ),
            );
        }

        if !result_text.is_empty() {
            body = body.child(render_ansi_well(
                format!("{pane_key}-tc-{stable_id}-ansi"),
                result_text,
                k,
                t,
            ));
        } else {
            body = body.child(text("No output").font(k.ty.small).color(t.faint));
        }
        return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
    }

    BodyStep::Continue(body)
}
