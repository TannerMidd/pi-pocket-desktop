//! Pure tool-step outcome formatting and approval decision lookup matching Pi Pocket Web
//! (`web/transcript-activity.js`, `web/turns.js`, `web/transcript-approvals.js`, `web/subagents.js`).

use std::collections::HashMap;

use pp_protocol::types::{SubagentSummary, ToolDecision};
use serde_json::Value;

/// Effective step status for a tool call, matching web's `callStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepStatus {
    Approval { form: bool },
    Denied,
    Stopped,
    Error,
    Running,
    Done,
    Pending,
}

/// Visual tone for the step outcome meta, matching web's `.step-meta` tone classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutcomeTone {
    Neutral,
    Ok,
    Warn,
    Err,
}

/// Computed step outcome for the right side of a tool step line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolOutcome {
    pub(crate) text: String,
    pub(crate) tone: OutcomeTone,
    /// Structured `(added, removed)` line counts for `edit` diffs so the UI can color `+a` and `−b`.
    pub(crate) diff_counts: Option<(usize, usize)>,
}

/// Inputs extracted from a tool call's result, details, and room context.
#[derive(Debug, Clone, Default)]
pub(crate) struct ResultDetails<'a> {
    pub(crate) text: &'a str,
    pub(crate) details: Option<&'a Value>,
    pub(crate) images: u32,
    pub(crate) is_error: bool,
    pub(crate) result_clipped: bool,
    pub(crate) call_content_clipped: bool,
    pub(crate) partial: bool,
    pub(crate) subagents: &'a [SubagentSummary],
}

/// Computes the plain outcome text for a completed (or failed) tool call using the web rules.
///
/// For full tone / structured diff-count metadata and non-done statuses (`approval`, `denied`,
/// `stopped`), use [`compute_outcome`].
#[allow(dead_code)]
pub(crate) fn outcome_text(
    name: &str,
    args: &Value,
    result_details: &ResultDetails<'_>,
) -> Option<String> {
    let status = if result_details.is_error {
        if is_stopped_text(result_details.text) {
            StepStatus::Stopped
        } else {
            StepStatus::Error
        }
    } else {
        StepStatus::Done
    };
    compute_outcome(name, args, result_details, status).map(|o| o.text)
}

