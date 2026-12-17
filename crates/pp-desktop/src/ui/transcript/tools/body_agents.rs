
use pp_protocol::types::ConversationId;
use pp_state::RoomState;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::super::util::{format_duration_ms, truncate_chars};
use super::super::wells::render_mono_well;
use super::body::BodyStep;
use super::{maybe_append_load_full, render_ask_answers_dl};

#[allow(clippy::too_many_arguments)]
pub(super) fn try_render_agents_early_body(
    mut body: El,
    room: &RoomState,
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
    // Special tool: `ask` completed answers (<dl>-style Q&A summary)
    if lower == "ask"
        && let Some(answers) = details
            .and_then(|d| d.get("answers"))
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
    {
        body = body.child(render_ask_answers_dl(
            format!("{pane_key}-tc-{stable_id}-ask-ans"),
            answers,
            k,
            t,
        ));
        return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
    }

    // Special tool: `codemode` (code snippet preview + nested inner tool-call timeline)
    if lower == "codemode" {
        if let Some(code) = args.get("code").and_then(Value::as_str).filter(|c| !c.trim().is_empty()) {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-cm-code"),
                code,
                k,
                t,
            ));
        }
        let nested = details
            .and_then(|d| d.get("calls").or_else(|| d.get("steps")))
            .and_then(Value::as_array);
        if let Some(calls) = nested
            && !calls.is_empty()
        {
            let mut timeline = col()
                .key(format!("{pane_key}-tc-{stable_id}-cm-calls"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(4.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair);

            for (c_idx, call_val) in calls.iter().enumerate() {
                let st = call_val
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("ok");
                let st_icon = match st {
                    "ok" | "done" => icons::svg(&icons::CHECK, 12.0, t.ok),
                    "running" => el().size(6.0, 6.0).radius(3.0).fill(t.brand),
                    "cancelled" | "canceled" => icons::svg(&icons::CLOSE, 11.5, t.muted),
                    _ => icons::svg(&icons::ALERT, 12.0, t.err),
                };
                let cname = call_val
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("call");
                let dur = call_val
                    .get("durationMs")
                    .and_then(Value::as_u64)
                    .map(format_duration_ms);
                let err_txt = call_val.get("error").and_then(Value::as_str);

                let mut item_row = row()
                    .key(format!("{pane_key}-tc-{stable_id}-cm-{c_idx}"))
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(7.0)
                    .child(st_icon)
                    .child(text(cname).font(k.ty.mono).color(t.text).truncate());

                if let Some(d) = dur {
                    item_row = item_row.child(text(d).font(k.ty.small).color(t.faint));
                }
                if let Some(e) = err_txt.filter(|s| !s.trim().is_empty()) {
                    item_row = item_row.child(
                        text(truncate_chars(e, 100))
                            .font(k.ty.small)
                            .color(t.err)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    );
                }
                timeline = timeline.child(item_row);
            }
            body = body.child(timeline);
        }
        if !result_text.is_empty() {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-cm-out"),
                result_text,
                k,
                t,
            ));
        }
        return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
    }

    // Special tool: `transcript_search` & `transcript_read` (clickable `e#<id>` hit rows)
    if matches!(lower, "transcript_search" | "transcript_read") {
        let hits_arr = details
            .and_then(|d| d.get("hits").or_else(|| d.get("entries")))
            .and_then(Value::as_array);
        if let Some(hits) = hits_arr
            && !hits.is_empty()
        {
            let mut hit_list = col()
                .key(format!("{pane_key}-tc-{stable_id}-hits"))
                .w_full()
                .min_w(0.0)
                .gap(5.0);

            for (h_idx, hit) in hits.iter().enumerate() {
                let Some(hit_eid) = hit
                    .get("entryId")
                    .or_else(|| hit.get("entry_id"))
                    .and_then(Value::as_u64)
                else {
                    continue;
                };
                let role_lbl = hit
                    .get("roleLabel")
                    .or_else(|| hit.get("role"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let clipped_hit = hit
                    .get("clipped")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let snippet = hit
                    .get("snippet")
                    .or_else(|| hit.get("preview"))
                    .and_then(Value::as_str)
                    .map(|s| truncate_chars(s.trim(), 200))
                    .unwrap_or_default();
                let in_current = room.entries.contains_key(&hit_eid);

                let mut chip = row()
                    .key(format!("{pane_key}-tc-{stable_id}-hit-chip-{h_idx}"))
                    .items_center()
                    .gap(5.0)
                    .px(8.0)
                    .py(3.0)
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .hover_fill(t.brand.alpha(0.24))
                    .border(1.0, t.brand.alpha(0.38))
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.highlighted_entry_id = Some(hit_eid);
                        if !in_current {
                            st.send_command(BackendCommand::LoadEarlierHistory {
                                id: conv_id,
                                before: None,
                                around: Some(hit_eid),
                                until: None,
                            });
                        }
                        st.app.push_notice("info", format!("Jumped to e#{hit_eid}"));
                    })
                    .child(text(format!("e#{hit_eid}")).font(k.ty.mono).color(t.brand));

                if !role_lbl.is_empty() {
                    chip = chip.child(
                        text(format!("· {role_lbl}"))
                            .font(k.ty.small)
                            .color(t.muted),
                    );
                }
                if clipped_hit {
                    chip = chip.child(text("clipped").font(k.ty.small).color(t.faint));
                }

                let mut hit_row = row()
                    .key(format!("{pane_key}-tc-{stable_id}-hit-{h_idx}"))
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(8.0)
                    .child(chip);

                if !snippet.is_empty() {
                    hit_row = hit_row.child(
                        text(snippet)
                            .font(k.ty.small)
                            .color(t.muted)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    );
                }
                hit_list = hit_list.child(hit_row);
            }
            body = body.child(hit_list);
            return BodyStep::Done(maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t));
        }
    }

    BodyStep::Continue(body)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_render_subagent_brief(
    mut body: El,
    lower: &str,
    args: &Value,
    stable_id: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> BodyStep {
    // Subagent message preview
    if lower == "subagent"
        && let Some(msg) = args.get("message").and_then(Value::as_str).filter(|m| !m.trim().is_empty())
    {
        body = body.child(
            col().key(format!("{pane_key}-tc-{stable_id}-submsg"))
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(msg)
                        .font(k.ty.ui)
                        .color(t.body)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
        return BodyStep::Done(body);
    }
    BodyStep::Continue(body)
}
