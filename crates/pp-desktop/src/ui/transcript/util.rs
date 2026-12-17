
use serde_json::Value;



pub(crate) const MAX_TOOL_OUTPUT_LINES: usize = 220;
pub(crate) const MAX_TOOL_OUTPUT_BYTES: usize = 28_000;
pub(crate) const MAX_DIFF_LINES: usize = 180;
pub(crate) const AGENT_CARD_PREVIEW_LINES: usize = 8;


pub(crate) fn extract_edit_diff_lines(
    args: &Value,
    details: Option<&Value>,
    result_text: &str,
) -> Vec<String> {
    if let Some(diff) = details
        .and_then(|d| d.get("diff"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return diff.lines().map(ToOwned::to_owned).collect();
    }

    let old_text = args
        .get("oldText")
        .or_else(|| args.get("old_text"))
        .or_else(|| args.get("old_str"))
        .or_else(|| args.get("old_string"))
        .and_then(Value::as_str);
    let new_text = args
        .get("newText")
        .or_else(|| args.get("new_text"))
        .or_else(|| args.get("new_str"))
        .or_else(|| args.get("new_string"))
        .and_then(Value::as_str);

    if old_text.is_some() || new_text.is_some() {
        let mut out = Vec::new();
        if let Some(old) = old_text {
            for line in old.lines() {
                out.push(format!("- {line}"));
            }
        }
        if let Some(new) = new_text {
            for line in new.lines() {
                out.push(format!("+ {line}"));
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    if looks_like_diff(result_text) {
        return result_text.lines().map(ToOwned::to_owned).collect();
    }

    Vec::new()
}

pub(crate) fn looks_like_diff(text: &str) -> bool {
    let mut plus = 0usize;
    let mut minus = 0usize;
    for line in text.lines().take(40) {
        if line.starts_with("@@ ") {
            return true;
        }
        if line.starts_with('+') && !line.starts_with("+++") {
            plus += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            minus += 1;
        }
    }
    plus > 0 && minus > 0
}

pub(crate) fn cap_output(raw: &str, max_lines: usize, max_bytes: usize) -> (String, usize) {
    let total_lines = raw.lines().count();
    let mut out = String::new();
    let mut kept = 0usize;

    for (idx, line) in raw.lines().enumerate() {
        if idx >= max_lines {
            break;
        }
        let extra = line.len() + usize::from(idx > 0);
        if !out.is_empty() && out.len() + extra > max_bytes {
            break;
        }
        if idx > 0 {
            out.push('\n');
        }
        if line.len() > max_bytes {
            out.push_str(&truncate_chars(line, 512));
        } else {
            out.push_str(line);
        }
        kept += 1;
    }

    (out, total_lines.saturating_sub(kept))
}

pub(crate) fn extract_quote_excerpt(md: &str) -> String {
    let mut lines = Vec::new();
    for line in md.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("```") {
            continue;
        }
        lines.push(trimmed);
        if lines.len() >= 3 {
            break;
        }
    }
    truncate_chars(&lines.join(" "), 220)
}

pub(crate) fn folder_basename(cwd: &str) -> &str {
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace")
}

pub(crate) fn format_clock_hm(ts: u64) -> String {
    let secs = if ts > 10_000_000_000 { ts / 1000 } else { ts };
    let tod = secs % 86_400;
    let h = tod / 3600;
    let m = (tod % 3600) / 60;
    format!("{h:02}:{m:02}")
}

pub(crate) fn format_duration_ms(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1_000.0)
    } else {
        let mins = ms / 60_000;
        let secs = (ms % 60_000) / 1_000;
        format!("{mins}m {secs}s")
    }
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        match chars.next() {
            Some(c) => out.push(c),
            None => return out,
        }
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