/// Computes the full [`ToolOutcome`] (text, tone, and optional diff counts) matching web's
/// `outcome(...)` in `web/transcript-activity.js`.
pub(crate) fn compute_outcome(
    name: &str,
    args: &Value,
    result: &ResultDetails<'_>,
    status: StepStatus,
) -> Option<ToolOutcome> {
    match status {
        StepStatus::Approval { form } => {
            return Some(ToolOutcome {
                text: if form {
                    "needs an answer".to_string()
                } else {
                    "needs approval".to_string()
                },
                tone: OutcomeTone::Warn,
                diff_counts: None,
            });
        }
        StepStatus::Denied | StepStatus::Stopped => {
            let label = if result.text.contains("was interrupted") {
                "cut off by a restart"
            } else if status == StepStatus::Denied {
                "denied"
            } else {
                "stopped"
            };
            return Some(ToolOutcome {
                text: label.to_string(),
                tone: OutcomeTone::Neutral,
                diff_counts: None,
            });
        }
        StepStatus::Error => {
            return Some(ToolOutcome {
                text: short_error(result.text, result.details),
                tone: OutcomeTone::Err,
                diff_counts: None,
            });
        }
        StepStatus::Running | StepStatus::Pending => return None,
        StepStatus::Done => {}
    }

    if result.partial {
        return None;
    }

    let text = result.text;
    let details = result.details;
    let lower = name.to_ascii_lowercase();

    match lower.as_str() {
        "edit" => {
            let diff = details.and_then(|d| d.get("diff")).and_then(Value::as_str)?;
            if is_diff_clipped(diff) {
                return Some(ToolOutcome {
                    text: "large diff".to_string(),
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                });
            }
            let (added, removed) = diff_counts(diff);
            Some(ToolOutcome {
                text: format!("+{added} −{removed}"),
                tone: OutcomeTone::Ok,
                diff_counts: Some((added, removed)),
            })
        }
        "write" => {
            if result.call_content_clipped {
                return None;
            }
            let content = args.get("content").and_then(Value::as_str)?;
            Some(ToolOutcome {
                text: format!("+{}", line_count(content)),
                tone: OutcomeTone::Ok,
                diff_counts: None,
            })
        }
        "read" => {
            if result.images > 0 {
                return Some(ToolOutcome {
                    text: "image".to_string(),
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                });
            }
            if result.result_clipped {
                return None;
            }
            let read = strip_read_note(without_notes(text));
            Some(ToolOutcome {
                text: plural(line_count(read), "line", "lines"),
                tone: OutcomeTone::Neutral,
                diff_counts: None,
            })
        }
        "grep" => {
            if text.starts_with("No matches") {
                Some(ToolOutcome {
                    text: "no matches".to_string(),
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                })
            } else if result.result_clipped {
                Some(ToolOutcome {
                    text: "many matches".to_string(),
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                })
            } else {
                let hits = match_count(without_notes(text));
                Some(ToolOutcome {
                    text: plural(hits, "match", "matches"),
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                })
            }
        }
        "find" | "ls" => {
            if text.starts_with("No files") || text.starts_with("(empty directory)") {
                Some(ToolOutcome {
                    text: "none".to_string(),
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                })
            } else if result.result_clipped {
                Some(ToolOutcome {
                    text: "many".to_string(),
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                })
            } else {
                let count = line_count(without_notes(text));
                let label = if lower == "ls" {
                    plural(count, "entry", "entries")
                } else {
                    plural(count, "file", "files")
                };
                Some(ToolOutcome {
                    text: label,
                    tone: OutcomeTone::Neutral,
                    diff_counts: None,
                })
            }
        }
        "bash" => {
            let cmd = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if let Some(tests) = test_outcome(text, cmd) {
                return Some(ToolOutcome {
                    text: tests,
                    tone: OutcomeTone::Ok,
                    diff_counts: None,
                });
            }
            let label = if result.result_clipped {
                "long output".to_string()
            } else {
                let lines = line_count(without_notes(text).trim());
                if lines == 0 {
                    "no output".to_string()
                } else {
                    plural(lines, "line", "lines")
                }
            };
            Some(ToolOutcome {
                text: label,
                tone: OutcomeTone::Neutral,
                diff_counts: None,
            })
        }
        "artifact" | "artifact_inline" => {
            let ver = details.and_then(|d| d.get("version"))?;
            let ver_str = match ver {
                Value::Number(n) => n.to_string(),
                Value::String(s) if !s.trim().is_empty() => s.trim().to_string(),
                _ => return None,
            };
            Some(ToolOutcome {
                text: format!("v{ver_str}"),
                tone: OutcomeTone::Neutral,
                diff_counts: None,
            })
        }
        "codemode" => {
            let calls = details.and_then(|d| d.get("calls")).and_then(Value::as_array)?;
            Some(ToolOutcome {
                text: plural(calls.len(), "call", "calls"),
                tone: OutcomeTone::Neutral,
                diff_counts: None,
            })
        }
        "team" | "agent-teams" => team_outcome(args, details),
        "transcript_search" => {
            let hits = details
                .and_then(|d| d.get("totalHits").or_else(|| d.get("total_hits")))
                .and_then(Value::as_u64)?;
            let label = if hits == 0 {
                "no hits".to_string()
            } else {
                plural(hits as usize, "hit", "hits")
            };
            Some(ToolOutcome {
                text: label,
                tone: OutcomeTone::Neutral,
                diff_counts: None,
            })
        }
        "transcript_read" => {
            let entries = details
                .and_then(|d| d.get("entries"))
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())?;
            let base = if entries.len() == 1 {
                let id_val = entries[0]
                    .get("entryId")
                    .or_else(|| entries[0].get("entry_id"));
                match id_val {
                    Some(Value::Number(n)) => format!("e#{n}"),
                    Some(Value::String(s)) => format!("e#{s}"),
                    _ => "1 entry".to_string(),
                }
            } else {
                format!("{} entries", entries.len())
            };
            let clipped = entries
                .iter()
                .any(|e| e.get("clipped").and_then(Value::as_bool) == Some(true));
            Some(ToolOutcome {
                text: if clipped {
                    format!("{base} · clipped")
                } else {
                    base
                },
                tone: OutcomeTone::Neutral,
                diff_counts: None,
            })
        }
        "subagent" => {
            let target_name = args.get("name").and_then(Value::as_str)?;
            if let Some(action) = args.get("action").and_then(Value::as_str)
                && action != "spawn"
                && action != "send"
            {
                return None;
            }
            let agent = result.subagents.iter().find(|a| a.name == target_name)?;
            let state = subagent_state_of(agent);
            let took = if state != "working"
                && let (Some(asked), Some(answered)) = (agent.asked_at, agent.answered_at)
                && asked > 0
                && answered > 0
            {
                format!(" {}", format_web_duration(answered.saturating_sub(asked)))
            } else {
                String::new()
            };
            Some(ToolOutcome {
                text: format!("{state}{took}"),
                tone: if state == "failed" {
                    OutcomeTone::Err
                } else {
                    OutcomeTone::Neutral
                },
                diff_counts: None,
            })
        }
        _ => None,
    }
}

/// Resolves the approval decision for a tool call (`web/transcript-activity.js` `decisionOf`).
///
/// Looks up `decisions[call_id]` directly first; for `codemode` scripts, falls back to nested
/// `<call_id>/<n>` entries (first denied entry when `is_error`, else last allowed entry).
pub(crate) fn decision_of<'a>(
    decisions: &'a HashMap<String, ToolDecision>,
    call_id: &str,
    name: &str,
    is_error: bool,
) -> Option<&'a ToolDecision> {
    if call_id.is_empty() {
        return None;
    }
    if let Some(own) = decisions.get(call_id) {
        return Some(own);
    }
    if !name.eq_ignore_ascii_case("codemode") {
        return None;
    }
    let prefix = format!("{call_id}/");
    let mut inner: Vec<(&str, &ToolDecision)> = decisions
        .iter()
        .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|suffix| (suffix, v)))
        .collect();
    if inner.is_empty() {
        return None;
    }
    inner.sort_by(|(a, _), (b, _)| match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb).then_with(|| a.cmp(b)),
        _ => a.cmp(b),
    });
    if is_error && let Some((_, denied)) = inner.iter().find(|(_, d)| !d.allow) {
        return Some(denied);
    }
    inner
        .iter()
        .rev()
        .find(|(_, d)| d.allow)
        .map(|(_, d)| *d)
}

