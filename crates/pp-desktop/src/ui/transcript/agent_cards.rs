
use pp_state::RoomState;
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::markdown::reply_md;

use super::util::{AGENT_CARD_PREVIEW_LINES, format_clock_hm, truncate_chars};
use super::tools::open_agy_run_viewer;

// ---------------------------------------------------------------------------
// Agent / Task / Background / Schedule / Goal / Linked Event Cards
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum AgentTone {
    Ok,
    Err,
    Warn,
    Agent,
    Outside,
}

impl AgentTone {
    fn color(self, t: &PocketTokens) -> Color {
        match self {
            Self::Ok => t.ok,
            Self::Err => t.err,
            Self::Warn => t.warn,
            Self::Agent => t.link,
            Self::Outside => t.spark,
        }
    }
}

enum AgentBodyKind {
    Code,
    Markdown,
    Plain,
    Quiet,
}

pub(crate) struct ParsedAgentCard {
    icon: &'static rune::Icon,
    tone: AgentTone,
    state_badge: String,
    source: String,
    title: String,
    command: Option<String>,
    body: Option<(AgentBodyKind, String)>,
    outcome: Option<String>,
    meta: Vec<String>,
    agy_run: Option<String>,
    subagent_name: Option<String>,
}

pub(crate) fn parse_agent_cards(body: &str, from: Option<&str>) -> Option<Vec<ParsedAgentCard>> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Only treat un-authored / non-person messages as background/subagent/goal cards,
    // except `[scheduled] ` which can carry an author.
    let authored = from.is_some_and(|f| !f.trim().is_empty());

    if !authored {
        if trimmed.starts_with("[background] Task ")
            || trimmed.starts_with("[Background task")
            || trimmed.starts_with("TASK ENDED")
        {
            let cards = parse_background_cards(trimmed);
            if !cards.is_empty() {
                return Some(cards);
            }
            // Fallback for custom/demo `[Background task` or `TASK ENDED` messages
            let (first_line, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
            return Some(vec![ParsedAgentCard {
                icon: &icons::TERMINAL,
                tone: AgentTone::Ok,
                state_badge: "TASK ENDED".to_string(),
                source: "Background task".to_string(),
                title: first_line
                    .trim_start_matches("[Background task]")
                    .trim_start_matches("TASK ENDED")
                    .trim_start_matches(['·', ':', ' ', ']'])
                    .trim()
                    .to_string(),
                command: None,
                body: (!rest.trim().is_empty())
                    .then(|| (AgentBodyKind::Code, rest.trim().to_string())),
                outcome: None,
                meta: Vec::new(),
                agy_run: None,
                subagent_name: None,
            }]);
        }
        if trimmed.starts_with("[subagent ") {
            let cards = parse_subagent_report_cards(trimmed);
            if !cards.is_empty() {
                return Some(cards);
            }
        }
        if trimmed.starts_with("[goal] `")
            && let Some(card) = parse_goal_card(trimmed)
        {
            return Some(vec![card]);
        }
        if trimmed.starts_with("[via ")
            && let Some(card) = parse_via_card(trimmed)
        {
            return Some(vec![card]);
        }
    }

    if let Some(rest) = trimmed.strip_prefix("[scheduled] ") {
        if !authored
            && rest.starts_with("[via ")
            && let Some(mut card) = parse_via_card(rest)
        {
            card.meta.push("Scheduled".to_string());
            return Some(vec![card]);
        }
        let who = from
            .filter(|f| !f.trim().is_empty())
            .unwrap_or("Pi")
            .to_string();
        return Some(vec![ParsedAgentCard {
            icon: &icons::CLOCK,
            tone: AgentTone::Agent,
            state_badge: "SCHEDULED".to_string(),
            source: "Set up earlier".to_string(),
            title: who,
            command: None,
            body: (!rest.trim().is_empty())
                .then(|| (AgentBodyKind::Markdown, rest.trim().to_string())),
            outcome: None,
            meta: Vec::new(),
            agy_run: None,
            subagent_name: None,
        }]);
    }

    None
}

