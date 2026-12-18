use pp_protocol::types::{
    ClientBlock, ClientEntry, SessionListItem,
};
use rune::{
    Color, Cursor, El, Icon, col, el, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;


// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub(crate) fn session_status_visual(sess: &SessionListItem, t: &PocketTokens) -> (Color, &'static str) {
    if sess.approval.is_some() {
        (t.warn, "Approval")
    } else if sess.is_failed() {
        (t.err, "Failed")
    } else if sess.waiting {
        (t.warn, "Waiting")
    } else if sess.busy {
        (t.ok, "Working")
    } else {
        (t.faint, "Idle")
    }
}

pub(crate) fn empty_state(title: &str, subtitle: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(24.0)
        .gap(6.0)
        .center()
        .child(text(title).font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .items_center()
                .child(text(subtitle).font(k.ty.small).color(t.muted).wrap()),
        )
}

pub(crate) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(6.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(crate) fn icon_small_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(8.5)
        .py(4.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 12.5, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(crate) fn trailing_icon_small_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(8.5)
        .py(4.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
        .child(icons::svg(icon, 12.0, t.muted))
}

pub(crate) fn icon_primary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 12.5, t.brand_fill_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
}

pub(crate) fn trailing_icon_primary_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
        .child(icons::svg(icon, 12.5, t.brand_fill_ink))
}

pub(crate) fn compact_icon_action(
    key: String,
    icon: &'static Icon,
    fg: Color,
    hover_bg: Color,
    tooltip: &str,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .size(22.0, 22.0)
        .center()
        .radius(5.0)
        .hover_fill(hover_bg)
        .cursor(Cursor::Pointer)
        .hit()
        .help(tooltip)
        .on_press(on_press)
        .child(icons::svg(icon, 12.0, fg))
}

/// Strips raw markdown syntax and collapses whitespace into a calm single-line plain preview.
pub(crate) fn strip_markdown_preview(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(256));
    let mut prev_space = true;

    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() || line.starts_with("```") {
            continue;
        }
        loop {
            let before = line;
            line = line.trim_start_matches('#').trim_start();
            line = line.trim_start_matches('>').trim_start();
            if let Some(rest) = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("+ "))
            {
                line = rest.trim_start();
            }
            if line == before {
                break;
            }
        }
        if line.is_empty() {
            continue;
        }
        if !cleaned.is_empty() && !prev_space {
            cleaned.push(' ');
            prev_space = true;
        }
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'['
                && let Some(cb) = line[i + 1..].find(']')
            {
                let after = i + 1 + cb + 1;
                if bytes.get(after) == Some(&b'(')
                    && let Some(cp) = line[after + 1..].find(')')
                {
                    let label = &line[i + 1..i + 1 + cb];
                    for ch in label.chars() {
                        if matches!(ch, '*' | '_' | '`' | '~') {
                            continue;
                        }
                        if ch.is_whitespace() {
                            if !prev_space {
                                cleaned.push(' ');
                                prev_space = true;
                            }
                        } else {
                            cleaned.push(ch);
                            prev_space = false;
                        }
                    }
                    i = after + 1 + cp + 1;
                    continue;
                }
            }
            if line[i..].starts_with("```") {
                i += 3;
                continue;
            }
            if line[i..].starts_with("**")
                || line[i..].starts_with("__")
                || line[i..].starts_with("~~")
            {
                i += 2;
                continue;
            }
            if bytes[i] == b'`' {
                i += 1;
                continue;
            }
            let Some(ch) = line[i..].chars().next() else {
                break;
            };
            let ch_len = ch.len_utf8();
            if ch == '*' {
                let left_ws = i == 0 || bytes[i - 1].is_ascii_whitespace();
                let right_ws = i + ch_len >= bytes.len()
                    || bytes[i + ch_len].is_ascii_whitespace()
                    || matches!(bytes[i + ch_len], b'.' | b',' | b':' | b';' | b')');
                if left_ws || right_ws {
                    i += ch_len;
                    continue;
                }
            }
            if ch.is_whitespace() {
                if !prev_space {
                    cleaned.push(' ');
                    prev_space = true;
                }
            } else {
                cleaned.push(ch);
                prev_space = false;
            }
            i += ch_len;
        }
        if cleaned.len() >= 180 {
            break;
        }
    }

    cleaned.trim().to_string()
}

pub(crate) fn split_path_parts(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((dir, name)) => (dir, name),
        None => ("", path),
    }
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub(crate) fn entry_excerpt(entry: &ClientEntry) -> String {
    match entry {
        ClientEntry::User { text, .. } => truncate_chars(text, 160),
        ClientEntry::Assistant { blocks, .. } => {
            for block in blocks {
                if let ClientBlock::Text { text } = block
                    && !text.trim().is_empty()
                {
                    return truncate_chars(text, 160);
                }
            }
            "Assistant response".to_string()
        }
        ClientEntry::Shell { command, .. } | ClientEntry::Command { command, .. } => {
            truncate_chars(&format!("$ {command}"), 140)
        }
        ClientEntry::Note { text, .. } | ClientEntry::TurnNote { text, .. } => {
            truncate_chars(text, 160)
        }
        ClientEntry::Compaction { summary, .. } => truncate_chars(summary, 160),
        ClientEntry::ToolResult { name, text, .. } => {
            truncate_chars(&format!("{name}: {text}"), 160)
        }
        ClientEntry::FromPi { title, .. } => truncate_chars(title, 160),
        ClientEntry::Reset { text, .. } => text
            .as_deref()
            .map(|s| truncate_chars(s, 140))
            .unwrap_or_else(|| "Context reset".to_string()),
        ClientEntry::Other { entry_kind, .. } => entry_kind
            .clone()
            .unwrap_or_else(|| "Transcript entry".to_string()),
    }
}

pub(crate) fn extract_json_line_preview(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    for key in ["text", "summary", "line", "message"] {
        if let Some(s) = val.get(key).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