/// Formats a tool approval decision label (`web/transcript-approvals.js` `decided` + `by`).
pub(crate) fn format_decision_label(decision: &ToolDecision) -> String {
    let verb = if decision.ask {
        if decision.allow {
            "Answered"
        } else {
            "Declined"
        }
    } else if decision.allow {
        "Allowed"
    } else {
        "Denied"
    };
    let by = decision.by.trim();
    if by.is_empty() {
        verb.to_string()
    } else {
        format!("{verb} by {by}")
    }
}

/// Whether a tool error text indicates the call was stopped/interrupted (`web/turns.js` `STOPPED`).
pub(crate) fn is_stopped_text(text: &str) -> bool {
    let mut offset = 0usize;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if matches!(
            line,
            "Operation aborted"
                | "Operation aborted."
                | "Command aborted"
                | "Command aborted."
                | "The operation was aborted"
                | "The operation was aborted."
        ) {
            return true;
        }
        if let Some(after_tag) = text[offset..].strip_prefix("<harness>") {
            let trimmed = after_tag.trim_start();
            if let Some(after_tool) = trimmed.strip_prefix("[error] Tool ")
                && let Some(sp) = after_tool.find(char::is_whitespace)
                && sp > 0
                && let Some(after_was) = after_tool[sp..].strip_prefix(" was ")
                && (starts_with_word(after_was, "aborted")
                    || starts_with_word(after_was, "interrupted"))
            {
                return true;
            }
        }
        offset += raw_line.len() + 1;
    }
    false
}

/// Short error summary for a failed tool call (`web/turns.js` `shortError`).
pub(crate) fn short_error(text: &str, details: Option<&Value>) -> String {
    if let Some(code) = extract_exit_code(text) {
        return format!("exit {code}");
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("timed out") {
        return "timed out".to_string();
    }
    if contains_aborted_phrase(text) {
        return "stopped".to_string();
    }
    if let Some(code) = details
        .and_then(|d| d.get("exitCode").or_else(|| d.get("exit_code")))
        .and_then(Value::as_i64)
        && code != 0
    {
        return format!("exit {code}");
    }

    let first = text
        .split('\n')
        .map(|line| strip_leading_bracket_tag(line.trim()))
        .find(|line| !line.is_empty() && !is_xml_wrapper_tag(line))
        .unwrap_or("failed");

    let cleaned = strip_leading_error_prefix(first);
    flatten_short(cleaned, 48)
}

fn team_outcome(args: &Value, details: Option<&Value>) -> Option<ToolOutcome> {
    let map = details?.as_object()?;
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");

    if action == "list"
        && let Some(count) = map.get("count").and_then(Value::as_u64)
    {
        return Some(ToolOutcome {
            text: plural(count as usize, "session", "sessions"),
            tone: OutcomeTone::Neutral,
            diff_counts: None,
        });
    }

    if action == "step"
        && let Some(eta) = map.get("eta").and_then(Value::as_u64)
    {
        return Some(ToolOutcome {
            text: format!("~{eta} min"),
            tone: OutcomeTone::Neutral,
            diff_counts: None,
        });
    }

    if action != "stop" {
        return None;
    }

    let mut parts: Vec<String> = Vec::new();
    if map.get("busy").and_then(Value::as_bool) == Some(false) {
        parts.push("was idle".to_string());
    }
    if let Some(withdrawn) = map.get("withdrawn").and_then(Value::as_u64)
        && withdrawn > 0
    {
        parts.push(format!("withdrew {withdrawn}"));
    }
    if let Some(jobs) = map.get("jobs").and_then(Value::as_u64)
        && jobs > 0
    {
        parts.push(plural(jobs as usize, "job", "jobs"));
    }
    if map.get("kept").and_then(Value::as_bool) == Some(true) {
        parts.push("jobs kept".to_string());
    }

    Some(ToolOutcome {
        text: if parts.is_empty() {
            "stopped".to_string()
        } else {
            parts.join(" · ")
        },
        tone: OutcomeTone::Neutral,
        diff_counts: None,
    })
}

/// Web's `stateOf(agent)` in `web/subagents.js`.
fn subagent_state_of(agent: &SubagentSummary) -> &'static str {
    if agent.waiting == Some(true) {
        "waiting"
    } else if agent.busy {
        "working"
    } else if agent.stopped {
        "stopped"
    } else if agent.failed {
        "failed"
    } else {
        "done"
    }
}

/// Web's `formatDuration(ms)` in `web/ui.js`: `"18s"`, `"2m 04s"`, `"1h 02m"`.
fn format_web_duration(ms: u64) -> String {
    let seconds = ms.saturating_add(500) / 1_000;
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3_600 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {:02}m", seconds / 3_600, (seconds / 60) % 60)
    }
}

fn plural(count: usize, singular: &str, plural_word: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural_word}")
    }
}

/// Counts lines without a trailing empty line (`web/turns.js` `lineCount`).
pub(crate) fn line_count(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let stripped = text.strip_suffix('\n').unwrap_or(text);
    stripped.split('\n').count()
}

/// Counts added and removed lines in a diff (`web/turns.js` `diffCounts`).
pub(crate) fn diff_counts(diff: &str) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for line in diff.split('\n') {
        if line.starts_with('+') && !line.starts_with("+++") {
            added += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            removed += 1;
        }
    }
    (added, removed)
}

