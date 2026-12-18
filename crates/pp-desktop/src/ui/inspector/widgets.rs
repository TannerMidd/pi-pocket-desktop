use pp_protocol::types::{
    ClientBlock, ClientEntry, SessionListItem,
};
use rune::{
    Color, El, Icon, col, el, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;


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
    let body = row()
        .px(8.5)
        .py(4.0)
        .min_w(24.0)
        .min_h(24.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .child(icons::svg(icon, 12.5, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn trailing_icon_small_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .px(8.5)
        .py(4.0)
        .min_w(24.0)
        .min_h(24.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .child(text(label).font(k.ty.small_medium).color(t.text))
        .child(icons::svg(icon, 12.0, t.muted).a11y_hidden());
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn icon_primary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .px(10.0)
        .py(5.0)
        .min_w(24.0)
        .min_h(24.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(icons::svg(icon, 12.5, t.brand_fill_ink).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn trailing_icon_primary_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .px(10.0)
        .py(5.0)
        .min_w(24.0)
        .min_h(24.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
        .child(icons::svg(icon, 12.5, t.brand_fill_ink).a11y_hidden());
    sheet_button(body, label, false, k, on_press)
}

pub(crate) fn compact_icon_action(
    key: String,
    icon: &'static Icon,
    fg: Color,
    hover_bg: Color,
    tooltip: &str,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .size(24.0, 24.0)
        .center()
        .radius(5.0)
        .hover_fill(hover_bg)
        .help(tooltip)
        .child(icons::svg(icon, 12.0, fg).a11y_hidden());
    sheet_button(body, tooltip, false, k, on_press)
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

/// A message to Pi as a tile shows it: who sent it, and its words without the app's wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MessageGist {
    pub source: Option<String>,
    pub text: String,
}

const ATTACHMENTS_HEADING: &str = "\n\nAttached files (saved on the server):\n";
const LINKED_OPEN: &str = "<linked-session-message>\n";
const LINKED_CLOSE: &str = "\n</linked-session-message>";
const FENCE_TAGS: [&str; 6] = [
    "<subagent-report>",
    "</subagent-report>",
    "<linked-session-message>",
    "</linked-session-message>",
    "<background-output>",
    "</background-output>",
];

/// The label of a `[via <label>] ` head at the start of `text`, and the text after it.
fn via_head(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("[via ")?;
    let close = rest.find("] ")?;
    let label = &rest[..close];
    if label.is_empty() || label.len() > 300 || label.contains('\n') || label.contains(']') {
        return None;
    }
    Some((label, &rest[close + 2..]))
}

/// The web's `messageGist` (`web/running-board.js`): `[scheduled] ` is "Scheduled"; a linked
/// session's message is "From a linked session" with the words inside its fence (the server cuts a
/// peek line at 2000 characters, so the closing tag can be gone); another `[via <label>] ` is
/// "Via <label>". Fence tags never show.
pub(crate) fn message_gist(message: &str) -> MessageGist {
    let whole = match message.rfind(ATTACHMENTS_HEADING) {
        Some(at) if message.rfind(LINKED_CLOSE).is_none_or(|close| at > close) => &message[..at],
        _ => message,
    };
    let mut rest = whole.trim();
    let mut source = None;
    if let Some(after) = rest.strip_prefix("[scheduled] ") {
        source = Some("Scheduled".to_string());
        rest = after;
    }
    if let Some((label, after)) = via_head(rest) {
        let linked = label
            .strip_prefix("linked session ")
            .is_some_and(|addr| !addr.is_empty() && !addr.chars().any(char::is_whitespace));
        if linked {
            source = Some("From a linked session".to_string());
            rest = match rest.find(LINKED_OPEN) {
                Some(open) => &rest[open + LINKED_OPEN.len()..],
                None => after,
            };
        } else {
            source = Some(format!("Via {label}"));
            rest = after;
        }
        if let Some(after) = rest.strip_prefix("[scheduled] ") {
            rest = after;
        }
    }
    let mut words = rest.to_string();
    for tag in FENCE_TAGS {
        words = words.replace(tag, "");
    }
    let text = strip_markdown_preview(&words);
    MessageGist {
        source,
        text: if text.is_empty() {
            "No words".to_string()
        } else {
            text
        },
    }
}

/// The words of one peek line for a tile, as (source in bold, words): a `user` line through
/// [`message_gist`], a tool call by its step label, a shell line as `$ command`.
pub(crate) fn peek_line_preview(val: &serde_json::Value) -> Option<(Option<String>, String)> {
    let field = |key: &str| val.get(key).and_then(|v| v.as_str()).map(str::trim);
    match field("kind") {
        Some("user") => {
            let gist = message_gist(field("text")?);
            let source = gist
                .source
                .or_else(|| field("from").filter(|f| !f.is_empty()).map(str::to_string));
            Some((source, gist.text))
        }
        Some("tool") => peek_tool_label(val).map(|label| (None, label)),
        Some("shell") => field("command")
            .filter(|c| !c.is_empty())
            .map(|c| (None, format!("$ {c}"))),
        Some("presented") => {
            let label = field("label").filter(|l| !l.is_empty())?;
            Some(match field("summary").filter(|s| !s.is_empty()) {
                Some(summary) => (Some(label.to_string()), summary.to_string()),
                None => (None, label.to_string()),
            })
        }
        _ => extract_json_line_preview(val).map(|text| (None, text)),
    }
}

/// The step label of a peek `tool` line: the transcript's tool label and its subject.
pub(crate) fn peek_tool_label(val: &serde_json::Value) -> Option<String> {
    let name = val.get("name").and_then(|v| v.as_str())?.trim();
    if name.is_empty() {
        return None;
    }
    let mut args = val.get("args").cloned().unwrap_or(serde_json::Value::Null);
    let arg = |key: &str| {
        args.get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    // `web/calls.js` `describeCall`: an artifact by its title, else its id (CH-02).
    if matches!(name, "artifact" | "artifact_inline") {
        return Some(match arg("title").or_else(|| arg("id")) {
            Some(subject) => format!("Artifact {}", truncate_chars(subject, 110)),
            None => "Artifact".to_string(),
        });
    }
    // A label never shows the body of a file or an edit, only what names it (CH-02).
    if let Some(map) = args.as_object_mut() {
        for key in ["content", "edits", "oldText", "newText", "old_text", "new_text"] {
            map.remove(key);
        }
    }
    let label = crate::ui::transcript::friendly_tool_label(name, &args);
    let subject = crate::ui::transcript::extract_tool_subject(name, &args);
    Some(if subject.trim().is_empty() {
        label
    } else {
        format!("{label} {subject}")
    })
}

#[cfg(test)]
mod t120_tests {
    use std::cell::Cell;

    use rune::{A11yAuditRule, Color, Cx, El, Env, Key, KeyEvent, Mods, PaintCommand, Runtime, col};

    use super::*;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    #[derive(Clone, Copy)]
    enum HelperCase {
        IconSmall,
        TrailingIconSmall,
        IconPrimary,
        TrailingIconPrimary,
        CompactIconAction,
    }

    thread_local! {
        static ACTIVE_CASE: Cell<(HelperCase, &'static str, &'static str)> =
            const { Cell::new((HelperCase::IconSmall, "", "")) };
        static ACTIVE_PRESSES: Cell<usize> = const { Cell::new(0) };
    }

    fn helper_case_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let t = k.ext::<PocketTokens>();
        let (case, key, expected_name) = ACTIVE_CASE.get();
        let on_press = |_: &mut DesktopState| {
            ACTIVE_PRESSES.with(|c| c.set(c.get() + 1));
        };
        let btn = match case {
            HelperCase::IconSmall => {
                icon_small_button(&icons::RELOAD, expected_name, &k, &t, on_press).key(key)
            }
            HelperCase::TrailingIconSmall => {
                trailing_icon_small_button(expected_name, &icons::ARROW_UP_RIGHT, &k, &t, on_press)
                    .key(key)
            }
            HelperCase::IconPrimary => {
                icon_primary_button(&icons::CHECK, expected_name, &k, &t, on_press).key(key)
            }
            HelperCase::TrailingIconPrimary => trailing_icon_primary_button(
                expected_name,
                &icons::ARROW_UP_RIGHT,
                &k,
                &t,
                on_press,
            )
            .key(key),
            HelperCase::CompactIconAction => compact_icon_action(
                key.to_string(),
                &icons::STOP,
                t.err,
                t.err_soft,
                expected_name,
                &k,
                on_press,
            ),
        };
        col().w_full().padding(16.0).child(btn)
    }

    #[inline(never)]
    fn check_helper_case(case: HelperCase, key: &'static str, expected_name: &'static str) {
        ACTIVE_CASE.set((case, key, expected_name));
        ACTIVE_PRESSES.set(0);
        let st = DesktopState::new_with_demo(None, None, true);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, helper_case_view, (480.0, 200.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-267: helper `{key}` must render"));
        assert_eq!(
            el.role, "button",
            "X-267: `{key}` must expose role button, got {:?}",
            el.role
        );
        assert!(el.focusable, "X-267: `{key}` must be a Tab stop");
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_name),
            "X-267: `{key}` accessible name {name:?} must start with {expected_name:?}"
        );
        assert!(
            el.rect[2] >= 24.0 && el.rect[3] >= 24.0,
            "X-267: `{key}` must be at least 24x24 pt, got {:.1}x{:.1}",
            el.rect[2],
            el.rect[3]
        );

        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                        | A11yAuditRule::SmallTarget
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-267: `{key}` must have zero a11y audit issues, got: {bad:#?}"
        );

        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(key),
            "X-267: Tab must focus `{key}`"
        );
        clock += 0.25;
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-267: focused `{key}` must paint the kit focus ring"
        );

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            ACTIVE_PRESSES.get(),
            1,
            "X-267: Return must activate `{key}`"
        );

        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            ACTIVE_PRESSES.get(),
            2,
            "X-267: Space must activate `{key}`"
        );
    }

    #[test]
    fn t120_x267_inspector_helpers_are_buttons() {
        let cases = [
            (HelperCase::IconSmall, "t120-icon-small", "Refresh"),
            (HelperCase::TrailingIconSmall, "t120-trailing-icon-small", "Running"),
            (HelperCase::IconPrimary, "t120-icon-primary", "Save notes"),
            (
                HelperCase::TrailingIconPrimary,
                "t120-trailing-icon-primary",
                "Open full board",
            ),
            (
                HelperCase::CompactIconAction,
                "t120-compact-icon-action",
                "Stop subagent",
            ),
        ];
        for (case, key, label) in cases {
            check_helper_case(case, key, label);
        }
    }
}

#[cfg(test)]
mod own2_tests {
    use serde_json::json;

    use super::{message_gist, peek_line_preview};

    #[test]
    fn own2_x353_message_gist_rules() {
        let g = message_gist(
            "[scheduled] [via linked session session-1] Message from linked session session-1.\n<linked-session-message>\nDo **this**.\n</linked-session-message>\n\nAttached files (saved on the server):\n- a.png",
        );
        assert_eq!(g.source.as_deref(), Some("From a linked session"));
        assert_eq!(g.text, "Do this.");

        let g = message_gist("[via PiP] [scheduled] Check it.");
        assert_eq!(g.source.as_deref(), Some("Via PiP"));
        assert_eq!(g.text, "Check it.");

        let g = message_gist("Plain words\n\nAttached files (saved on the server):\n- a.png");
        assert_eq!(g.source, None);
        assert_eq!(g.text, "Plain words");

        let g = message_gist("[via relay telegram] <background-output>\n</background-output>");
        assert_eq!(g.source.as_deref(), Some("Via relay telegram"));
        assert_eq!(g.text, "No words");

        let g = message_gist("[via linked session a b] text");
        assert_eq!(g.source.as_deref(), Some("Via linked session a b"));
    }

    #[test]
    fn own2_x353_peek_line_preview_kinds() {
        let user = json!({ "kind": "user", "text": "Hello", "from": "Jordan" });
        assert_eq!(
            peek_line_preview(&user),
            Some((Some("Jordan".to_string()), "Hello".to_string()))
        );
        let shell = json!({ "kind": "shell", "command": "ls -la", "status": "done" });
        assert_eq!(peek_line_preview(&shell), Some((None, "$ ls -la".to_string())));
        let tool = json!({ "kind": "tool", "name": "read", "args": { "path": "a.rs" }, "status": "done" });
        let (_, label) = peek_line_preview(&tool).expect("tool label");
        assert!(label.contains("a.rs"), "{label}");
        let legacy = json!({ "text": "Running cargo test" });
        assert_eq!(
            peek_line_preview(&legacy),
            Some((None, "Running cargo test".to_string()))
        );
    }
}

#[cfg(test)]
mod ch02_tests {
    use serde_json::json;

    use super::peek_tool_label;

    /// CH-02: a tool label never shows the body of an artifact, a file, or an edit.
    #[test]
    fn ch02_tool_label_never_shows_raw_content() {
        let artifact = json!({ "name": "artifact", "args": { "id": "flow", "title": "Server to Desktop Flow", "content": "<svg xmlns=\"http://www.w3.org/2000/svg\"/>" } });
        assert_eq!(
            peek_tool_label(&artifact).as_deref(),
            Some("Artifact Server to Desktop Flow")
        );
        let by_id = json!({ "name": "artifact_inline", "args": { "id": "chart", "content": "<html>" } });
        assert_eq!(peek_tool_label(&by_id).as_deref(), Some("Artifact chart"));
        let no_path = json!({ "name": "mystery", "args": { "content": "<svg/>", "edits": "x", "name": "plan" } });
        let label = peek_tool_label(&no_path).expect("label");
        assert!(!label.contains("<svg") && label.contains("plan"), "{label}");
    }
}
