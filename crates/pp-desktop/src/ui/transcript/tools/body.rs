
use pp_protocol::types::{
    ClientEntry, ClientToolSlot,
};
use pp_state::RoomState;
use rune::{El, col};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::super::user::render_entry_images;
use super::body_agents::{try_render_agents_early_body, try_render_subagent_brief};
use super::body_files::try_render_files_body;
use super::body_other::{append_fallback_result, append_other_args};
use super::body_shell::try_render_shell_body;
use super::toolbar::render_step_toolbar;
use super::{call_has_clipped_args, is_clipped_value, maybe_append_load_full};

pub(super) enum BodyStep {
    Done(El),
    Continue(El),
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_tool_body(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    call_id: &str,
    stable_id: &str,
    name: &str,
    args: &Value,
    result: Option<&ClientEntry>,
    live_slot: Option<&ClientToolSlot>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let lower = name.to_ascii_lowercase();
    let (result_id, result_text, result_is_error, result_clipped, result_images) = match result {
        Some(ClientEntry::ToolResult {
            id,
            text,
            is_error,
            clipped,
            images,
            ..
        }) => (
            Some(*id),
            text.as_str(),
            *is_error,
            clipped.as_ref().is_some_and(is_clipped_value),
            images.unwrap_or(0),
        ),
        _ => (
            None,
            live_slot
                .and_then(|slot| slot.output.as_deref())
                .unwrap_or(""),
            false,
            false,
            0,
        ),
    };
    let call_clipped = call_has_clipped_args(room, entry_id, call_id);
    let details = result
        .and_then(|r| match r {
            ClientEntry::ToolResult { details, .. } => details.as_ref(),
            _ => None,
        })
        .or_else(|| live_slot.and_then(|slot| slot.details.as_ref()));

    let mut body = col()
        .key(format!("{pane_key}-tc-{stable_id}-body"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .pt(6.0)
        .pb(10.0)
        .gap(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

    if let Some(toolbar_el) = render_step_toolbar(
        s,
        conv_id,
        stable_id,
        &lower,
        args,
        details,
        result_text,
        result_is_error,
        pane_key,
        k,
        t,
    ) {
        body = body.child(toolbar_el);
    }

    // Inline tool-result images (e.g. `read` image or browser screenshot)
    if let Some(res_id) = result_id
        && result_images > 0
        && let Some(imgs_el) =
            render_entry_images(s, conv_id, res_id, result_images, "", pane_key, k, t)
    {
        body = body.child(imgs_el);
    }

    body = match try_render_agents_early_body(
        body, room, conv_id, entry_id, stable_id, &lower, args, details,
        result_id, result_text, call_clipped, result_clipped, pane_key, k, t,
    ) {
        BodyStep::Done(done) => return done,
        BodyStep::Continue(body) => body,
    };

    body = match try_render_shell_body(
        body, conv_id, entry_id, stable_id, &lower, args,
        result_id, result_text, call_clipped, result_clipped, pane_key, k, t,
    ) {
        BodyStep::Done(done) => return done,
        BodyStep::Continue(body) => body,
    };

    body = match try_render_files_body(
        s, body, conv_id, entry_id, stable_id, &lower, args, details,
        result_id, result_text, call_clipped, result_clipped, pane_key, k, t,
    ) {
        BodyStep::Done(done) => return done,
        BodyStep::Continue(body) => body,
    };

    body = match try_render_subagent_brief(body, &lower, args, stable_id, pane_key, k, t) {
        BodyStep::Done(b) => b,
        BodyStep::Continue(b) => append_other_args(b, name, args, stable_id, pane_key, k, t),
    };

    body = append_fallback_result(body, result_text, stable_id, pane_key, k, t);

    maybe_append_load_full(
        body,
        conv_id,
        entry_id,
        result_id,
        call_clipped,
        result_clipped,
        stable_id,
        pane_key,
        k,
        t,
    )
}