/// Matches `DIFF_CLIPPED = /\n\n… \d+ characters not shown …\n\n/`.
fn is_diff_clipped(diff: &str) -> bool {
    let needle = "\n\n… ";
    let tail = " characters not shown …\n\n";
    let mut rest = diff;
    while let Some(pos) = rest.find(needle) {
        let after = &rest[pos + needle.len()..];
        let digit_len = after.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digit_len > 0 && after[digit_len..].starts_with(tail) {
            return true;
        }
        rest = &rest[pos + needle.len()..];
    }
    false
}

/// Strips trailing `<harness>...</harness>` and `\n\n[...]` notes (`web/turns.js` `withoutNotes`).
pub(crate) fn without_notes(text: &str) -> &str {
    let mut s = text;

    // Strip `\n*<harness>[\s\S]*?</harness>\s*$`
    let trimmed_ws = s.trim_end();
    if let Some(before_close) = trimmed_ws.strip_suffix("</harness>")
        && let Some(open_pos) = before_close.rfind("<harness>")
    {
        s = before_close[..open_pos].trim_end_matches('\n');
    }

    // Strip `(?:\n\n\[[^\]\n]*\])+\s*$`
    let mut candidate = s.trim_end();
    let mut stripped_any = false;
    while let Some(before_close) = candidate.strip_suffix(']') {
        let Some(open_pos) = before_close.rfind('[') else {
            break;
        };
        let inside = &before_close[open_pos + 1..];
        if inside.contains('\n') || inside.contains(']') {
            break;
        }
        let Some(before_note) = before_close[..open_pos].strip_suffix("\n\n") else {
            break;
        };
        candidate = before_note;
        stripped_any = true;
    }
    if stripped_any { candidate } else { s }
}

/// Strips trailing read pagination notes matching `/\n*\[[^\]\n]*(?:more lines|offset=)[^\]\n]*\]\s*$/`.
fn strip_read_note(text: &str) -> &str {
    let trimmed = text.trim_end();
    let Some(before_close) = trimmed.strip_suffix(']') else {
        return text;
    };
    let Some(open_pos) = before_close.rfind('[') else {
        return text;
    };
    let inside = &before_close[open_pos + 1..];
    if inside.contains('\n')
        || inside.contains(']')
        || (!inside.contains("more lines") && !inside.contains("offset="))
    {
        return text;
    }
    before_close[..open_pos].trim_end_matches('\n')
}

/// Grep match counter (`web/turns.js` `matchCount`): excludes `-N- ` context lines when present.
pub(crate) fn match_count(text: &str) -> usize {
    let mut total_non_empty = 0usize;
    let mut colon_hits = 0usize;
    let mut has_context = false;

    for line in text.split('\n') {
        if line.is_empty() {
            continue;
        }
        total_non_empty += 1;
        match grep_line_kind(line) {
            Some(':') => colon_hits += 1,
            Some('-') => has_context = true,
            _ => {}
        }
    }

    if has_context {
        colon_hits
    } else {
        total_non_empty
    }
}

/// Matches `/^(.*?)([:-])(\d+)\2 /` and returns the first matched separator (`':'` or `'-'`).
fn grep_line_kind(line: &str) -> Option<char> {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        let sep = bytes[i];
        if sep != b':' && sep != b'-' {
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1 && j + 1 < bytes.len() && bytes[j] == sep && bytes[j + 1] == b' ' {
            return Some(sep as char);
        }
    }
    None
}

/// Test-runner outcome summary (`web/turns.js` `testOutcome`), e.g. `"2 passed · 0.1s"`.
pub(crate) fn test_outcome(text: &str, command: &str) -> Option<String> {
    if !command_runs_tests(command) && !text_has_test_summary(text) {
        return None;
    }

    let passed = extract_test_count(text, "pass", "passed", "passing")?;
    let failed = extract_test_count(text, "fail", "failed", "failing");
    let seconds = extract_test_seconds(text);

    let mut parts = vec![format!("{passed} passed")];
    if let Some(f) = failed
        && f > 0
    {
        parts.push(format!("{f} failed"));
    }
    if let Some(s) = seconds
        && s.is_finite()
        && s >= 0.0
    {
        let fmt = if s < 10.0 {
            format!("{s:.1}s")
        } else {
            format!("{}s", s.round() as u64)
        };
        parts.push(fmt);
    }

    Some(parts.join(" · "))
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn starts_with_word(s: &str, word: &str) -> bool {
    if let Some(rest) = s.strip_prefix(word) {
        rest.as_bytes().first().is_none_or(|b| !is_word_byte(*b))
    } else {
        false
    }
}

fn command_runs_tests(command: &str) -> bool {
    const TEST_WORDS: &[&str] = &[
        "test", "tests", "spec", "jest", "vitest", "pytest", "mocha", "ava", "tap", "rspec",
        "phpunit", "ctest",
    ];
    let bytes = command.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !is_word_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_word_byte(bytes[i]) {
            i += 1;
        }
        let word = &command[start..i];
        if TEST_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)) {
            return true;
        }
    }
    false
}

fn text_has_test_summary(text: &str) -> bool {
    text.split('\n').any(|line| {
        line.starts_with("# pass ")
            || line.starts_with("ℹ pass ")
            || line.starts_with("Tests: ")
    })
}

