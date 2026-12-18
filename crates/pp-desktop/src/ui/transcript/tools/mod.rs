mod artifact;
mod body;
mod body_agents;
mod body_files;
mod body_other;
mod body_shell;
mod outcome;
mod toolbar;


use pp_protocol::types::{
    ClientBlock, ClientEntry, ClientToolSlot, ConversationId,
};
use pp_state::RoomState;
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::util::{format_duration_ms, truncate_chars};
use super::wells::{render_ansi_well, render_mono_well, render_diff_well, status_pill};
use super::user::render_entry_images;
use self::body::render_tool_body;
use self::outcome::{
    OutcomeTone, ResultDetails, StepStatus, ToolOutcome, compute_outcome, decision_of,
    format_decision_label, is_stopped_text,
};

pub(crate) fn friendly_tool_label(name: &str, args: &Value) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "subagent" => args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("subagent")
            .to_string(),
        "team" | "agent-teams" => match args.get("action").and_then(Value::as_str) {
            Some("start") => "start session".to_string(),
            Some("message" | "send") => "message session".to_string(),
            Some("list") => "list sessions".to_string(),
            Some("read") => "read session".to_string(),
            Some("accept") => "accept worker".to_string(),
            Some("stop") => "stop session".to_string(),
            Some("step") => "set step".to_string(),
            _ => "team".to_string(),
        },
        "antigravity" => match args
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(act) => format!("antigravity · {act}"),
            None => "antigravity".to_string(),
        },
        "transcript_search" => "search history".to_string(),
        "transcript_read" => "read history".to_string(),
        "ask_someone" => "draft a question".to_string(),
        "codemode" => "codemode".to_string(),
        _ => name.to_string(),
    }
}

pub(crate) fn is_clipped_value(val: &Value) -> bool {
    match val {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_u64().unwrap_or(0) > 0,
        Value::Object(map) => !map.is_empty(),
        Value::String(s) => !s.trim().is_empty(),
        _ => false,
    }
}

pub(crate) fn call_has_clipped_args(room: &RoomState, entry_id: u64, call_id: &str) -> bool {
    let Some(ClientEntry::Assistant { blocks, .. }) = room.entries.get(&entry_id) else {
        return false;
    };
    blocks.iter().any(|b| match b {
        ClientBlock::ToolCall { id, clipped, .. } if id == call_id => {
            clipped.as_ref().is_some_and(|m| !m.is_empty())
        }
        _ => false,
    })
}

fn call_partial_and_content_clipped(
    room: &RoomState,
    entry_id: u64,
    call_id: &str,
) -> (bool, bool) {
    if call_id.is_empty() {
        return (false, false);
    }
    let Some(ClientEntry::Assistant { blocks, .. }) = room.entries.get(&entry_id) else {
        return (false, false);
    };
    blocks
        .iter()
        .find_map(|b| match b {
            ClientBlock::ToolCall {
                id,
                clipped,
                partial,
                ..
            } if id == call_id => Some((
                partial.unwrap_or(false),
                clipped.as_ref().is_some_and(|m| m.contains_key("content")),
            )),
            _ => None,
        })
        .unwrap_or((false, false))
}

