mod artifact;
mod body;
mod body_agents;
mod body_files;
mod body_other;
mod body_shell;
mod outcome;
mod toolbar;

use pp_protocol::types::{ClientBlock, ClientEntry, ClientToolSlot, ConversationId};
use pp_state::{RoomState, ToolCallsPref};
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};
use serde_json::Value;

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

pub(crate) use self::artifact::{
    memory_extension_enabled, render_folded_waiting_lesson_card, request_memory_once,
};
use self::body::render_tool_body;
use self::outcome::{
    OutcomeTone, ResultDetails, StepStatus, ToolOutcome, compute_outcome, decision_of,
    format_decision_label, is_stopped_text,
};
use super::motion;
use super::user::render_entry_images;
use super::util::{format_duration_ms, truncate_chars};
use super::wells::{render_ansi_well, render_diff_well, render_mono_well, status_pill};

/// Arguments that carry a body (a file, an edit, an artifact's markup): a tool's subject never
/// shows them (`web/calls.js` `describeCall`, CH-02, CH-03).
const BODY_ARGS: [&str; 6] = [
    "content", "edits", "oldText", "newText", "old_text", "new_text",
];

pub(crate) fn friendly_tool_label(name: &str, args: &Value) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "widget" => "Widget".to_string(),
        "artifact" | "artifact_inline" => "Artifact".to_string(),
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
                .child(
                    text(format!("+{added}"))
                        .font(k.ty.small_medium)
                        .color(t.ok),
                )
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