fn extract_test_count(text: &str, node_word: &str, word: &str, alt_word: &str) -> Option<u64> {
    // 1. Node runner summary: `^(?:#|ℹ) <node_word> (\d+)`
    for line in text.split('\n') {
        let rest = line
            .strip_prefix("# ")
            .or_else(|| line.strip_prefix("ℹ "));
        if let Some(after_mark) = rest
            && let Some(after_kw) = after_mark.strip_prefix(node_word)
            && let Some(after_sp) = after_kw.strip_prefix(' ')
            && let Some(n) = parse_leading_u64(after_sp)
        {
            return Some(n);
        }
    }

    // 2. Jest/Vitest `^\s*Tests:?\s+(?:[^\n]*?\D)?(\d+) <word>`
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        let Some(after_tests) = trimmed.strip_prefix("Tests") else {
            continue;
        };
        let after_colon = after_tests.strip_prefix(':').unwrap_or(after_tests);
        if !after_colon.starts_with(char::is_whitespace) {
            continue;
        }
        let body = after_colon.trim_start();
        if let Some(n) = find_number_before_word(body, word, None, false) {
            return Some(n);
        }
    }

    // 3. Fallback anywhere: `\b(\d+) (<word>|<alt_word>)\b`
    find_number_before_word(text, word, Some(alt_word), true)
}

fn parse_leading_u64(s: &str) -> Option<u64> {
    let len = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if len == 0 {
        return None;
    }
    s[..len].parse::<u64>().ok()
}

fn find_number_before_word(
    haystack: &str,
    word: &str,
    alt_word: Option<&str>,
    require_word_boundaries: bool,
) -> Option<u64> {
    let bytes = haystack.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let prev_ok = if i == 0 {
            true
        } else if require_word_boundaries {
            !is_word_byte(bytes[i - 1])
        } else {
            !bytes[i - 1].is_ascii_digit()
        };
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if !prev_ok {
            continue;
        }
        let after = &haystack[i..];
        let Some(after_sp) = after.strip_prefix(' ') else {
            continue;
        };
        let matches_target = |target: &str| -> bool {
            if require_word_boundaries {
                starts_with_word(after_sp, target)
            } else {
                after_sp.starts_with(target)
            }
        };
        if matches_target(word) || alt_word.is_some_and(matches_target) {
            if let Ok(n) = haystack[start..i].parse::<u64>() {
                return Some(n);
            }
        }
    }
    None
}

fn extract_test_seconds(text: &str) -> Option<f64> {
    // 1. `duration_ms ([\d.]+)`
    let mut rest = text;
    while let Some(pos) = rest.find("duration_ms ") {
        let after = &rest[pos + "duration_ms ".len()..];
        if let Some((num_str, _)) = take_float_token(after)
            && let Ok(ms) = num_str.parse::<f64>()
            && ms.is_finite()
        {
            return Some(ms / 1000.0);
        }
        rest = &rest[pos + "duration_ms ".len()..];
    }

    // 2. `\b(?:in|Duration|Time:)\s+([\d.]+)\s?s\b`
    let bytes = text.as_bytes();
    let prefixes = ["in", "Duration", "Time:"];
    let mut i = 0;
    while i < bytes.len() {
        let at_word_start = i == 0 || !is_word_byte(bytes[i - 1]);
        if at_word_start {
            for prefix in prefixes {
                if text[i..].starts_with(prefix) {
                    let after_prefix = &text[i + prefix.len()..];
                    let ws_len = after_prefix
                        .bytes()
                        .take_while(|b| b.is_ascii_whitespace())
                        .count();
                    if ws_len > 0 {
                        let after_ws = &after_prefix[ws_len..];
                        if let Some((num_str, tail)) = take_float_token(after_ws) {
                            let tail_s = if let Some(b) = tail.as_bytes().first()
                                && b.is_ascii_whitespace()
                            {
                                &tail[1..]
                            } else {
                                tail
                            };
                            if starts_with_word(tail_s, "s")
                                && let Ok(sec) = num_str.parse::<f64>()
                                && sec.is_finite()
                            {
                                return Some(sec);
                            }
                        }
                    }
                }
            }
        }
        // Advance to next UTF-8 char boundary
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }

    None
}

fn take_float_token(s: &str) -> Option<(&str, &str)> {
    let len = s
        .bytes()
        .take_while(|b| b.is_ascii_digit() || *b == b'.')
        .count();
    if len == 0 {
        return None;
    }
    let token = &s[..len];
    if !token.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((token, &s[len..]))
}

fn extract_exit_code(text: &str) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    for needle in ["exited with code ", "exit code: ", "exit code "] {
        let mut rest = lower.as_str();
        while let Some(pos) = rest.find(needle) {
            let after = &rest[pos + needle.len()..];
            if let Some(code) = parse_leading_u64(after) {
                return Some(code);
            }
            rest = &rest[pos + needle.len()..];
        }
    }
    None
}