fn render_outcome_meta(
    key: String,
    status: StepStatus,
    outcome: Option<&ToolOutcome>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if let Some(out) = outcome {
        if let Some((added, removed)) = out.diff_counts {
            return row()
                .key(key)
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .child(text(format!("+{added}")).font(k.ty.small_medium).color(t.ok))
                .child(
                    text(format!("−{removed}"))
                        .font(k.ty.small_medium)
                        .color(t.err),
                );
        }

        let (fg, bg) = match out.tone {
            OutcomeTone::Ok => (t.ok, t.ok_soft),
            OutcomeTone::Warn => (t.warn, t.warn_soft),
            OutcomeTone::Err => (t.err, t.err_soft),
            OutcomeTone::Neutral => (t.muted, t.well),
        };
        return el()
            .key(key)
            .px(7.0)
            .py(2.0)
            .radius(t.r_pill)
            .fill(bg)
            .fluid()
            .child(
                text(out.text.clone())
                    .font(k.ty.small_medium)
                    .color(fg)
                    .truncate(),
            );
    }

    let (label, fg, bg) = match status {
        StepStatus::Error => ("error", t.err, t.err_soft),
        StepStatus::Denied => ("denied", t.muted, t.well),
        StepStatus::Stopped => ("stopped", t.muted, t.well),
        StepStatus::Running => ("running", t.brand, t.brand_soft),
        StepStatus::Approval { .. } => ("approval", t.warn, t.warn_soft),
        StepStatus::Done => ("done", t.ok, t.ok_soft),
        StepStatus::Pending => ("pending", t.muted, t.well),
    };
    status_pill(key, label, fg, bg, k, t)
}

fn render_decision_row(
    key: String,
    decision: &pp_protocol::types::ToolDecision,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let shield_color = if decision.allow { t.ok } else { t.err };
    row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .px(10.0)
        .pb(6.0)
        .child(icons::svg(&icons::SHIELD, 12.0, shield_color))
        .child(
            text(format_decision_label(decision))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        )
}