fn outcome_description(
    duration_hint: Option<&str>,
    status: StepStatus,
    outcome: Option<&ToolOutcome>,
) -> String {
    let summary = if let Some(out) = outcome {
        if let Some((added, removed)) = out.diff_counts {
            format!("+{added} -{removed}")
        } else {
            out.text.clone()
        }
    } else {
        match status {
            StepStatus::Error => "error",
            StepStatus::Denied => "denied",
            StepStatus::Stopped => "stopped",
            StepStatus::Running => "running",
            StepStatus::Approval { .. } => "approval",
            StepStatus::Done => "done",
            StepStatus::Pending => "pending",
        }
        .to_string()
    };
    match duration_hint {
        Some(dur) if !summary.is_empty() => format!("{dur}, {summary}"),
        Some(dur) => dur.to_string(),
        None => summary,
    }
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

/// Attaches an inset keyboard focus ring inside a 1 pt bordered, `clip_rounded` card so all 4
/// sides stay fully visible (both collapsed and expanded) and follow the card's inner corner curve.
fn inset_card_focus_ring(el: El, card_radius: f32, k: &Kit) -> El {
    const CARD_BORDER: f32 = 1.0;
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, -(fr.width + CARD_BORDER))
        .focus_ring_radius((card_radius - CARD_BORDER).max(0.0))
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

    // Keep completed `ask` answers, errors, running tools, and (under `ToolCallsPref::StayOpen`)
    // tools that ran live during this visit open by default until the user folds them.
    let step_key = motion::tool_step_key(entry_id, item_idx, call_id);
    let stay_open = s.app.tool_calls == ToolCallsPref::StayOpen
        && s.transcript_motion
            .should_stay_open_call(pane_key, call_id, &step_key);
    let has_ask_answers = lower == "ask"
        && details
            .and_then(|d| d.get("answers"))
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
    let default_open = is_error || is_running || has_ask_answers || stay_open;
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
        || matches!(
            step_status,
            StepStatus::Approval { .. } | StepStatus::Denied
        ) {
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

    // Quick inline action button beside the header for special tools (`subagent`, `antigravity`,
    // `ask_someone`): kept as a sibling of the step toggle button (matching web `step-line`) so it
    // stays its own Tab stop and activating it never toggles the tool step.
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
        let sub_label = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|n| format!("Open {n}"))
            .unwrap_or_else(|| "Open subagent".to_string());
        sub_conv_id.map(|target_id| {
            let visual = row()
                .key(format!("{pane_key}-tc-{stable_id}-open-sub"))
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .gap(4.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_control)
                .fill(t.brand_soft)
                .hover_fill(t.brand.alpha(0.24))
                .help(sub_label.clone())
                .child(text("Open").font(k.ty.small_medium).color(t.brand))
                .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.brand).a11y_hidden());
            sheet_button(visual, sub_label, false, k, move |st: &mut DesktopState| {
                st.open_subagent(target_id);
            })
        })
    } else if lower == "antigravity" {
        let run_id_opt = details
            .and_then(|d| d.get("id").or_else(|| d.get("runId")))
            .and_then(Value::as_str)
            .or_else(|| args.get("id").and_then(Value::as_str))
            .map(ToOwned::to_owned);
        let visual = row()
            .key(format!("{pane_key}-tc-{stable_id}-open-agy"))
            .min_w(24.0)
            .min_h(24.0)
            .items_center()
            .gap(4.0)
            .px(8.0)
            .py(2.0)
            .radius(t.r_control)
            .fill(t.ok_soft)
            .hover_fill(t.ok.alpha(0.22))
            .child(text("Open run").font(k.ty.small_medium).color(t.ok))
            .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.ok).a11y_hidden());
        Some(sheet_button(
            visual,
            "Open run",
            false,
            k,
            move |st: &mut DesktopState| {
                if let Some(ref rid) = run_id_opt {
                    open_agy_run_viewer(st, conv_id, rid);
                } else {
                    st.send_command(BackendCommand::LoadAgyRuns { conv_id });
                    st.open_overlay(Overlay::AgyRuns);
                }
            },
        ))
    } else if lower == "ask_someone" {
        let visual = row()
            .key(format!("{pane_key}-tc-{stable_id}-ask-someone"))
            .min_w(24.0)
            .min_h(24.0)
            .items_center()
            .gap(4.0)
            .px(8.0)
            .py(2.0)
            .radius(t.r_control)
            .fill(t.card_raised)
            .hover_fill(k.c.hover)
            .border(1.0, t.hair)
            .child(text("Questions").font(k.ty.small_medium).color(t.link))
            .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link).a11y_hidden());
        Some(sheet_button(
            visual,
            "Questions",
            false,
            k,
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::LoadAskSomeone { conv_id });
                st.open_overlay(Overlay::AskSomeone);
            },
        ))
    } else {
        None
    };

    let hdr_name = if subject.is_empty() {
        display_name.clone()
    } else {
        format!("{display_name} {subject}")
    };
    let hdr_desc = outcome_description(duration_hint.as_deref(), step_status, outcome.as_ref());

    let toggle_press = toggle_key.clone();
    let mut header = row()
        .key(format!("{pane_key}-tc-{stable_id}-hdr"))
        .min_w(0.0)
        .min_h(24.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .hover_fill(k.c.hover)
        .child(icons::svg(icon, 13.5, icon_color).a11y_hidden())
        .child(
            text(display_name)
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate(),
        );

    header = if header_action.is_some() {
        header.grow(1.0).shrink()
    } else {
        header.w_full()
    };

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

    if let Some(dur) = duration_hint {
        header = header.child(text(dur).font(k.ty.small).color(t.faint).a11y_hidden());
    }

    header = header
        .child(
            render_outcome_meta(
                format!("{pane_key}-tc-{stable_id}-st"),
                step_status,
                outcome.as_ref(),
                k,
                t,
            )
            .a11y_hidden(),
        )
        .child(
            icons::svg(
                if is_open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                },
                12.5,
                t.faint,
            )
            .a11y_hidden(),
        );

    let mut header_btn = headless::Button::new(inset_card_focus_ring(
        header.cursor(Cursor::Pointer).hit(),
        t.r_card,
        k,
    ))
    .label(hdr_name)
    .expanded(is_open)
    .press_on_return(true)
    .on_press(move |state: &mut DesktopState| {
        if !state.app.expanded_tools.remove(&toggle_press) {
            state.app.expanded_tools.insert(toggle_press.clone());
        }
    });
    if !hdr_desc.is_empty() {
        header_btn = header_btn.description(hdr_desc);
    }
    let header_line = match header_action {
        Some(act_btn) => row()
            .key(format!("{pane_key}-tc-{stable_id}-line"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(6.0)
            .pr(8.0)
            .child(header_btn.build())
            .child(act_btn),
        None => header_btn.build(),
    };

    let border_col = match step_status {
        StepStatus::Error | StepStatus::Denied => mix(t.hair, t.err, 0.5),
        StepStatus::Approval { .. } => mix(t.hair, t.warn, 0.45),
        StepStatus::Running => mix(t.hair, t.brand, 0.4),
        _ => t.hair,
    };

    let animate_height = !motion::is_reduced(s);
    let mut card = col()
        .key(format!("{pane_key}-tc-{stable_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, border_col)
        .clip_rounded(t.r_card);
    if animate_height {
        card = card.growth(motion::tool_card_growth_for(s));
    }
    card = card.child(header_line);

    if let Some(dec) = decision {
        card = card.child(render_decision_row(
            format!("{pane_key}-tc-{stable_id}-decision"),
            dec,
            k,
            t,
        ));
    }

    if let Some(extras) = artifact::render_step_extras(
        s, room, entry_id, call_id, &stable_id, &lower, args, details, pane_key, k, t,
    ) {
        card = card.child(extras);
    }

    if animate_height {
        let mut body_slot = col()
            .key(format!("{pane_key}-tc-{stable_id}-body-slot"))
            .w_full()
            .min_w(0.0);
        body_slot = if is_running {
            body_slot.streaming(true)
        } else {
            body_slot.fold_glide(motion::tool_body_spring_for(s))
        };
        if is_open {
            body_slot = body_slot.child(
                render_tool_body(
                    s, room, entry_id, call_id, &stable_id, name, args, result, live_slot,
                    pane_key, k, t,
                )
                .transition(rune::Transition::none())
                .mount_whole(),
            );
        } else {
            body_slot = body_slot.h(0.0);
        }
        card = card.child(body_slot);
    } else if is_open {
        card = card.child(
            render_tool_body(
                s, room, entry_id, call_id, &stable_id, name, args, result, live_slot, pane_key,
                k, t,
            )
            .transition(rune::Transition::none())
            .mount_whole(),
        );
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
                    .child(
                        text("Load everything")
                            .font(k.ty.small_medium)
                            .color(t.link),
                    ),
            ),
    );
    body
}

pub(crate) fn render_ask_answers_dl(
    key: String,
    answers: &[Value],
    k: &Kit,
    t: &PocketTokens,
) -> El {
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
        let answer = item.get("answer").and_then(Value::as_str).unwrap_or("");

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

    let hdr_desc = outcome_description(duration_hint.as_deref(), step_status, outcome.as_ref());
    let toggle_press = toggle_key.clone();
    let mut header = row()
        .key(format!("{pane_key}-tr-{stable_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .min_h(24.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .hover_fill(k.c.hover)
        .child(icons::svg(icon, 13.5, icon_color).a11y_hidden())
        .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
        .child(el().grow(1.0));

    if let Some(dur) = duration_hint {
        header = header.child(text(dur).font(k.ty.small).color(t.faint).a11y_hidden());
    }

    header = header
        .child(
            render_outcome_meta(
                format!("{pane_key}-tr-{stable_id}-st"),
                step_status,
                outcome.as_ref(),
                k,
                t,
            )
            .a11y_hidden(),
        )
        .child(
            icons::svg(
                if is_open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                },
                12.5,
                t.faint,
            )
            .a11y_hidden(),
        );

    let mut header_btn = headless::Button::new(inset_card_focus_ring(
        header.cursor(Cursor::Pointer).hit(),
        t.r_card,
        k,
    ))
    .label(title)
    .expanded(is_open)
    .press_on_return(true)
    .on_press(move |state: &mut DesktopState| {
        if !state.app.expanded_tools.remove(&toggle_press) {
            state.app.expanded_tools.insert(toggle_press.clone());
        }
    });
    if !hdr_desc.is_empty() {
        header_btn = header_btn.description(hdr_desc);
    }

    let animate_height = !motion::is_reduced(s);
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
        .clip_rounded(t.r_card);
    if animate_height {
        card = card.growth(motion::tool_card_growth_for(s));
    }
    card = card.child(header_btn.build());

    if let Some(dec) = decision {
        card = card.child(render_decision_row(
            format!("{pane_key}-tr-{stable_id}-decision"),
            dec,
            k,
            t,
        ));
    }

    let has_body = !body.is_empty() || images > 0 || clipped;
    if is_open && has_body {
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
                    .child(
                        text("Load everything")
                            .font(k.ty.small_medium)
                            .color(t.link),
                    ),
            );
        }

        let inner = inner.transition(rune::Transition::none()).mount_whole();
        if animate_height {
            card = card.child(
                col()
                    .key(format!("{pane_key}-tr-{stable_id}-body-slot"))
                    .w_full()
                    .min_w(0.0)
                    .fold_glide(motion::tool_body_spring_for(s))
                    .child(inner),
            );
        } else {
            card = card.child(inner);
        }
    } else if animate_height && has_body {
        card = card.child(
            col()
                .key(format!("{pane_key}-tr-{stable_id}-body-slot"))
                .w_full()
                .min_w(0.0)
                .h(0.0)
                .fold_glide(motion::tool_body_spring_for(s)),
        );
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
        "read" | "view" | "cat" | "file_read" => get_str("path")
            .or_else(|| get_str("file_path"))
            .or_else(|| get_str("file"))
            .map(|p| match args.get("offset").and_then(Value::as_u64) {
                Some(off) if off > 1 => format!("{p}:{off}"),
                _ => p.to_string(),
            }),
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
                    qs[0]
                        .get("question")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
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
        "widget" => get_str("name")
            .or_else(|| get_str("thing"))
            .or_else(|| get_str("action"))
            .map(str::to_owned),
        "artifact" | "artifact_inline" => get_str("title")
            .or_else(|| get_str("id"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        _ => get_str("path")
            .or_else(|| get_str("command"))
            .or_else(|| get_str("query"))
            .or_else(|| get_str("pattern"))
            .or_else(|| get_str("url"))
            .or_else(|| {
                args.as_object().and_then(|map| {
                    map.iter()
                        .filter(|(key, _)| !BODY_ARGS.contains(&key.as_str()))
                        .find_map(|(_, v)| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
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

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientBlock, ClientEntry, ConversationHeader, SessionListItem};
    use pp_state::{InspectorTab, RoomState};
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;

    const START_MS: u64 = 1_700_000_000_000;
    const TAB_BOUND: usize = 400;

    fn close_color(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline { width, color, .. }
                    if *width > 0.0 && close_color(*color, ring_color)
            )
        })
    }

    fn step(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.05;
            rt.frame(*clock);
        }
    }

    fn send_key(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        rt.key(KeyEvent { key, mods });
        step(rt, clock);
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> Option<usize> {
        for count in 1..=TAB_BOUND {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target) {
                eprintln!("swfix1 sm05 tab_to({target:?}): {count} tabs");
                return Some(count);
            }
        }
        eprintln!(
            "swfix1 sm05 tab_to({target:?}): NOT reached within {TAB_BOUND} tabs (last={:?})",
            rt.presented_focus_key()
        );
        None
    }

    fn element_by_key(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("SM-05: expected element `{key}`"))
    }

    #[inline(never)]
    fn build_tools_runtime() -> (Runtime<DesktopState>, Color) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::None;
        st.app.sidebar_folded = true;
        st.app.fold_activity = false;
        st.app.user.role = "owner".into();

        let entries = vec![
            ClientEntry::User {
                id: 1,
                text: "Run tests and spawn worker".into(),
                from: Some("Owner".into()),
                at: Some(START_MS),
                images: 0,
                files: None,
                presentation: None,
            },
            ClientEntry::Assistant {
                id: 2,
                blocks: vec![
                    ClientBlock::ToolCall {
                        id: "call_bash_1".into(),
                        name: "bash".into(),
                        args: json!({ "command": "npm test" }),
                        clipped: None,
                        partial: None,
                    },
                    ClientBlock::ToolCall {
                        id: "call_sub_1".into(),
                        name: "subagent".into(),
                        args: json!({ "name": "worker-a", "task": "audit headers" }),
                        clipped: None,
                        partial: None,
                    },
                ],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("faux-1".into()),
                provider: Some("faux".into()),
                at: Some(START_MS + 1_000),
                partial: None,
            },
            ClientEntry::ToolResult {
                id: 3,
                call_id: "call_bash_1".into(),
                name: "bash".into(),
                text: "PASS 2 tests".into(),
                is_error: false,
                at: Some(START_MS + 2_000),
                details: Some(json!({ "durationMs": 120 })),
                clipped: None,
                images: None,
                partial: None,
            },
            ClientEntry::ToolResult {
                id: 4,
                call_id: "call_sub_1".into(),
                name: "subagent".into(),
                text: "Finished audit".into(),
                is_error: false,
                at: Some(START_MS + 3_000),
                details: Some(json!({ "conversationId": 202 })),
                clipped: None,
                images: None,
                partial: None,
            },
            ClientEntry::ToolResult {
                id: 5,
                call_id: "orphan_read_1".into(),
                name: "read".into(),
                text: "line 1\nline 2".into(),
                is_error: false,
                at: Some(START_MS + 4_000),
                details: None,
                clipped: None,
                images: None,
                partial: None,
            },
        ];

        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "Tool steps a11y test".into(),
                cwd: "/work/shop-web".into(),
                in_repository: Some(true),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        for entry in entries {
            let id = entry.id();
            room.order.push(id);
            room.entries.insert(id, entry);
        }

        let sub_room = RoomState {
            header: ConversationHeader {
                id: 202,
                kind: "subagent".into(),
                title: "worker-a".into(),
                cwd: "/work/shop-web".into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };

        st.app.sessions = vec![
            SessionListItem {
                id: 101,
                title: Some("Tool steps a11y test".into()),
                cwd: "/work/shop-web".into(),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 202,
                title: Some("worker-a".into()),
                cwd: "/work/shop-web".into(),
                ..SessionListItem::default()
            },
        ];
        st.app.rooms.clear();
        st.app.rooms.insert(101, room);
        st.app.rooms.insert(202, sub_room);
        st.app.active_session = Some(101);
        st.app.expanded_tools.clear();

        let ring = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for i in 0..4 {
            rt.frame(i as f64 * 0.1);
        }
        (rt, ring)
    }

    #[inline(never)]
    fn check_sm05_tool_headers_and_action() {
        let (mut rt, ring) = build_tools_runtime();
        let mut clock = 1.0;

        let bash_hdr_key = "primary-tc-2-0-call_bash_1-hdr";
        let sub_hdr_key = "primary-tc-2-1-call_sub_1-hdr";
        let sub_open_key = "primary-tc-2-1-call_sub_1-open-sub";
        let tr_hdr_key = "primary-tr-res-orphan_read_1-hdr";

        assert_no_horizontal_overflow(&rt, "primary-tc-2-0-call_bash_1", "swfix1 sm05 bash");
        assert_no_horizontal_overflow(&rt, "primary-tc-2-1-call_sub_1", "swfix1 sm05 subagent");
        assert_no_horizontal_overflow(&rt, "primary-tr-res-orphan_read_1", "swfix1 sm05 tr");

        let bash_hdr = element_by_key(&rt, bash_hdr_key);
        assert_eq!(
            bash_hdr.role, "button",
            "SM-05: tc header must have role button"
        );
        assert!(bash_hdr.focusable, "SM-05: tc header must be a Tab stop");
        assert_eq!(
            bash_hdr.expanded,
            Some(false),
            "SM-05: closed tc header expanded=false"
        );
        assert_eq!(
            bash_hdr.accessible_name.or(bash_hdr.label).as_deref(),
            Some("bash npm test"),
            "SM-05: tc header accessible name must be tool name then subject"
        );
        assert!(
            bash_hdr.rect[2] >= 23.9 && bash_hdr.rect[3] >= 23.9,
            "SM-05: tc header hit area {:?} must be >= 24x24 pt",
            bash_hdr.rect
        );

        let tr_hdr = element_by_key(&rt, tr_hdr_key);
        assert_eq!(
            tr_hdr.role, "button",
            "SM-05: tr header must have role button"
        );
        assert!(tr_hdr.focusable, "SM-05: tr header must be a Tab stop");
        assert_eq!(
            tr_hdr.expanded,
            Some(false),
            "SM-05: closed tr header expanded=false"
        );
        assert_eq!(
            tr_hdr.accessible_name.or(tr_hdr.label).as_deref(),
            Some("read"),
            "SM-05: tr header accessible name must be tool name"
        );

        let tool_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("primary-tc-") || k.starts_with("primary-tr-"))
            })
            .collect();
        assert!(
            tool_issues.is_empty(),
            "SM-05: tool step headers and actions must have 0 a11y issues: {tool_issues:?}"
        );

        // Tab to bash header, press Return to expand and collapse.
        assert!(
            tab_to(&mut rt, bash_hdr_key, &mut clock).is_some(),
            "SM-05: Tab must reach `{bash_hdr_key}`"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring),
            "SM-05: focused tool header must paint kit focus ring"
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(
            element_by_key(&rt, bash_hdr_key).expanded,
            Some(true),
            "SM-05: Return must expand tool step and flip expanded=true"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-tc-2-0-call_bash_1-cmd")),
            "SM-05: expanding bash step must mount its body"
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(
            element_by_key(&rt, bash_hdr_key).expanded,
            Some(false),
            "SM-05: second Return must close tool step and flip expanded=false"
        );

        // Standalone tool result header also toggles with Tab + Return.
        assert!(
            tab_to(&mut rt, tr_hdr_key, &mut clock).is_some(),
            "SM-05: Tab must reach `{tr_hdr_key}`"
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(
            element_by_key(&rt, tr_hdr_key).expanded,
            Some(true),
            "SM-05: Return must expand standalone tool result"
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(
            element_by_key(&rt, tr_hdr_key).expanded,
            Some(false),
            "SM-05: Return must collapse standalone tool result"
        );

        // Header action button (`Open` subagent) is its own Tab stop and must NOT toggle the step.
        assert!(
            tab_to(&mut rt, sub_hdr_key, &mut clock).is_some(),
            "SM-05: Tab must reach `{sub_hdr_key}`"
        );
        assert_eq!(element_by_key(&rt, sub_hdr_key).expanded, Some(false));
        assert!(
            tab_to(&mut rt, sub_open_key, &mut clock).is_some(),
            "SM-05: Tab must reach header_action `{sub_open_key}` as its own Tab stop"
        );
        let sub_open = element_by_key(&rt, sub_open_key);
        assert_eq!(
            sub_open.role, "button",
            "SM-05: header_action must be a button"
        );
        assert!(
            sub_open.rect[2] >= 23.9 && sub_open.rect[3] >= 23.9,
            "SM-05: header_action hit area {:?} must be >= 24x24 pt",
            sub_open.rect
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(202),
            "SM-05: Return on header_action must open the subagent"
        );
        assert!(
            !rt.state.app.expanded_tools.contains("101:call_sub_1"),
            "SM-05: activating header_action must not toggle the tool step"
        );
    }

    #[test]
    fn swfix1_sm05_tool_step_header_is_button_with_expanded() {
        check_sm05_tool_headers_and_action();
    }

    fn assert_rect_eq(a: [f32; 4], b: [f32; 4], ctx: &str) {
        let eps = 0.01;
        assert!(
            (a[0] - b[0]).abs() <= eps
                && (a[1] - b[1]).abs() <= eps
                && (a[2] - b[2]).abs() <= eps
                && (a[3] - b[3]).abs() <= eps,
            "SN-01 ({ctx}): rect changed from {a:?} to {b:?}"
        );
    }

    fn text_baselines_in_rect(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        bounds: [f32; 4],
    ) -> Vec<(String, [f32; 2])> {
        let snap = rt.frame_snapshot(clock);
        let (x0, y0, x1, y1) = (
            bounds[0] - 0.5,
            bounds[1] - 0.5,
            bounds[0] + bounds[2] + 0.5,
            bounds[1] + bounds[3] + 0.5,
        );
        snap.snapshot
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCommand::Text(run)
                    if run.baseline_origin[0] >= x0
                        && run.baseline_origin[0] <= x1
                        && run.baseline_origin[1] >= y0
                        && run.baseline_origin[1] <= y1 =>
                {
                    Some((run.display.to_string(), run.baseline_origin))
                }
                _ => None,
            })
            .collect()
    }

    fn has_focus_ring_for_key(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        target_key: &str,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        let all = rt.elements();
        let Some(target_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(target_key))
        else {
            return false;
        };
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    element_index: Some(ei),
                    width,
                    color,
                    ..
                } if *ei == target_idx && *width > 0.0 && close_color(*color, ring_color)
            )
        })
    }

    fn assert_focus_ring_inside_card_clip(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
        card_key: &str,
        target_key: &str,
        check_card_radius: bool,
        ctx: &str,
    ) {
        let snap = rt.frame_snapshot(clock);
        let all = rt.elements();
        let target_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(target_key))
            .unwrap_or_else(|| panic!("SN-01 ({ctx}): missing target element `{target_key}`"));
        let card_el = all
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(card_key))
            .unwrap_or_else(|| panic!("SN-01 ({ctx}): missing card element `{card_key}`"));
        let cr = card_el.rect;
        let card_edges = [cr[0], cr[1], cr[0] + cr[2], cr[1] + cr[3]];

        let mut scope_stack: Vec<Option<rune::RoundedBox>> = Vec::new();
        let mut found = false;

        for cmd in &snap.snapshot.commands {
            match cmd {
                PaintCommand::PushClip(rb) => scope_stack.push(Some(*rb)),
                PaintCommand::PushTransform(_) | PaintCommand::PushOpacityGroup(_) => {
                    scope_stack.push(None);
                }
                PaintCommand::Pop => {
                    scope_stack.pop();
                }
                PaintCommand::Outline {
                    element_index: Some(ei),
                    shape,
                    width,
                    offset,
                    color,
                    ..
                } if *ei == target_idx && *width > 0.0 && close_color(*color, ring_color) => {
                    found = true;

                    let mut eff = [
                        0.0f32,
                        0.0f32,
                        snap.snapshot.viewport[0],
                        snap.snapshot.viewport[1],
                    ];
                    let mut card_clip: Option<rune::RoundedBox> = None;
                    for rb in scope_stack.iter().flatten() {
                        let r = rb.rect;
                        eff[0] = eff[0].max(r[0]);
                        eff[1] = eff[1].max(r[1]);
                        eff[2] = eff[2].min(r[0] + r[2]);
                        eff[3] = eff[3].min(r[1] + r[3]);
                        if (r[0] - cr[0]).abs() <= 1.5
                            && (r[1] - cr[1]).abs() <= 1.5
                            && (r[2] - cr[2]).abs() <= 2.5
                            && (r[3] - cr[3]).abs() <= 2.5
                        {
                            card_clip = Some(*rb);
                        }
                    }

                    let card_clip = card_clip.unwrap_or_else(|| {
                        panic!(
                            "SN-01 ({ctx}): card `{card_key}` must keep its rounded clip \
                             around `{target_key}` (card rect={cr:?})"
                        )
                    });
                    assert!(
                        card_clip.radii.iter().all(|&r| r > 0.0),
                        "SN-01 ({ctx}): card `{card_key}` clip must keep rounded corners, got {:?}",
                        card_clip.radii
                    );

                    // Rune paints `Outline` as an inward-stroked border of `width` whose outer box
                    // expands `shape.rect` by `g = offset + width` on all 4 sides.
                    let g = *offset + *width;
                    let ring_l = shape.rect[0] - g;
                    let ring_t = shape.rect[1] - g;
                    let ring_r = shape.rect[0] + shape.rect[2] + g;
                    let ring_b = shape.rect[1] + shape.rect[3] + g;

                    let vis_left = ((ring_l + *width).min(eff[2]) - ring_l.max(eff[0])).max(0.0);
                    let vis_right = (ring_r.min(eff[2]) - (ring_r - *width).max(eff[0])).max(0.0);
                    let vis_top = ((ring_t + *width).min(eff[3]) - ring_t.max(eff[1])).max(0.0);
                    let vis_bottom = (ring_b.min(eff[3]) - (ring_b - *width).max(eff[1])).max(0.0);

                    let eps = 0.05;
                    assert!(
                        ring_l >= eff[0] - eps
                            && ring_t >= eff[1] - eps
                            && ring_r <= eff[2] + eps
                            && ring_b <= eff[3] + eps,
                        "SN-01 ({ctx}): focus ring [{ring_l:.2}, {ring_t:.2}, {ring_r:.2}, {ring_b:.2}] \
                         (width={width:.2}, offset={offset:.2}) extends outside active clip \
                         [{:.2}, {:.2}, {:.2}, {:.2}] (visible stroke L={vis_left:.2} T={vis_top:.2} \
                         R={vis_right:.2} B={vis_bottom:.2})",
                        eff[0],
                        eff[1],
                        eff[2],
                        eff[3]
                    );
                    assert!(
                        vis_left >= *width - eps
                            && vis_right >= *width - eps
                            && vis_top >= *width - eps
                            && vis_bottom >= *width - eps,
                        "SN-01 ({ctx}): focus ring must have full {width:.2} pt visible on all 4 sides \
                         (L={vis_left:.2}, T={vis_top:.2}, R={vis_right:.2}, B={vis_bottom:.2})"
                    );
                    assert!(
                        ring_l >= card_edges[0] - eps
                            && ring_t >= card_edges[1] - eps
                            && ring_r <= card_edges[2] + eps
                            && ring_b <= card_edges[3] + eps,
                        "SN-01 ({ctx}): focus ring [{ring_l:.2}, {ring_t:.2}, {ring_r:.2}, {ring_b:.2}] \
                         must lie inside card rect {card_edges:?}"
                    );
                    if check_card_radius {
                        for corner in 0..4 {
                            assert!(
                                (shape.radii[corner] - card_clip.radii[corner]).abs() <= eps,
                                "SN-01 ({ctx}): focus ring corner {corner} radius {:.2} must match \
                                 card clip radius {:.2}",
                                shape.radii[corner],
                                card_clip.radii[corner]
                            );
                        }
                    }
                }
                _ => {}
            }
        }

        assert!(
            found,
            "SN-01 ({ctx}): expected focus ring PaintCommand::Outline on `{target_key}`"
        );
    }

    #[inline(never)]
    fn check_sn01_tool_header_focus_ring_inside_card() {
        let (mut rt, ring) = build_tools_runtime();
        let mut clock = 1.0;

        let bash_card = "primary-tc-2-0-call_bash_1";
        let bash_hdr = "primary-tc-2-0-call_bash_1-hdr";
        let sub_card = "primary-tc-2-1-call_sub_1";
        let sub_hdr = "primary-tc-2-1-call_sub_1-hdr";
        let sub_open = "primary-tc-2-1-call_sub_1-open-sub";
        let tr_card = "primary-tr-res-orphan_read_1";
        let tr_hdr = "primary-tr-res-orphan_read_1-hdr";

        // Collapsed tool step header (`-tc-*-hdr`).
        assert!(
            tab_to(&mut rt, bash_hdr, &mut clock).is_some(),
            "SN-01: Tab must reach `{bash_hdr}`"
        );
        assert_eq!(element_by_key(&rt, bash_hdr).expanded, Some(false));
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            bash_card,
            bash_hdr,
            true,
            "bash tc collapsed",
        );

        // Expanded tool step header (`-tc-*-hdr`) via Return.
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(element_by_key(&rt, bash_hdr).expanded, Some(true));
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            bash_card,
            bash_hdr,
            true,
            "bash tc expanded",
        );

        // Space also toggles back to collapsed and keeps the focus ring inside the card clip.
        send_key(&mut rt, Key::Text(" ".into()), Mods::NONE, &mut clock);
        assert_eq!(element_by_key(&rt, bash_hdr).expanded, Some(false));
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            bash_card,
            bash_hdr,
            true,
            "bash tc re-collapsed via Space",
        );

        // Tool step header with inline sibling action button (`subagent` + `Open`).
        assert!(
            tab_to(&mut rt, sub_hdr, &mut clock).is_some(),
            "SN-01: Tab must reach `{sub_hdr}`"
        );
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            sub_card,
            sub_hdr,
            true,
            "subagent tc collapsed",
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(element_by_key(&rt, sub_hdr).expanded, Some(true));
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            sub_card,
            sub_hdr,
            true,
            "subagent tc expanded",
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(element_by_key(&rt, sub_hdr).expanded, Some(false));

        // Sibling inline action button (`Open`) stays its own Tab stop with visible ring inside clip.
        assert!(
            tab_to(&mut rt, sub_open, &mut clock).is_some(),
            "SN-01: Tab must reach `{sub_open}`"
        );
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            sub_card,
            sub_open,
            false,
            "subagent inner Open button",
        );

        // Standalone tool result header (`-tr-*-hdr`), collapsed and expanded.
        assert!(
            tab_to(&mut rt, tr_hdr, &mut clock).is_some(),
            "SN-01: Tab must reach `{tr_hdr}`"
        );
        assert_eq!(element_by_key(&rt, tr_hdr).expanded, Some(false));
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            tr_card,
            tr_hdr,
            true,
            "standalone tr collapsed",
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(element_by_key(&rt, tr_hdr).expanded, Some(true));
        assert_focus_ring_inside_card_clip(
            &mut rt,
            clock,
            ring,
            tr_card,
            tr_hdr,
            true,
            "standalone tr expanded",
        );
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(element_by_key(&rt, tr_hdr).expanded, Some(false));

        // Pointer press toggles without painting a keyboard focus ring.
        let r = element_by_key(&rt, bash_hdr).rect;
        let (px, py) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(px, py);
        step(&mut rt, &mut clock);
        rt.pointer_down(px, py);
        rt.pointer_up(px, py);
        step(&mut rt, &mut clock);
        assert_eq!(
            element_by_key(&rt, bash_hdr).expanded,
            Some(true),
            "SN-01: pointer click must still toggle the tool step"
        );
        assert!(
            !has_focus_ring_for_key(&mut rt, clock, bash_hdr, ring),
            "SN-01: pointer press on tool step header must not show a keyboard focus ring"
        );
    }

    #[inline(never)]
    fn check_sn01_focus_does_not_move_layout() {
        let (mut rt, _ring) = build_tools_runtime();
        let mut clock = 1.0;

        let bash_card = "primary-tc-2-0-call_bash_1";
        let bash_hdr = "primary-tc-2-0-call_bash_1-hdr";
        let sub_hdr = "primary-tc-2-1-call_sub_1-hdr";
        let tr_card = "primary-tr-res-orphan_read_1";
        let tr_hdr = "primary-tr-res-orphan_read_1-hdr";

        // Unfocused collapsed geometry.
        let bash_card_unfocused = element_by_key(&rt, bash_card).rect;
        let bash_hdr_unfocused = element_by_key(&rt, bash_hdr).rect;
        let bash_text_unfocused = text_baselines_in_rect(&mut rt, clock, bash_hdr_unfocused);
        assert!(
            !bash_text_unfocused.is_empty(),
            "SN-01: expected text runs inside `{bash_hdr}`"
        );
        let tr_card_unfocused = element_by_key(&rt, tr_card).rect;
        let tr_hdr_unfocused = element_by_key(&rt, tr_hdr).rect;

        // Focus bash header (collapsed): card, header, and header text must not move.
        assert!(tab_to(&mut rt, bash_hdr, &mut clock).is_some());
        let bash_card_focused = element_by_key(&rt, bash_card).rect;
        let bash_hdr_focused = element_by_key(&rt, bash_hdr).rect;
        let bash_text_focused = text_baselines_in_rect(&mut rt, clock, bash_hdr_focused);
        assert_rect_eq(
            bash_card_unfocused,
            bash_card_focused,
            "bash card collapsed",
        );
        assert_rect_eq(bash_hdr_unfocused, bash_hdr_focused, "bash hdr collapsed");
        assert_eq!(
            bash_text_unfocused.len(),
            bash_text_focused.len(),
            "SN-01: header text run count changed on focus"
        );
        for (a, b) in bash_text_unfocused.iter().zip(bash_text_focused.iter()) {
            assert_eq!(a.0, b.0, "SN-01: header text run display changed on focus");
            assert!(
                (a.1[0] - b.1[0]).abs() <= 0.01 && (a.1[1] - b.1[1]).abs() <= 0.01,
                "SN-01: header text `{}` baseline moved from {:?} to {:?}",
                a.0,
                a.1,
                b.1
            );
        }

        // Expand bash header while focused, then move focus away: expanded rects must match.
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(element_by_key(&rt, bash_hdr).expanded, Some(true));
        let bash_card_exp_focused = element_by_key(&rt, bash_card).rect;
        let bash_hdr_exp_focused = element_by_key(&rt, bash_hdr).rect;
        assert!(tab_to(&mut rt, sub_hdr, &mut clock).is_some());
        let bash_card_exp_unfocused = element_by_key(&rt, bash_card).rect;
        let bash_hdr_exp_unfocused = element_by_key(&rt, bash_hdr).rect;
        assert_rect_eq(
            bash_card_exp_focused,
            bash_card_exp_unfocused,
            "bash card expanded",
        );
        assert_rect_eq(
            bash_hdr_exp_focused,
            bash_hdr_exp_unfocused,
            "bash hdr expanded",
        );

        // Collapse bash back so standalone tool result sits at its original y, then focus tr_hdr.
        let r = element_by_key(&rt, bash_hdr).rect;
        let (px, py) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(px, py);
        step(&mut rt, &mut clock);
        rt.pointer_down(px, py);
        rt.pointer_up(px, py);
        step(&mut rt, &mut clock);
        assert_eq!(element_by_key(&rt, bash_hdr).expanded, Some(false));

        assert!(tab_to(&mut rt, tr_hdr, &mut clock).is_some());
        let tr_card_focused = element_by_key(&rt, tr_card).rect;
        let tr_hdr_focused = element_by_key(&rt, tr_hdr).rect;
        assert_rect_eq(tr_card_unfocused, tr_card_focused, "tr card collapsed");
        assert_rect_eq(tr_hdr_unfocused, tr_hdr_focused, "tr hdr collapsed");
    }

    #[test]
    fn swfix3_sn01_tool_header_focus_ring_is_inside_the_card() {
        check_sn01_tool_header_focus_ring_inside_card();
    }

    #[test]
    fn swfix3_sn01_focus_does_not_move_the_layout() {
        check_sn01_focus_does_not_move_layout();
    }

    fn ch03_call(id: &str, name: &str, args: serde_json::Value) -> ClientBlock {
        ClientBlock::ToolCall {
            id: id.into(),
            name: name.into(),
            args,
            clipped: None,
            partial: None,
        }
    }

    fn ch03_svg_args() -> serde_json::Value {
        json!({
            "id": "flow",
            "title": "Server to Desktop Flow",
            "content": "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>"
        })
    }

    /// The texts of the transcript: three tool cards (artifact, write, bash) in an entry, and one
    /// `artifact` call that still streams (the live row).
    #[inline(never)]
    fn ch03_transcript_texts() -> Vec<String> {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::None;
        st.app.fold_activity = false;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.live.tools.clear();
        room.live.busy = true;
        room.order = vec![9400];
        room.entries.insert(
            9400,
            ClientEntry::Assistant {
                id: 9400,
                blocks: vec![
                    ch03_call("ch03-art", "artifact", ch03_svg_args()),
                    ch03_call(
                        "ch03-write",
                        "write",
                        json!({ "path": "src/ch03.rs", "content": "<svg>body</svg>" }),
                    ),
                    ch03_call("ch03-bash", "bash", json!({ "command": "cargo test ch03" })),
                ],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: None,
                provider: None,
                at: Some(START_MS),
                partial: None,
            },
        );
        room.live_blocks = vec![ch03_call("ch03-live", "artifact_inline", ch03_svg_args())];
        room.entries_rev = room.entries_rev.wrapping_add(1);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        for i in 0..4 {
            rt.frame(f64::from(i) * 0.05);
        }
        let all = rt.elements();
        let live_row = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.ends_with("-live-tc-0")))
            .expect("the live row of the streaming artifact call");
        let live_texts: Vec<String> = all
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(live_row))
            .filter_map(|e| e.text.clone())
            .collect();
        eprintln!("ch03 live row: {live_texts:?}");
        assert!(
            live_texts.iter().any(|t| t == "Server to Desktop Flow")
                && live_texts.iter().any(|t| t == "Artifact"),
            "live row: {live_texts:?}"
        );
        all.into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    /// CH-03: an `artifact` call shows "Artifact" and its title on its tool card and on its live
    /// row, never its markup; other tools keep their subject (`web/calls.js` `describeCall`).
    #[test]
    fn ch03_artifact_call_subject_is_its_title_in_the_transcript() {
        let texts = ch03_transcript_texts();
        let has = |needle: &str| texts.iter().filter(|t| t.contains(needle)).count();
        assert_eq!(has("<svg"), 0, "raw markup in the transcript: {texts:?}");
        assert!(
            has("Server to Desktop Flow") >= 2,
            "the tool card and the live row show the title: {texts:?}"
        );
        assert!(has("Artifact") >= 2, "the label: {texts:?}");
        assert!(
            has("src/ch03.rs") >= 1,
            "a write call keeps its path: {texts:?}"
        );
        assert!(
            has("cargo test ch03") >= 1,
            "a bash call keeps its command: {texts:?}"
        );
    }

    /// CH-03: the helpers that both call sites use.
    #[test]
    fn ch03_tool_subject_never_reads_a_body_argument() {
        use super::{extract_tool_subject, friendly_tool_label};
        let svg = ch03_svg_args();
        assert_eq!(friendly_tool_label("artifact", &svg), "Artifact");
        assert_eq!(
            extract_tool_subject("artifact", &svg),
            "Server to Desktop Flow"
        );
        assert_eq!(
            extract_tool_subject(
                "artifact_inline",
                &json!({ "id": "chart", "content": "<html>" })
            ),
            "chart"
        );
        for key in [
            "content", "edits", "oldText", "newText", "old_text", "new_text",
        ] {
            let args = json!({ key: "<svg/>", "zz_name": "plan" });
            assert_eq!(extract_tool_subject("mystery", &args), "plan", "{key}");
        }
        assert_eq!(
            extract_tool_subject("write", &json!({ "path": "a.rs", "content": "x" })),
            "a.rs"
        );
        assert_eq!(
            extract_tool_subject("bash", &json!({ "command": "ls -la" })),
            "ls -la"
        );
    }
}