fn split_prefixed_parts(text: &str, marker: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for chunk in text.split("\n\n") {
        if !parts.is_empty() && !chunk.starts_with(marker) {
            if let Some(last) = parts.last_mut() {
                last.push_str("\n\n");
                last.push_str(chunk);
            }
        } else {
            parts.push(chunk.to_string());
        }
    }
    parts
}

fn parse_background_cards(text: &str) -> Vec<ParsedAgentCard> {
    let mut cards = Vec::new();
    for part in split_prefixed_parts(text, "[background] Task ") {
        if let Some(card) = parse_single_background_card(&part) {
            cards.push(card);
        }
    }
    cards
}

fn parse_single_background_card(part: &str) -> Option<ParsedAgentCard> {
    let rest_after_prefix = part.strip_prefix("[background] Task ")?;
    let (head_line, after_head) = rest_after_prefix.split_once('\n')?;
    let (id, after_id) = head_line.split_once(' ')?;
    let (ended_raw, took_raw) = after_id.rsplit_once(" after ")?;
    let took = took_raw.trim_end_matches('.').trim();
    if took.is_empty() || took.len() > 24 {
        return None;
    }

    let (cmd_line, body_rest) = after_head.split_once('\n').unwrap_or((after_head, ""));
    let command_raw = cmd_line.strip_prefix("Command: ")?.trim();
    let command = unquote_command(command_raw);

    let output = extract_fenced_tag(body_rest, "background-output");
    let agy_run = output.as_deref().and_then(|out| extract_agy_run_id(out, id));

    let (tone, exit_meta, extra_ended) = if let Some(after_code) = ended_raw.strip_prefix("exited with code ") {
        let code_end = after_code
            .find(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .unwrap_or(after_code.len());
        let code_str = &after_code[..code_end];
        let trailing = after_code[code_end..].trim_start_matches([',', ';', ' ']);
        let tone = if code_str == "0" {
            AgentTone::Ok
        } else {
            AgentTone::Err
        };
        (tone, format!("Exit code {code_str}"), trailing.to_string())
    } else {
        (AgentTone::Warn, capitalize_first(ended_raw), String::new())
    };

    let mut meta = vec![exit_meta, format!("Took {took}")];
    if !extra_ended.is_empty() {
        meta.push(capitalize_first(&extra_ended));
    }
    if output.is_some() && body_rest.starts_with("The end of its output") {
        meta.push("Only the end of its output".to_string());
    }

    let body = match output {
        Some(out) => Some((AgentBodyKind::Code, out)),
        None => Some((AgentBodyKind::Quiet, "It printed nothing.".to_string())),
    };

    Some(ParsedAgentCard {
        icon: &icons::TERMINAL,
        tone,
        state_badge: "TASK ENDED".to_string(),
        source: "Background task".to_string(),
        title: format!("Task {id}"),
        command: (!command.is_empty()).then_some(command),
        body,
        outcome: None,
        meta,
        agy_run,
        subagent_name: None,
    })
}

fn extract_agy_run_id(output: &str, expected_id: &str) -> Option<String> {
    let marker = "with the antigravity tool: action output, id ";
    let idx = output.rfind(marker)?;
    let tail = output[idx + marker.len()..].trim();
    let run_id = tail.trim_end_matches('.').trim();
    if run_id.len() >= 6 && run_id.len() <= 16 && run_id == expected_id {
        Some(run_id.to_string())
    } else {
        None
    }
}

fn parse_subagent_report_cards(text: &str) -> Vec<ParsedAgentCard> {
    let mut cards = Vec::new();
    for part in split_prefixed_parts(text, "[subagent ") {
        if let Some(card) = parse_single_subagent_card(&part) {
            cards.push(card);
        }
    }
    cards
}

fn parse_single_subagent_card(part: &str) -> Option<ParsedAgentCard> {
    let inner = part.strip_prefix("[subagent ")?;
    let close = inner.find(']')?;
    let header = &inner[..close];
    let written = inner[close + 1..].trim();

    let mut parts = header.splitn(3, ' ');
    let name = parts.next()?.trim();
    let verb = parts.next()?.trim();
    let after = parts.next().unwrap_or("").trim();

    let (base_state, tone) = match verb {
        "answered" => ("REPORT", AgentTone::Agent),
        "failed" => ("FAILED", AgentTone::Err),
        "stopped" => ("STOPPED", AgentTone::Warn),
        "stalled" => ("STALLED", AgentTone::Warn),
        _ => return None,
    };

    let (unlabelled, outcome) = take_reported_outcome(written);
    let body_text = extract_fenced_tag(&unlabelled, "subagent-report")
        .unwrap_or_else(|| unlabelled.trim().to_string());

    let mut meta = Vec::new();
    let state_badge = if verb != "answered" && !after.is_empty() {
        if let Some((more, why)) = after.split_once(':') {
            let why_trimmed = why.trim();
            if !why_trimmed.is_empty() {
                meta.push(why_trimmed.to_string());
            }
            let more_trimmed = more.trim();
            if more_trimmed.is_empty() {
                base_state.to_string()
            } else {
                format!("{base_state} {}", more_trimmed.to_ascii_uppercase())
            }
        } else {
            format!("{base_state} {}", after.to_ascii_uppercase())
        }
    } else {
        base_state.to_string()
    };

    Some(ParsedAgentCard {
        icon: &icons::FORK,
        tone,
        state_badge,
        source: "Subagent".to_string(),
        title: name.to_string(),
        command: None,
        body: (!body_text.trim().is_empty())
            .then(|| (AgentBodyKind::Markdown, body_text.trim().to_string())),
        outcome,
        meta,
        agy_run: None,
        subagent_name: Some(name.to_string()),
    })
}

fn parse_goal_card(text: &str) -> Option<ParsedAgentCard> {
    let rest = text.strip_prefix("[goal] `")?;
    let cmd_end = rest.find("` ")?;
    let command = &rest[..cmd_end];
    let after_cmd = &rest[cmd_end + 2..];

    let (failed, after_what) = if let Some(r) = after_cmd.strip_prefix("still fails ") {
        (true, r)
    } else {
        let r = after_cmd.strip_prefix("was cut off by a server restart ")?;
        (false, r)
    };

    let after_paren = after_what.strip_prefix('(')?;
    let paren_end = after_paren.find("). ")?;
    let how = &after_paren[..paren_end];
    let said = after_paren[paren_end + 3..]
        .trim_end()
        .trim_end_matches("Keep working until it passes.")
        .trim();

    Some(ParsedAgentCard {
        icon: if failed { &icons::ALERT } else { &icons::CHECK },
        tone: if failed { AgentTone::Err } else { AgentTone::Warn },
        state_badge: if failed { "CHECK FAILED" } else { "CHECK CUT OFF" }.to_string(),
        source: "Goal".to_string(),
        title: "Goal check".to_string(),
        command: (!command.is_empty()).then(|| command.to_string()),
        body: (!said.is_empty()).then(|| (AgentBodyKind::Markdown, said.to_string())),
        outcome: None,
        meta: if how.is_empty() {
            Vec::new()
        } else {
            vec![capitalize_first(how)]
        },
        agy_run: None,
        subagent_name: None,
    })
}

fn parse_via_card(text: &str) -> Option<ParsedAgentCard> {
    let rest = text.strip_prefix("[via ")?;
    let close = rest.find("] ")?;
    let label = rest[..close].trim();
    if label.is_empty() || label.len() > 300 || label.contains('\n') {
        return None;
    }
    let mut sent = rest[close + 2..].trim();
    let scheduled = if let Some(stripped) = sent.strip_prefix("[scheduled] ") {
        sent = stripped.trim();
        true
    } else {
        false
    };

    if let Some(addr) = label.strip_prefix("linked session ") {
        let (unlabelled, outcome) = take_reported_outcome(sent);
        let fenced = extract_fenced_tag(&unlabelled, "linked-session-message");
        let done = unlabelled.contains("finished its run");
        let failed = unlabelled.contains("failed:");
        let stopped = unlabelled.contains("was stopped");
        if fenced.is_none() && !done && !failed && !stopped {
            return None;
        }
        let body_text = fenced.unwrap_or_default();
        let body = if stopped && (body_text.trim().is_empty() || body_text.trim() == "its run was stopped") {
            Some((AgentBodyKind::Quiet, "It was stopped before it answered.".to_string()))
        } else if body_text.trim().is_empty() {
            None
        } else {
            Some((
                if failed { AgentBodyKind::Plain } else { AgentBodyKind::Markdown },
                body_text.trim().to_string(),
            ))
        };
        let mut meta = Vec::new();
        if scheduled {
            meta.push("Scheduled".to_string());
        }
        return Some(ParsedAgentCard {
            icon: &icons::FORK,
            tone: if failed {
                AgentTone::Err
            } else if stopped {
                AgentTone::Warn
            } else {
                AgentTone::Agent
            },
            state_badge: if done {
                "FINAL ANSWER"
            } else if failed {
                "FAILED"
            } else if stopped {
                "STOPPED"
            } else {
                "MESSAGE"
            }
            .to_string(),
            source: "Linked session".to_string(),
            title: addr.trim().to_string(),
            command: None,
            body,
            outcome,
            meta,
            agy_run: None,
            subagent_name: None,
        });
    }

    let is_pip = label == "PiP";
    let webhook = label.strip_prefix("webhook ");
    let watch = label.strip_prefix("watch ").or_else(|| (label == "PR watch").then_some("Pull request"));
    let mut meta = Vec::new();
    if scheduled {
        meta.push("Scheduled".to_string());
    }

    Some(ParsedAgentCard {
        icon: if is_pip {
            &icons::PIP
        } else if webhook.is_some() {
            &icons::WEBHOOK
        } else if watch.is_some() {
            &icons::EYE
        } else {
            &icons::SPARKLE
        },
        tone: if is_pip { AgentTone::Agent } else { AgentTone::Outside },
        state_badge: if is_pip {
            "MESSAGE"
        } else if webhook.is_some() {
            "WEBHOOK"
        } else if watch.is_some() {
            "WATCH"
        } else {
            "APP EVENT"
        }
        .to_string(),
        source: if is_pip {
            "PiP"
        } else if webhook.is_some() {
            "Webhook"
        } else if watch.is_some() {
            "GitHub"
        } else {
            "Sent by the app"
        }
        .to_string(),
        title: webhook
            .or(watch)
            .unwrap_or(label)
            .to_string(),
        command: None,
        body: (!sent.is_empty()).then(|| {
            (
                if is_pip { AgentBodyKind::Markdown } else { AgentBodyKind::Plain },
                sent.to_string(),
            )
        }),
        outcome: None,
        meta,
        agy_run: None,
        subagent_name: None,
    })
}

fn extract_fenced_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>\n");
    let close = format!("\n</{tag}>");
    let start = text.find(&open)?;
    let content_start = start + open.len();
    let end_rel = text[content_start..].find(&close)?;
    Some(text[content_start..content_start + end_rel].to_string())
}