pub(crate) fn open_agy_run_viewer(st: &mut DesktopState, conv_id: ConversationId, run_id: &str) {
    st.agy_run_viewer = Some(Box::new(AgyRunViewerState {
        conv_id,
        run_id: run_id.to_string(),
        steps: None,
        raw_mode: false,
        raw_output: None,
        steer_draft: String::new(),
    }));
    st.send_command(BackendCommand::LoadAgySteps {
        conv_id,
        run_id: run_id.to_string(),
        since: 0,
        r#gen: String::new(),
        tail: 200,
    });
    st.open_overlay(Overlay::AgyRunView);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_tool_card(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    item_idx: usize,
    call_id: &str,
    name: &str,
    args: &Value,
    result: Option<&ClientEntry>,
    live_slot: Option<&ClientToolSlot>,
    is_error: bool,
    is_running: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let lower = name.to_ascii_lowercase();
    let toggle_key = if call_id.is_empty() {
        format!("{conv_id}:tool-{entry_id}-{item_idx}")
    } else {
        format!("{conv_id}:{call_id}")
    };
    let stable_id = if call_id.is_empty() {
        format!("{entry_id}-{item_idx}")
    } else {
        format!("{entry_id}-{item_idx}-{call_id}")
    };

    let details = result
        .and_then(|r| match r {
            ClientEntry::ToolResult { details, .. } => details.as_ref(),
            _ => None,
        })
        .or_else(|| live_slot.and_then(|slot| slot.details.as_ref()));

    // Keep completed `ask` answers & errors & running tools open by default
    let has_ask_answers = lower == "ask"
        && details
            .and_then(|d| d.get("answers"))
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
    let default_open = is_error || is_running || has_ask_answers;
    let is_open = default_open ^ s.app.expanded_tools.contains(&toggle_key);

    let (icon, icon_color) = tool_icon(name, t);
    let display_name = friendly_tool_label(name, args);
    let subject = extract_tool_subject(name, args);

    let (result_text, result_clipped, result_images, result_partial) = match result {
        Some(ClientEntry::ToolResult {
            text,
            clipped,
            images,
            partial,
            ..
        }) => (
            text.as_str(),
            clipped.as_ref().is_some_and(is_clipped_value),
            images.unwrap_or(0),
            partial.unwrap_or(false),
        ),
        _ => ("", false, 0, false),
    };

    let decision = room
        .decision(call_id)
        .or_else(|| decision_of(&room.decisions, call_id, name, is_error));
    let pending_approval = (!call_id.is_empty())
        .then(|| {
            room.approvals
                .iter()
                .find(|a| a.call_id.as_deref() == Some(call_id))
        })
        .flatten();

    let step_status = if pending_approval.is_some()
        || live_slot.is_some_and(|slot| slot.status.eq_ignore_ascii_case("waiting_approval"))
    {
        StepStatus::Approval {
            form: pending_approval.is_some_and(|a| a.form.is_some()),
        }
    } else if decision.is_some_and(|d| !d.allow) {
        StepStatus::Denied
    } else if result.is_some() {
        if is_error && is_stopped_text(result_text) {
            StepStatus::Stopped
        } else if is_error {
            StepStatus::Error
        } else {
            StepStatus::Done
        }
    } else if is_running {
        StepStatus::Running
    } else if live_slot.is_some_and(|slot| slot.status.eq_ignore_ascii_case("done")) {
        StepStatus::Done
    } else {
        StepStatus::Pending
    };

    let (call_partial, call_content_clipped) =
        call_partial_and_content_clipped(room, entry_id, call_id);
    let outcome = if result.is_some()
        || matches!(step_status, StepStatus::Approval { .. } | StepStatus::Denied)
    {
        let result_details = ResultDetails {
            text: result_text,
            details,
            images: result_images,
            is_error,
            result_clipped,
            call_content_clipped,
            partial: result_partial || call_partial,
            subagents: &room.subagents,
        };
        compute_outcome(name, args, &result_details, step_status)
    } else {
        None
    };

    let duration_hint = details
        .and_then(|d| d.get("durationMs").and_then(Value::as_u64))
        .map(format_duration_ms);

    // Quick inline action button in header for special tools (`subagent`, `antigravity`, `ask_someone`)
    let header_action: Option<El> = if lower == "subagent" {
        let sub_conv_id = details
            .and_then(|d| d.get("conversationId").or_else(|| d.get("conversation_id")))
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
            })
            .or_else(|| {
                let target_name = args.get("name").and_then(Value::as_str)?;
                room.subagents
                    .iter()
                    .find(|a| a.name == target_name)
                    .map(|a| a.conversation_id)
            });
        sub_conv_id.map(|target_id| {
            row()
                .key(format!("{pane_key}-tc-{stable_id}-open-sub"))
                .items_center()
                .gap(4.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_control)
                .fill(t.brand_soft)
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    st.open_subagent(target_id);
                })
                .child(text("Open").font(k.ty.small_medium).color(t.brand))
                .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.brand))
        })
    } else if lower == "antigravity" {
        let run_id_opt = details
            .and_then(|d| d.get("id").or_else(|| d.get("runId")))
            .and_then(Value::as_str)
            .or_else(|| args.get("id").and_then(Value::as_str))
            .map(ToOwned::to_owned);
        Some(
            row()
                .key(format!("{pane_key}-tc-{stable_id}-open-agy"))
                .items_center()
                .gap(4.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_control)
                .fill(t.ok_soft)
                .hover_fill(t.ok.alpha(0.22))
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    if let Some(ref rid) = run_id_opt {
                        open_agy_run_viewer(st, conv_id, rid);
                    } else {
                        st.send_command(BackendCommand::LoadAgyRuns { conv_id });
                        st.open_overlay(Overlay::AgyRuns);
                    }
                })
                .child(text("Open run").font(k.ty.small_medium).color(t.ok))
                .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.ok)),
        )
    } else if lower == "ask_someone" {
        Some(
            row()
                .key(format!("{pane_key}-tc-{stable_id}-ask-someone"))
                .items_center()
                .gap(4.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_control)
                .fill(t.card_raised)
                .hover_fill(k.c.hover)
                .border(1.0, t.hair)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::LoadAskSomeone { conv_id });
                    st.open_overlay(Overlay::AskSomeone);
                })
                .child(text("Questions").font(k.ty.small_medium).color(t.link))
                .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link)),
        )
    } else {
        None
    };

    let toggle_press = toggle_key.clone();
    let mut header = row()
        .key(format!("{pane_key}-tc-{stable_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .cursor(Cursor::Pointer)
        .hover_fill(k.c.hover)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_tools.remove(&toggle_press) {
                state.app.expanded_tools.insert(toggle_press.clone());
            }
        })
        .child(icons::svg(icon, 13.5, icon_color))
        .child(text(display_name).font(k.ty.ui_medium).color(t.text).truncate());

    if !subject.is_empty() {
        header = header.child(
            text(subject)
                .font(k.ty.mono)
                .color(t.muted)
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    } else {
        header = header.child(el().grow(1.0));
    }

    if let Some(act_btn) = header_action {
        header = header.child(act_btn);
    }

    if let Some(dur) = duration_hint {
        header = header.child(text(dur).font(k.ty.small).color(t.faint));
    }

    header = header
        .child(render_outcome_meta(
            format!("{pane_key}-tc-{stable_id}-st"),
            step_status,
            outcome.as_ref(),
            k,
            t,
        ))
        .child(icons::svg(
            if is_open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.5,
            t.faint,
        ));

    let border_col = match step_status {
        StepStatus::Error | StepStatus::Denied => mix(t.hair, t.err, 0.5),
        StepStatus::Approval { .. } => mix(t.hair, t.warn, 0.45),
        StepStatus::Running => mix(t.hair, t.brand, 0.4),
        _ => t.hair,
    };

    let mut card = col()
        .key(format!("{pane_key}-tc-{stable_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, border_col)
        .clip_rounded(t.r_card)
        .child(header);

    if let Some(dec) = decision {
        card = card.child(render_decision_row(
            format!("{pane_key}-tc-{stable_id}-decision"),
            dec,
            k,
            t,
        ));
    }

    if let Some(extras) = artifact::render_step_extras(
        s,
        room,
        entry_id,
        call_id,
        &stable_id,
        &lower,
        args,
        details,
        pane_key,
        k,
        t,
    ) {
        card = card.child(extras);
    }

    if is_open {
        card = card.child(render_tool_body(
            s,
            room,
            entry_id,
            call_id,
            &stable_id,
            name,
            args,
            result,
            live_slot,
            pane_key,
            k,
            t,
        ));
    }

    card
}


#[allow(clippy::too_many_arguments)]
pub(crate) fn maybe_append_load_full(
    mut body: El,
    conv_id: ConversationId,
    call_entry_id: u64,
    result_entry_id: Option<u64>,
    call_clipped: bool,
    result_clipped: bool,
    stable_id: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if !call_clipped && !result_clipped {
        return body;
    }
    let target_id = if result_clipped {
        result_entry_id.unwrap_or(call_entry_id)
    } else {
        call_entry_id
    };
    body = body.child(
        row()
            .key(format!("{pane_key}-tc-{stable_id}-loadfull"))
            .w_full()
            .items_center()
            .gap(8.0)
            .child(
                el().key(format!("{pane_key}-tc-{stable_id}-loadfull-btn"))
                    .px(10.0)
                    .py(4.0)
                    .radius(t.r_control)
                    .fill(t.card_raised)
                    .hover_fill(k.c.hover)
                    .border(1.0, t.hair_strong)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::LoadFullEntry {
                            id: conv_id,
                            entry_id: target_id,
                        });
                        if call_clipped && result_clipped && result_entry_id.is_some() {
                            st.send_command(BackendCommand::LoadFullEntry {
                                id: conv_id,
                                entry_id: call_entry_id,
                            });
                        }
                    })
                    .child(text("Load everything").font(k.ty.small_medium).color(t.link)),
            ),
    );
    body
}

