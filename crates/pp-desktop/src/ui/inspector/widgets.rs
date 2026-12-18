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