fn contains_aborted_phrase(text: &str) -> bool {
    let bytes = text.as_bytes();
    let phrases = ["Command aborted", "Operation aborted", "was aborted"];
    let mut i = 0;
    while i < bytes.len() {
        let start_ok = i == 0 || !is_word_byte(bytes[i - 1]);
        if start_ok {
            for phrase in phrases {
                if starts_with_word(&text[i..], phrase) {
                    return true;
                }
            }
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn strip_leading_bracket_tag(s: &str) -> &str {
    let Some(rest) = s.strip_prefix('[') else {
        return s;
    };
    let Some(close) = rest.find(']') else {
        return s;
    };
    let inside = &rest[..close];
    if inside.is_empty()
        || !inside
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b' ' || b == b'-')
    {
        return s;
    }
    rest[close + 1..].trim_start()
}

fn is_xml_wrapper_tag(s: &str) -> bool {
    let Some(inner) = s.strip_prefix('<').and_then(|v| v.strip_suffix('>')) else {
        return false;
    };
    let name = inner.strip_prefix('/').unwrap_or(inner);
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn strip_leading_error_prefix(s: &str) -> &str {
    if s.len() >= 6 && s[..6].eq_ignore_ascii_case("error:") {
        s[6..].trim_start()
    } else {
        s
    }
}

fn flatten_short(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = flat.chars().count();
    if count <= max_chars {
        return flat;
    }
    let mut out: String = flat.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn meta<'a>(text: &'a str, details: Option<&'a Value>) -> ResultDetails<'a> {
        ResultDetails {
            text,
            details,
            ..ResultDetails::default()
        }
    }

    #[test]
    fn b216a_l027_p090_read_outcome_counts_lines_and_strips_pagination_notes() {
        // Seeded `src/session.ts` fixture (26 lines) plus a pagination note.
        let session_ts = (1..=26)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let with_note = format!(
            "{session_ts}\n\n[120 more lines in file. Use offset=27 to continue.]\n<harness>\n[info] Showing lines 1-26 of 146\n</harness>\n"
        );
        assert_eq!(
            outcome_text("read", &json!({"path": "src/session.ts"}), &meta(&with_note, None)),
            Some("26 lines".to_string())
        );
        assert_eq!(
            outcome_text("read", &json!({"path": "one.txt"}), &meta("only line\n", None)),
            Some("1 line".to_string())
        );

        let img = ResultDetails {
            text: "Read image file [image/png]",
            images: 1,
            ..ResultDetails::default()
        };
        assert_eq!(
            outcome_text("read", &json!({"path": "mockup.png"}), &img),
            Some("image".to_string())
        );

        let clipped = ResultDetails {
            text: "a\nb\nc",
            result_clipped: true,
            ..ResultDetails::default()
        };
        assert_eq!(
            outcome_text("read", &json!({"path": "huge.log"}), &clipped),
            None
        );
    }

    #[test]
    fn b216a_l027_p090_edit_outcome_counts_diff_lines_and_large_diff() {
        // Seeded `SEED_TOOLS_FLOW` edit on `src/session.ts`: +2 −1.
        let details = json!({
            "diff": "--- a/src/session.ts\n+++ b/src/session.ts\n@@ -16,7 +16,8 @@\n         httpOnly: true,\n-        sameSite: \"strict\",\n+        sameSite: \"lax\",\n+        secure: true,\n         path: \"/\","
        });
        let m = meta("Successfully replaced text in src/session.ts.", Some(&details));
        let out = compute_outcome("edit", &json!({"path": "src/session.ts"}), &m, StepStatus::Done)
            .expect("edit outcome");
        assert_eq!(out.text, "+2 −1");
        assert_eq!(out.tone, OutcomeTone::Ok);
        assert_eq!(out.diff_counts, Some((2, 1)));
        assert_eq!(
            outcome_text("edit", &json!({"path": "src/session.ts"}), &m),
            Some("+2 −1".to_string())
        );

        let clipped_details = json!({
            "diff": "@@ -1 +1 @@\n\n… 4820 characters not shown …\n\n+end"
        });
        assert_eq!(
            outcome_text(
                "edit",
                &json!({"path": "big.ts"}),
                &meta("ok", Some(&clipped_details)),
            ),
            Some("large diff".to_string())
        );
    }

    #[test]
    fn b216a_p090_write_outcome_counts_content_lines() {
        let args = json!({
            "path": "src/new.ts",
            "content": "export const a = 1;\nexport const b = 2;\nexport const c = 3;\n"
        });
        assert_eq!(
            outcome_text("write", &args, &meta("Wrote 3 lines", None)),
            Some("+3".to_string())
        );

        let clipped = ResultDetails {
            text: "Wrote file",
            call_content_clipped: true,
            ..ResultDetails::default()
        };
        assert_eq!(outcome_text("write", &args, &clipped), None);
    }

    #[test]
    fn b216a_l027_p090_bash_outcome_handles_tests_exit_code_and_plain_lines() {
        // Seeded `SEED_TOOLS_FLOW` passing test run (`node --test test/session.test.ts`).
        let test_out = "✔ cookie is httpOnly (1.2ms)\n✔ redirectTarget blocks protocol-relative URLs (0.3ms)\nℹ tests 2\nℹ suites 0\nℹ pass 2\nℹ fail 0\nℹ duration_ms 95.4\nALL_SESSION_TESTS_PASSED_VERIFIED\n";
        let test_args = json!({
            "command": "node --test test/session.test.ts && echo 'ALL_SESSION_TESTS_PASSED_VERIFIED'"
        });
        let out = compute_outcome(
            "bash",
            &test_args,
            &meta(test_out, None),
            StepStatus::Done,
        )
        .expect("bash test outcome");
        assert_eq!(out.text, "2 passed · 0.1s");
        assert_eq!(out.tone, OutcomeTone::Ok);

        // Seeded `SEED_TOOLS_FLOW` failing lint bash step -> `exit 1`.
        let err_meta = ResultDetails {
            text: "Error: simulated lint violation at src/session.ts:19:9 — unexpected strict cookie\n\nCommand exited with code 1",
            is_error: true,
            ..ResultDetails::default()
        };
        assert_eq!(
            outcome_text(
                "bash",
                &json!({"command": "echo 'Error' >&2; exit 1"}),
                &err_meta,
            ),
            Some("exit 1".to_string())
        );

        // Plain command output line count and empty output.
        assert_eq!(
            outcome_text("bash", &json!({"command": "ls -la"}), &meta("a\nb\nc\n", None)),
            Some("3 lines".to_string())
        );
        assert_eq!(
            outcome_text("bash", &json!({"command": "true"}), &meta("  \n", None)),
            Some("no output".to_string())
        );

        // Jest summary format with failures.
        let jest_out = "Tests:       1 failed, 47 passed, 48 total\nTime:        3.14 s\n";
        assert_eq!(
            outcome_text("bash", &json!({"command": "npx jest"}), &meta(jest_out, None)),
            Some("47 passed · 1 failed · 3.1s".to_string())
        );
    }

    #[test]
    fn b216a_p090_grep_find_and_ls_outcomes() {
        let grep_with_ctx = "src/session.ts-15-     httpOnly: true,\nsrc/session.ts:16:     sameSite: \"lax\",\nsrc/session.ts-17-     path: \"/\",\nsrc/pricing.ts:8:     return sum;\n";
        assert_eq!(
            outcome_text("grep", &json!({"pattern": "sameSite"}), &meta(grep_with_ctx, None)),
            Some("2 matches".to_string())
        );
        assert_eq!(
            outcome_text("grep", &json!({"pattern": "nope"}), &meta("No matches found", None)),
            Some("no matches".to_string())
        );
        let grep_clipped = ResultDetails {
            text: "a:1: x",
            result_clipped: true,
            ..ResultDetails::default()
        };
        assert_eq!(
            outcome_text("grep", &json!({"pattern": "x"}), &grep_clipped),
            Some("many matches".to_string())
        );

        assert_eq!(
            outcome_text("find", &json!({"pattern": "*.ts"}), &meta("src/a.ts\nsrc/b.ts\n", None)),
            Some("2 files".to_string())
        );
        assert_eq!(
            outcome_text("find", &json!({"pattern": "*.rs"}), &meta("No files found", None)),
            Some("none".to_string())
        );
        assert_eq!(
            outcome_text("ls", &json!({"path": "."}), &meta("src/\n", None)),
            Some("1 entry".to_string())
        );
        assert_eq!(
            outcome_text("ls", &json!({"path": "."}), &meta("src/\ntest/\npackage.json\n", None)),
            Some("3 entries".to_string())
        );
        assert_eq!(
            outcome_text("ls", &json!({"path": "empty"}), &meta("(empty directory)", None)),
            Some("none".to_string())
        );
    }

    #[test]
    fn b216a_p090_artifact_codemode_team_and_transcript_outcomes() {
        // Seeded `SEED_ARTIFACT` (`layout-metrics` v1).
        let art_details = json!({"id": "layout-metrics", "title": "Layout Metrics Dashboard", "version": 1});
        assert_eq!(
            outcome_text("artifact", &json!({"id": "layout-metrics"}), &meta("Published", Some(&art_details))),
            Some("v1".to_string())
        );
        let art_v3 = json!({"id": "dash", "version": 3});
        assert_eq!(
            outcome_text("artifact_inline", &json!({}), &meta("Published", Some(&art_v3))),
            Some("v3".to_string())
        );

        let cm_details = json!({"calls": [{"name": "read"}, {"name": "edit"}]});
        assert_eq!(
            outcome_text("codemode", &json!({}), &meta("ok", Some(&cm_details))),
            Some("2 calls".to_string())
        );

        let ts_details = json!({"totalHits": 5});
        assert_eq!(
            outcome_text("transcript_search", &json!({"query": "cookie"}), &meta("hits", Some(&ts_details))),
            Some("5 hits".to_string())
        );
        let ts_none = json!({"totalHits": 0});
        assert_eq!(
            outcome_text("transcript_search", &json!({"query": "none"}), &meta("", Some(&ts_none))),
            Some("no hits".to_string())
        );

        let tr_one = json!({"entries": [{"entryId": 42, "clipped": true}]});
        assert_eq!(
            outcome_text("transcript_read", &json!({}), &meta("", Some(&tr_one))),
            Some("e#42 · clipped".to_string())
        );
        let tr_many = json!({"entries": [{"entryId": 10}, {"entryId": 11}]});
        assert_eq!(
            outcome_text("transcript_read", &json!({}), &meta("", Some(&tr_many))),
            Some("2 entries".to_string())
        );

        let team_list = json!({"count": 3});
        assert_eq!(
            outcome_text("team", &json!({"action": "list"}), &meta("", Some(&team_list))),
            Some("3 sessions".to_string())
        );
        let team_stop = json!({"busy": false, "withdrawn": 2, "jobs": 1, "kept": true});
        assert_eq!(
            outcome_text("team", &json!({"action": "stop"}), &meta("", Some(&team_stop))),
            Some("was idle · withdrew 2 · 1 job · jobs kept".to_string())
        );
    }

    #[test]
    fn b216a_p090_subagent_outcome_shows_state_and_duration() {
        // Seeded `SEED_SUBAGENT` ("desktop-app-review").
        let done_agent = SubagentSummary {
            conversation_id: 202,
            name: "desktop-app-review".into(),
            busy: false,
            asked_at: Some(1_700_000_000_000),
            answered_at: Some(1_700_000_014_200),
            ..SubagentSummary::default()
        };
        let failed_agent = SubagentSummary {
            conversation_id: 203,
            name: "linter".into(),
            busy: false,
            failed: true,
            asked_at: Some(1_700_000_000_000),
            answered_at: Some(1_700_000_065_000),
            ..SubagentSummary::default()
        };
        let working_agent = SubagentSummary {
            conversation_id: 204,
            name: "builder".into(),
            busy: true,
            asked_at: Some(1_700_000_000_000),
            answered_at: Some(1_700_000_010_000),
            ..SubagentSummary::default()
        };
        let agents = [done_agent, failed_agent, working_agent];

        let m = ResultDetails {
            text: "Spawned",
            subagents: &agents,
            ..ResultDetails::default()
        };
        assert_eq!(
            outcome_text(
                "subagent",
                &json!({"action": "spawn", "name": "desktop-app-review"}),
                &m,
            ),
            Some("done 14s".to_string())
        );

        let failed_out = compute_outcome(
            "subagent",
            &json!({"action": "send", "name": "linter"}),
            &m,
            StepStatus::Done,
        )
        .expect("failed subagent outcome");
        assert_eq!(failed_out.text, "failed 1m 05s");
        assert_eq!(failed_out.tone, OutcomeTone::Err);

        assert_eq!(
            outcome_text(
                "subagent",
                &json!({"action": "spawn", "name": "builder"}),
                &m,
            ),
            Some("working".to_string())
        );

        // Non-spawn/send actions (e.g., list) return None.
        assert_eq!(
            outcome_text(
                "subagent",
                &json!({"action": "list", "name": "desktop-app-review"}),
                &m,
            ),
            None
        );
    }

    #[test]
    fn b216a_p091_decision_lookup_and_formatting() {
        let mut decisions = HashMap::new();
        decisions.insert(
            "call-1".to_string(),
            ToolDecision {
                allow: true,
                by: "Tanner".into(),
                user_id: "u1".into(),
                at: 100,
                ask: false,
            },
        );
        decisions.insert(
            "call-2".to_string(),
            ToolDecision {
                allow: false,
                by: "Alex".into(),
                user_id: "u2".into(),
                at: 200,
                ask: false,
            },
        );
        decisions.insert(
            "call-ask".to_string(),
            ToolDecision {
                allow: true,
                by: "Tanner".into(),
                user_id: "u1".into(),
                at: 300,
                ask: true,
            },
        );
        decisions.insert(
            "cm-1/1".to_string(),
            ToolDecision {
                allow: true,
                by: "Tanner".into(),
                user_id: "u1".into(),
                at: 400,
                ask: false,
            },
        );
        decisions.insert(
            "cm-1/2".to_string(),
            ToolDecision {
                allow: false,
                by: "Sam".into(),
                user_id: "u3".into(),
                at: 500,
                ask: false,
            },
        );

        assert_eq!(
            format_decision_label(decision_of(&decisions, "call-1", "bash", false).unwrap()),
            "Allowed by Tanner"
        );
        assert_eq!(
            format_decision_label(decision_of(&decisions, "call-2", "bash", true).unwrap()),
            "Denied by Alex"
        );
        assert_eq!(
            format_decision_label(decision_of(&decisions, "call-ask", "ask", false).unwrap()),
            "Answered by Tanner"
        );
        assert_eq!(
            format_decision_label(decision_of(&decisions, "cm-1", "codemode", true).unwrap()),
            "Denied by Sam"
        );
        assert_eq!(
            format_decision_label(decision_of(&decisions, "cm-1", "codemode", false).unwrap()),
            "Allowed by Tanner"
        );
    }

    #[test]
    fn b216a_p090_unknown_tool_returns_none_and_stopped_is_detected() {
        assert_eq!(
            outcome_text(
                "background",
                &json!({"action": "start", "command": "echo hi"}),
                &meta("Started 000001.", None),
            ),
            None
        );

        let interrupted = ResultDetails {
            text: "<harness>\n[error] Tool bash was interrupted and may have partially run.\n</harness>",
            is_error: true,
            ..ResultDetails::default()
        };
        assert_eq!(
            outcome_text("bash", &json!({"command": "sleep 10"}), &interrupted),
            Some("cut off by a restart".to_string())
        );

        let aborted = ResultDetails {
            text: "Command aborted",
            is_error: true,
            ..ResultDetails::default()
        };
        assert_eq!(
            outcome_text("bash", &json!({"command": "sleep 10"}), &aborted),
            Some("stopped".to_string())
        );

        let approval = compute_outcome(
            "bash",
            &json!({"command": "rm -rf /tmp/x"}),
            &ResultDetails::default(),
            StepStatus::Approval { form: false },
        )
        .expect("approval outcome");
        assert_eq!(approval.text, "needs approval");
        assert_eq!(approval.tone, OutcomeTone::Warn);

        let ask_form = compute_outcome(
            "ask",
            &json!({}),
            &ResultDetails::default(),
            StepStatus::Approval { form: true },
        )
        .expect("ask form outcome");
        assert_eq!(ask_form.text, "needs an answer");
        assert_eq!(ask_form.tone, OutcomeTone::Warn);
    }
}