pub(crate) fn render_ask_answers_dl(key: String, answers: &[Value], k: &Kit, t: &PocketTokens) -> El {
    let mut dl = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair);

    for (idx, item) in answers.iter().enumerate() {
        let header = item
            .get("header")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty());
        let question = item
            .get("question")
            .or_else(|| item.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let answer = item
            .get("answer")
            .and_then(Value::as_str)
            .unwrap_or("");

        let mut dt_row = row()
            .key(format!("{key}-dt-{idx}"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(6.0)
            .flex_wrap();

        if let Some(h) = header {
            dt_row = dt_row.child(
                el().px(6.0)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .fluid()
                    .child(text(h).font(k.ty.small_medium).color(t.brand).truncate()),
            );
        }
        if !question.is_empty() {
            dt_row = dt_row.child(
                text(question)
                    .key(format!("{key}-q-{idx}"))
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .flow(),
            );
        }

        let entry_col = col()
            .key(format!("{key}-qa-{idx}"))
            .w_full()
            .min_w(0.0)
            .gap(3.0)
            .child(dt_row)
            .child(
                text(answer)
                    .font(k.ty.ui)
                    .color(t.text)
                    .wrap()
                    .wrap_anywhere()
                    .selectable(true)
                    .selection_color(k.selection()),
            );

        dl = dl.child(entry_col);
    }

    dl
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_standalone_tool_result(
    s: &DesktopState,
    room: &RoomState,
    id: u64,
    call_id: &str,
    name: &str,
    body: &str,
    is_error: bool,
    details: Option<&Value>,
    clipped: bool,
    images: u32,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let stable_id = if call_id.is_empty() {
        format!("res-{id}")
    } else {
        format!("res-{call_id}")
    };
    let toggle_key = format!("{conv_id}:{stable_id}");
    let default_open = is_error;
    let is_open = default_open ^ s.app.expanded_tools.contains(&toggle_key);

    let (icon, icon_color) = tool_icon(name, t);
    let title = if name.trim().is_empty() {
        "tool result"
    } else {
        name
    };
    let decision = room
        .decision(call_id)
        .or_else(|| decision_of(&room.decisions, call_id, name, is_error));
    let step_status = if decision.is_some_and(|d| !d.allow) {
        StepStatus::Denied
    } else if is_error && is_stopped_text(body) {
        StepStatus::Stopped
    } else if is_error {
        StepStatus::Error
    } else {
        StepStatus::Done
    };
    let result_details = ResultDetails {
        text: body,
        details,
        images,
        is_error,
        result_clipped: clipped,
        call_content_clipped: false,
        partial: false,
        subagents: &room.subagents,
    };
    let outcome = compute_outcome(name, &Value::Null, &result_details, step_status);
    let duration_hint = details
        .and_then(|d| d.get("durationMs").and_then(Value::as_u64))
        .map(format_duration_ms);

    let toggle_press = toggle_key.clone();
    let mut header = row()
        .key(format!("{pane_key}-tr-{stable_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .cursor(Cursor::Pointer)
        .hover_fill(k.c.hover)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_tools.remove(&toggle_press) {
                state.app.expanded_tools.insert(toggle_press.clone());
            }
        })
        .child(icons::svg(icon, 13.5, icon_color))
        .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
        .child(el().grow(1.0));

    if let Some(dur) = duration_hint {
        header = header.child(text(dur).font(k.ty.small).color(t.faint));
    }

    header = header
        .child(render_outcome_meta(
            format!("{pane_key}-tr-{stable_id}-st"),
            step_status,
            outcome.as_ref(),
            k,
            t,
        ))
        .child(icons::svg(
            if is_open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.5,
            t.faint,
        ));

    let mut card = col()
        .key(format!("{pane_key}-tr-{stable_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if matches!(step_status, StepStatus::Error | StepStatus::Denied) {
                t.err
            } else {
                t.hair
            },
        )
        .clip_rounded(t.r_card)
        .child(header);

    if let Some(dec) = decision {
        card = card.child(render_decision_row(
            format!("{pane_key}-tr-{stable_id}-decision"),
            dec,
            k,
            t,
        ));
    }

    if is_open && (!body.is_empty() || images > 0 || clipped) {
        let mut inner = col()
            .key(format!("{pane_key}-tr-{stable_id}-body"))
            .w_full()
            .min_w(0.0)
            .px(10.0)
            .pt(6.0)
            .pb(10.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

        if images > 0
            && let Some(imgs_el) = render_entry_images(s, conv_id, id, images, "", pane_key, k, t)
        {
            inner = inner.child(imgs_el);
        }

        if let Some(diff) = details
            .and_then(|d| d.get("diff"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            let lines: Vec<String> = diff.lines().map(ToOwned::to_owned).collect();
            inner = inner.child(render_diff_well(
                format!("{pane_key}-tr-{stable_id}-diff"),
                &lines,
                k,
                t,
            ));
        } else if !body.is_empty() {
            if body.contains('\x1b') || name.eq_ignore_ascii_case("bash") {
                inner = inner.child(render_ansi_well(
                    format!("{pane_key}-tr-{stable_id}-ansi"),
                    body,
                    k,
                    t,
                ));
            } else {
                inner = inner.child(render_mono_well(
                    format!("{pane_key}-tr-{stable_id}-out"),
                    body,
                    k,
                    t,
                ));
            }
        }

        if clipped {
            inner = inner.child(
                el().key(format!("{pane_key}-tr-{stable_id}-loadfull"))
                    .w_fit()
                    .px(10.0)
                    .py(4.0)
                    .radius(t.r_control)
                    .fill(t.card_raised)
                    .hover_fill(k.c.hover)
                    .border(1.0, t.hair_strong)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::LoadFullEntry {
                            id: conv_id,
                            entry_id: id,
                        });
                    })
                    .child(text("Load everything").font(k.ty.small_medium).color(t.link)),
            );
        }

        card = card.child(inner);
    }

    card
}


pub(crate) fn tool_icon(name: &str, t: &PocketTokens) -> (&'static rune::Icon, Color) {
    match name.to_ascii_lowercase().as_str() {
        "bash" | "shell" | "sh" | "exec" | "terminal" => (&icons::TERMINAL, t.brand),
        "read" | "view" | "cat" | "file_read" => (&icons::FILE, t.link),
        "edit" | "write" | "patch" | "str_replace" | "apply_patch" => (&icons::EDIT, t.warn),
        "grep" | "search" | "find" | "glob" | "rg" | "ripgrep" | "transcript_search" => {
            (&icons::SEARCH, t.spark)
        }
        "transcript_read" => (&icons::BOOK, t.spark),
        "subagent" | "team" | "agent-teams" | "agent" | "task" | "spawn" => (&icons::FORK, t.spark),
        "antigravity" => (&icons::SPARKLE, t.ok),
        "ask" => (&icons::HELP, t.brand),
        "ask_someone" => (&icons::CHAT, t.link),
        "code" | "codemode" | "eval" | "python" | "node" => (&icons::CPU, t.ok),
        "browser" | "web" | "fetch" | "web_search" | "open_url" => (&icons::GLOBE, t.link),
        _ => (&icons::LAYERS, t.muted),
    }
}

pub(crate) fn extract_tool_subject(name: &str, args: &Value) -> String {
    let lower = name.to_ascii_lowercase();
    let get_str = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };

    let raw = match lower.as_str() {
        "bash" | "shell" | "sh" | "exec" | "terminal" => get_str("command")
            .or_else(|| get_str("cmd"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "read" | "view" | "cat" | "file_read" => {
            get_str("path")
                .or_else(|| get_str("file_path"))
                .or_else(|| get_str("file"))
                .map(|p| match args.get("offset").and_then(Value::as_u64) {
                    Some(off) if off > 1 => format!("{p}:{off}"),
                    _ => p.to_string(),
                })
        }
        "edit" | "write" | "patch" | "str_replace" | "apply_patch" => get_str("path")
            .or_else(|| get_str("file_path"))
            .or_else(|| get_str("file"))
            .map(ToOwned::to_owned),
        "grep" | "search" | "find" | "glob" | "rg" | "ripgrep" => {
            let pat = get_str("pattern")
                .or_else(|| get_str("query"))
                .or_else(|| get_str("glob"));
            let path = get_str("path");
            match (pat, path) {
                (Some(p), Some(dir)) => Some(format!("{p} in {dir}")),
                (Some(p), None) => Some(p.to_string()),
                (None, Some(dir)) => Some(dir.to_string()),
                (None, None) => None,
            }
        }
        "transcript_search" => get_str("query").map(|q| format!("“{q}”")),
        "transcript_read" => args
            .get("entryId")
            .or_else(|| args.get("entry_id"))
            .and_then(Value::as_u64)
            .map(|id| format!("e#{id}")),
        "codemode" => get_str("code").and_then(|code| {
            code.lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with("//"))
                .map(ToOwned::to_owned)
        }),
        "browser" | "web" | "fetch" | "web_search" | "open_url" => get_str("url")
            .or_else(|| get_str("query"))
            .map(ToOwned::to_owned),
        "subagent" => get_str("message")
            .or_else(|| get_str("action"))
            .or_else(|| get_str("task"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "team" | "agent-teams" => get_str("to")
            .or_else(|| get_str("title"))
            .or_else(|| get_str("text"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "antigravity" => get_str("id")
            .or_else(|| get_str("prompt"))
            .or_else(|| get_str("message"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "ask" => args
            .get("questions")
            .and_then(Value::as_array)
            .and_then(|qs| {
                if qs.len() == 1 {
                    qs[0].get("question").and_then(Value::as_str).map(ToOwned::to_owned)
                } else {
                    let headers: Vec<&str> = qs
                        .iter()
                        .filter_map(|q| q.get("header").and_then(Value::as_str))
                        .collect();
                    (!headers.is_empty()).then(|| headers.join(" · "))
                }
            }),
        "ask_someone" => get_str("question")
            .or_else(|| get_str("title"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        _ => get_str("path")
            .or_else(|| get_str("command"))
            .or_else(|| get_str("query"))
            .or_else(|| get_str("pattern"))
            .or_else(|| get_str("url"))
            .or_else(|| {
                args.as_object().and_then(|map| {
                    map.values()
                        .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
                })
            })
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
    };

    raw.map(|s| truncate_chars(&s, 110)).unwrap_or_default()
}

pub(crate) fn format_tool_args_summary(name: &str, args: &Value) -> Option<String> {
    let obj = args.as_object()?;
    if obj.is_empty() {
        return None;
    }

    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(), "read" | "view" | "file_read") {
        let path = obj
            .get("path")
            .or_else(|| obj.get("file_path"))
            .and_then(Value::as_str)?;
        let offset = obj.get("offset").and_then(Value::as_u64);
        let limit = obj.get("limit").and_then(Value::as_u64);
        return Some(match (offset, limit) {
            (Some(o), Some(l)) => format!("{path} (lines {o}..{})", o.saturating_add(l)),
            (Some(o), None) => format!("{path} (from line {o})"),
            (None, Some(l)) => format!("{path} (limit {l} lines)"),
            (None, None) => path.to_string(),
        });
    }

    if lower == "write" {
        let path = obj
            .get("path")
            .or_else(|| obj.get("file_path"))
            .and_then(Value::as_str)?;
        let bytes = obj
            .get("content")
            .or_else(|| obj.get("text"))
            .and_then(Value::as_str)
            .map(str::len);
        return Some(match bytes {
            Some(b) => format!("{path} ({b} bytes)"),
            None => path.to_string(),
        });
    }

    let mut pairs: Vec<String> = Vec::new();
    for (k, v) in obj {
        let rendered = match v {
            Value::String(s) => truncate_chars(s.lines().next().unwrap_or(s), 80),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null => continue,
            other => truncate_chars(&other.to_string(), 80),
        };
        pairs.push(format!("{k}: {rendered}"));
        if pairs.len() >= 5 {
            break;
        }
    }

    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join(" · "))
    }
}

