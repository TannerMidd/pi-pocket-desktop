
use pp_protocol::types::ConversationId;
use rune::{El, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::theme_kit::PocketTokens;

use super::super::util::{extract_edit_diff_lines, looks_like_diff};
use super::super::wells::render_diff_well;
use super::body::BodyStep;
use super::maybe_append_load_full;

#[allow(clippy::too_many_arguments)]
pub(super) fn try_render_files_body(
    mut body: El,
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
    // Standard `edit` / `patch`
    if matches!(lower, "edit" | "str_replace" | "patch" | "apply_patch") {
        let diff_lines = extract_edit_diff_lines(args, details, result_text);
        if !diff_lines.is_empty() {
            body = body.child(render_diff_well(
                format!("{pane_key}-tc-{stable_id}-diff"),
                &diff_lines,
                k,
                t,
            ));
            if !result_text.trim().is_empty() && !looks_like_diff(result_text) {
                body = body.child(
                    text(result_text.trim())
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere(),
                );
            }
            return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
        }
    }

    BodyStep::Continue(body)
}