fn take_reported_outcome(text: &str) -> (String, Option<String>) {
    let trimmed = text.trim_end();
    if let Some(idx) = trimmed.rfind("\nReported outcome") {
        let line = &trimmed[idx + 1..];
        if let Some((_, val)) = line.split_once(": ") {
            let label = val.trim().trim_end_matches('.').to_string();
            return (trimmed[..idx].to_string(), Some(label));
        }
    }
    (text.to_string(), None)
}

fn unquote_command(raw: &str) -> String {
    if raw.len() >= 2 {
        if raw.starts_with('`') && raw.ends_with('`') {
            return raw[1..raw.len() - 1].to_string();
        }
        if raw.starts_with('“') && raw.ends_with('”') {
            let inner = raw.trim_start_matches('“').trim_end_matches('”');
            return inner.to_string();
        }
    }
    raw.to_string()
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_agent_cards(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    cards: &[ParsedAgentCard],
    at: Option<u64>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let raw_toggle_key = format!("raw:{conv_id}:{entry_id}");
    let time_str = at.map(format_clock_hm);

    let mut stack = col()
        .key(format!("{pane_key}-agent-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .gap(10.0);

    for (card_idx, card) in cards.iter().enumerate() {
        let accent = card.tone.color(t);
        let expand_key = format!("agent-all:{conv_id}:{entry_id}:{card_idx}");
        let show_all = s.app.expanded_tools.contains(&expand_key);

        let mut meta_line = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-meta"))
            .items_center()
            .gap(6.0)
            .flex_wrap()
            .child(
                text(card.state_badge.as_str())
                    .font(k.ty.small_medium)
                    .color(accent),
            )
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(text(card.source.as_str()).font(k.ty.small).color(t.muted).truncate());

        if let Some(ref ts) = time_str {
            meta_line = meta_line
                .child(text("·").font(k.ty.small).color(t.faint))
                .child(text(ts.as_str()).font(k.ty.small).color(t.muted));
        }

        let header_left = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-hl"))
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .gap(10.0)
            .child(
                row()
                    .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-ic"))
                    .size(24.0, 24.0)
                    .center()
                    .radius(t.r_row)
                    .fill(accent.alpha(0.14))
                    .child(icons::svg(card.icon, 13.5, accent)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(meta_line)
                    .child(
                        text(card.title.as_str())
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .truncate(),
                    ),
            );

        // Top-right action button: Open report → (AgyRunView / Subagent / MessageActions)
        let agy_run_opt = card.agy_run.clone();
        let sub_conv_opt = card.subagent_name.as_deref().and_then(|name| {
            room.subagents
                .iter()
                .find(|a| a.name == name)
                .map(|a| a.conversation_id)
        });
        let action_label = if agy_run_opt.is_some() {
            "Open report"
        } else if sub_conv_opt.is_some() {
            "Open subagent"
        } else {
            "Open report"
        };

        let open_btn = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-open"))
            .items_center()
            .gap(4.0)
            .px(8.0)
            .py(4.0)
            .radius(t.r_control)
            .fill(Color::TRANSPARENT)
            .hover_fill(accent.alpha(0.12))
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                if let Some(ref run_id) = agy_run_opt {
                    open_agy_run_viewer(st, conv_id, run_id);
                } else if let Some(sub_id) = sub_conv_opt {
                    st.open_subagent(sub_id);
                } else {
                    st.open_overlay(Overlay::MessageActions { entry_id });
                }
            })
            .child(text(action_label).font(k.ty.small_medium).color(accent))
            .child(icons::svg(&icons::ARROW_RIGHT, 12.0, accent));

        let header = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-hdr"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(10.0)
            .px(14.0)
            .py(11.0)
            .child(header_left)
            .child(open_btn);

        let mut body_col = col()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-body"))
            .w_full()
            .min_w(0.0)
            .child(header);

        let mut total_output_lines = 0usize;

        if card.command.is_some() || card.body.is_some() {
            let mut inner = col()
                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-inner"))
                .w_full()
                .min_w(0.0)
                .px(14.0)
                .py(10.0)
                .gap(9.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

            if let Some(ref cmd) = card.command {
                let shown_cmd = if show_all {
                    cmd.clone()
                } else {
                    truncate_chars(cmd, 260)
                };
                inner = inner.child(
                    text(shown_cmd)
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                );
            }

            if let Some((ref kind, ref body_text)) = card.body {
                match kind {
                    AgentBodyKind::Code | AgentBodyKind::Plain => {
                        let lines: Vec<&str> = body_text.lines().collect();
                        total_output_lines = lines.len();
                        let shown_text = if show_all || lines.len() <= AGENT_CARD_PREVIEW_LINES {
                            body_text.clone()
                        } else {
                            lines[..AGENT_CARD_PREVIEW_LINES].join("\n")
                        };
                        inner = inner.child(
                            col()
                                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-well"))
                                .w_full()
                                .min_w(0.0)
                                .px(12.0)
                                .py(10.0)
                                .radius(t.r_row)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .child(
                                    text(shown_text)
                                        .font(k.ty.mono)
                                        .color(t.body)
                                        .wrap()
                                        .wrap_anywhere()
                                        .selectable(true)
                                        .selection_color(k.selection()),
                                ),
                        );
                    }
                    AgentBodyKind::Markdown => {
                        let lines: Vec<&str> = body_text.lines().collect();
                        total_output_lines = lines.len();
                        let preview_owned;
                        let shown_md = if show_all || lines.len() <= AGENT_CARD_PREVIEW_LINES {
                            body_text.as_str()
                        } else {
                            preview_owned = lines[..AGENT_CARD_PREVIEW_LINES].join("\n");
                            preview_owned.as_str()
                        };
                        inner = inner.child(
                            reply_md(shown_md, s, Some(conv_id), k)
                                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-md"))
                                .selectable(true)
                                .wrap_anywhere(true)
                                .windowed(shown_md.len() > 2048)
                                .build(k),
                        );
                    }
                    AgentBodyKind::Quiet => {
                        inner = inner.child(
                            text(body_text.as_str())
                                .font(k.ty.small.italic())
                                .color(t.faint),
                        );
                    }
                }
            }

            body_col = body_col.child(inner);
        }

        if total_output_lines > AGENT_CARD_PREVIEW_LINES {
            let ek = expand_key.clone();
            let toggle_text = if show_all {
                "Show less".to_string()
            } else {
                format!("Show all · {total_output_lines} lines")
            };
            body_col = body_col.child(
                row()
                    .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-toggle"))
                    .w_full()
                    .justify_center()
                    .py(7.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        if !st.app.expanded_tools.remove(&ek) {
                            st.app.expanded_tools.insert(ek.clone());
                        }
                    })
                    .child(text(toggle_text).font(k.ty.small_medium).color(t.muted)),
            );
        }

        // Bottom footer row: Exit code 0  Took 14m 20s   |   Show raw
        let mut foot_left = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-fl"))
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .gap(12.0)
            .flex_wrap();

        if let Some(ref outcome) = card.outcome {
            foot_left = foot_left.child(
                el().key(format!("{pane_key}-agent-{entry_id}-{card_idx}-outc"))
                    .px(7.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(accent.alpha(0.14))
                    .fluid()
                    .child(
                        text(outcome.as_str())
                            .font(k.ty.small_medium)
                            .color(accent)
                            .truncate(),
                    ),
            );
        }
        for (m_idx, item) in card.meta.iter().enumerate() {
            foot_left = foot_left.child(
                text(item.as_str())
                    .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-m-{m_idx}"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate(),
            );
        }

        let rk = raw_toggle_key.clone();
        let show_raw_btn = el()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-raw"))
            .px(7.0)
            .py(3.0)
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                st.app.expanded_tools.insert(rk.clone());
            })
            .child(text("Show raw").font(k.ty.small).color(t.muted));

        let more_btn = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-more"))
            .h(24.0)
            .px(6.0)
            .center()
            .radius(6.0)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                st.open_overlay(Overlay::MessageActions { entry_id });
            })
            .child(icons::svg(&icons::MORE, 13.0, t.muted));

        body_col = body_col.child(
            row()
                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-foot"))
                .w_full()
                .min_w(0.0)
                .items_center()
                .gap(8.0)
                .px(14.0)
                .py(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(foot_left)
                .child(show_raw_btn)
                .child(more_btn),
        );

        let card_shell = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}"))
            .w_full()
            .min_w(0.0)
            .items_stretch()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card)
            .child(
                el().key(format!("{pane_key}-agent-{entry_id}-{card_idx}-stripe"))
                    .w(3.0)
                    .fill(accent),
            )
            .child(body_col.grow(1.0));

        stack = stack.child(card_shell);
    }

    stack
}

