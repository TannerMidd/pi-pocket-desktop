use std::borrow::Cow;

use pp_protocol::types::{ConversationId, PromptTemplate};
use pp_state::{RoomState, ThemeLook};
use rune::{
    Color, Cursor, El, Link, LinkPaint, PointerButton, Span, TextStyle, Tx, col, el, rich, row,
    text,
};
use rune_kit::syntax::{Highlighter, SyntaxTheme};
use rune_kit::{FocusRingMetrics, Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketPaletteSpec, PocketTheme, PocketTokens, color_u32, mix};
use crate::ui::icons;

use super::super::TranscriptMetrics;

/// Maximum byte length of a user fenced code block that receives full syntax highlighting.
const HIGHLIGHT_BYTE_LIMIT: usize = 120_000;

/// Resolved author label and color mark for a user message (`web/transcript-messages.js`).
#[derive(Clone, Debug, PartialEq)]
struct AuthorInfo<'a> {
    name: Option<&'a str>,
    color: Color,
}

/// Deterministic hash matching `web/avatar.js` `hashOf`.
fn hash_of(text: &str) -> u32 {
    let mut hash: u32 = 0;
    for unit in text.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(unit));
    }
    hash
}

/// Deterministic theme color per person matching `web/avatar.js` `personColor`.
fn person_color(id: &str, spec: &PocketPaletteSpec) -> Color {
    let colors = [
        color_u32(spec.blue),
        color_u32(spec.green),
        color_u32(spec.yellow),
        color_u32(spec.magenta),
        color_u32(spec.cyan),
        color_u32(spec.red),
        color_u32(spec.brand),
        color_u32(spec.fg_bright),
    ];
    colors[(hash_of(id) as usize) % colors.len()]
}

/// Avatar initials matching `web/avatar.js` `initials` (`"Jordan - Mac"` -> `"JM"`, `"alex"` -> `"AL"`).
fn author_initials(name: &str) -> String {
    let words: Vec<&str> = name
        .trim()
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.'))
        .filter(|w| !w.is_empty())
        .collect();
    let Some(first) = words.first() else {
        return "?".to_string();
    };
    let mut chars = first.chars();
    let c1 = chars.next().unwrap_or('?');
    let c2 = if words.len() > 1 {
        words[1].chars().next()
    } else {
        chars.next()
    };
    let mut out = String::new();
    for ch in c1.to_uppercase() {
        out.push(ch);
    }
    if let Some(second) = c2 {
        for ch in second.to_uppercase() {
            out.push(ch);
        }
    }
    out
}

fn lookup_user<'a>(s: &'a DesktopState, user_id: &str) -> Option<(&'a str, &'a str)> {
    if let Some(user) = s.app.users.iter().find(|u| u.id == user_id) {
        let name = user.name.trim();
        if !name.is_empty() {
            return Some((user.id.as_str(), name));
        }
    }
    if !s.app.user.id.is_empty() && s.app.user.id == user_id {
        let name = s.app.user.name.trim();
        if !name.is_empty() {
            return Some((s.app.user.id.as_str(), name));
        }
    }
    None
}

/// Resolves the author name and color mark from `room.authors[entry.id]`, falling back to
/// `entry.from` and `"Main agent"` in subagent rooms (`web/transcript-messages.js` `UserMessage`).
fn resolve_author<'a>(
    s: &'a DesktopState,
    room: &'a RoomState,
    id: u64,
    from: Option<&'a str>,
    spec: &PocketPaletteSpec,
    t: &PocketTokens,
) -> AuthorInfo<'a> {
    let author_id = room
        .authors
        .get(&id.to_string())
        .map(|v| v.trim())
        .filter(|v| !v.is_empty());
    let from_clean = from.map(str::trim).filter(|f| !f.is_empty());

    if let Some(aid) = author_id {
        let is_self = !s.app.user.id.is_empty() && aid == s.app.user.id;
        let color = if is_self {
            t.brand
        } else {
            person_color(aid, spec)
        };
        let name = lookup_user(s, aid)
            .map(|(_, n)| n)
            .or(from_clean)
            .unwrap_or("Someone");
        return AuthorInfo {
            name: Some(name),
            color,
        };
    }

    if let Some(f) = from_clean {
        if let Some((uid, uname)) = lookup_user(s, f) {
            let is_self = !s.app.user.id.is_empty() && uid == s.app.user.id;
            let color = if is_self {
                t.brand
            } else {
                person_color(uid, spec)
            };
            return AuthorInfo {
                name: Some(uname),
                color,
            };
        }
        return AuthorInfo {
            name: Some(f),
            color: t.muted,
        };
    }

    if room.header.kind == "subagent" {
        return AuthorInfo {
            name: Some("Main agent"),
            color: t.muted,
        };
    }

    AuthorInfo {
        name: None,
        color: t.brand,
    }
}

/// Leading skill chip extracted from `<skill name="..." location="...">...</skill>` or a leading
/// `/skill:name` / `/<known-skill>` prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SkillChip<'a> {
    name: &'a str,
    location: Option<&'a str>,
}

fn parse_xml_skill(body: &str) -> Option<(SkillChip<'_>, &str)> {
    let rest = body.strip_prefix("<skill name=\"")?;
    let (name, after_name) = rest.split_once("\" location=\"")?;
    if name.is_empty() || name.contains('\n') || name.contains('"') {
        return None;
    }
    let (location, after_loc) = after_name.split_once("\">\n")?;
    if location.is_empty() || location.contains('\n') || location.contains('"') {
        return None;
    }
    let close_idx = after_loc.find("\n</skill>")?;
    let after_close = &after_loc[close_idx + "\n</skill>".len()..];
    if after_close.is_empty() {
        return Some((
            SkillChip {
                name,
                location: Some(location),
            },
            "",
        ));
    }
    let req = after_close.strip_prefix("\n\n")?;
    Some((
        SkillChip {
            name,
            location: Some(location),
        },
        req,
    ))
}

fn split_leading_skill<'a>(
    body: &'a str,
    prompts: &[PromptTemplate],
) -> (Option<SkillChip<'a>>, &'a str) {
    if let Some((chip, rest)) = parse_xml_skill(body) {
        return (Some(chip), rest);
    }

    if let Some(after_prefix) = body.strip_prefix("/skill:") {
        let end = after_prefix
            .find(|c: char| c.is_whitespace())
            .unwrap_or(after_prefix.len());
        let name = &after_prefix[..end];
        if !name.is_empty() && !name.contains('/') {
            let rest = after_prefix[end..].trim_start_matches([' ', '\t', '\r', '\n']);
            return (
                Some(SkillChip {
                    name,
                    location: None,
                }),
                rest,
            );
        }
    }

    if let Some(after_slash) = body.strip_prefix('/') {
        let end = after_slash
            .find(|c: char| c.is_whitespace())
            .unwrap_or(after_slash.len());
        let token = &after_slash[..end];
        if !token.is_empty()
            && !token.contains('/')
            && prompts
                .iter()
                .any(|p| p.skill == Some(true) && p.name == token)
        {
            let rest = after_slash[end..].trim_start_matches([' ', '\t', '\r', '\n']);
            return (
                Some(SkillChip {
                    name: token,
                    location: None,
                }),
                rest,
            );
        }
    }

    (None, body)
}

/// Checks `/^```[\w+#.-]*[ \t]*$/` matching `web/quote-text.js` `FENCE_OPEN`.
fn fence_open_lang(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("```")?;
    let lang = rest.trim_end_matches([' ', '\t']);
    let valid = lang
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'#' | b'.' | b'-'));
    valid.then_some(lang)
}

/// Checks `/^```[ \t]*$/` matching `web/quote-text.js` `FENCE_CLOSE`.
fn is_fence_close(line: &str) -> bool {
    line.strip_prefix("```")
        .is_some_and(|rest| rest.bytes().all(|b| b == b' ' || b == b'\t'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum QuotePart {
    Text(String),
    Quote(String),
}

fn passage_of(block: &str) -> String {
    block
        .split('\n')
        .map(|line| {
            line.strip_prefix("> ")
                .or_else(|| line.strip_prefix('>'))
                .unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Splits `text` into alternating prose and quote blocks, matching `web/quote-text.js` `quoteParts`.
/// Lines starting with `>` inside a closed triple-backtick fence stay part of the text.
fn quote_parts(text: &str) -> Vec<QuotePart> {
    let normalized: Cow<'_, str> = if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    };
    let src = normalized.as_ref();

    let mut lines: Vec<(usize, usize, &str)> = Vec::new();
    let mut offset = 0usize;
    for raw in src.split('\n') {
        let end = offset + raw.len();
        lines.push((offset, end, raw));
        offset = end + 1;
    }

    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let mut closes: Option<usize> = None;
    let mut open: Option<(usize, usize)> = None;

    for (idx, &(start, end, line)) in lines.iter().enumerate() {
        if closes.is_none() && fence_open_lang(line).is_some() {
            closes = ((idx + 1)..lines.len()).find(|&later| is_fence_close(lines[later].2));
        }

        if let Some(close_idx) = closes {
            if let Some(block) = open.take() {
                blocks.push(block);
            }
            if idx == close_idx {
                closes = None;
            }
        } else if line.starts_with('>') {
            match open {
                Some((_, ref mut block_end)) => *block_end = end,
                None => open = Some((start, end)),
            }
        } else if let Some(block) = open.take() {
            blocks.push(block);
        }
    }
    if let Some(block) = open.take() {
        blocks.push(block);
    }

    if blocks.is_empty() {
        return vec![QuotePart::Text(src.to_string())];
    }

    let mut parts = Vec::new();
    let mut last = 0usize;

    let push_words = |parts: &mut Vec<QuotePart>, from: usize, until: usize| {
        let between = src[from..until].trim_matches('\n');
        if !between.trim().is_empty() {
            parts.push(QuotePart::Text(between.to_string()));
        }
    };

    for (start, end) in blocks {
        push_words(&mut parts, last, start);
        parts.push(QuotePart::Quote(passage_of(&src[start..end])));
        last = end;
    }
    push_words(&mut parts, last, src.len());

    parts
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TextBlock {
    Prose(String),
    CodeFence { lang: Option<String>, code: String },
}

/// Splits a non-quote text segment into prose chunks and closed fenced code blocks
/// (`web/transcript-messages.js` `CodedText`). Unclosed fences stay plain prose.
fn split_code_fences(text: &str) -> Vec<TextBlock> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut blocks = Vec::new();
    let mut prose_lines: Vec<&str> = Vec::new();
    let mut idx = 0usize;

    let flush_prose = |blocks: &mut Vec<TextBlock>, lines_buf: &mut Vec<&str>| {
        // Trim leading/trailing empty lines only when adjacent to a fence so prose around a fence
        // does not leave extra blank lines (matching `CodedText` newline absorption).
        while lines_buf.last().is_some_and(|l| l.is_empty()) && !blocks.is_empty() {
            lines_buf.pop();
        }
        if !lines_buf.is_empty() {
            let joined = lines_buf.join("\n");
            if !joined.is_empty() {
                blocks.push(TextBlock::Prose(joined));
            }
            lines_buf.clear();
        }
    };

    while idx < lines.len() {
        if let Some(lang) = fence_open_lang(lines[idx])
            && let Some(close_idx) =
                ((idx + 1)..lines.len()).find(|&later| is_fence_close(lines[later]))
        {
            // Drop a single blank separator line right before a fence.
            if prose_lines.last().is_some_and(|l| l.is_empty()) {
                prose_lines.pop();
            }
            flush_prose(&mut blocks, &mut prose_lines);
            let code = lines[(idx + 1)..close_idx].join("\n");
            blocks.push(TextBlock::CodeFence {
                lang: (!lang.is_empty()).then(|| lang.to_string()),
                code,
            });
            idx = close_idx + 1;
            // Drop a single blank separator line right after a fence.
            if idx < lines.len() && lines[idx].is_empty() {
                idx += 1;
            }
            continue;
        }
        prose_lines.push(lines[idx]);
        idx += 1;
    }

    if !prose_lines.is_empty() {
        let joined = prose_lines.join("\n");
        if !joined.is_empty() {
            blocks.push(TextBlock::Prose(joined));
        }
    }

    blocks
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InlinePart<'a> {
    Plain(&'a str),
    Code(&'a str),
    Mention { written: &'a str, path: &'a str },
}

/// Scans plain prose (outside code spans) for `@file` mentions matching
/// `web/transcript-messages.js` `MentionedText`, plus extensionless paths present in `room_files`.
fn push_mentions<'a>(
    plain: &'a str,
    start_at_boundary: bool,
    room_files: &[String],
    out: &mut Vec<InlinePart<'a>>,
) {
    let mut last = 0usize;
    let mut search_from = 0usize;

    while let Some(rel) = plain[search_from..].find('@') {
        let at = search_from + rel;
        let prev_ok = if at == 0 {
            start_at_boundary
        } else {
            plain[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{'))
        };
        if !prev_ok {
            search_from = at + 1;
            continue;
        }

        let after = &plain[at + 1..];
        if let Some(after_q) = after.strip_prefix('"') {
            if let Some(close) = after_q.find(['"', '\n'])
                && after_q.as_bytes()[close] == b'"'
                && close > 0
            {
                let path = &after_q[..close];
                let end = at + 1 + 1 + close + 1;
                if at > last {
                    out.push(InlinePart::Plain(&plain[last..at]));
                }
                out.push(InlinePart::Mention {
                    written: &plain[at..end],
                    path,
                });
                last = end;
                search_from = end;
                continue;
            }
            search_from = at + 1;
            continue;
        }

        let token_len = after
            .find(|c: char| c.is_whitespace() || c == '"')
            .unwrap_or(after.len());
        let raw_token = &after[..token_len];
        let path = raw_token.trim_end_matches(|c: char| {
            matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '\'' | '`'
            )
        });

        let looks_like_path = !path.is_empty()
            && (((path.contains('.') || path.contains('/')) && path.chars().any(|c| c != '.'))
                || room_files.iter().any(|f| f == path));

        if !looks_like_path {
            search_from = at + 1;
            continue;
        }

        let end = at + 1 + path.len();
        if at > last {
            out.push(InlinePart::Plain(&plain[last..at]));
        }
        out.push(InlinePart::Mention {
            written: &plain[at..end],
            path,
        });
        last = end;
        search_from = end;
    }

    if last < plain.len() {
        out.push(InlinePart::Plain(&plain[last..]));
    }
}

/// Parses inline backtick code spans and `@file` mentions in `prose`
/// (`web/transcript-messages.js` `CodedText` + `MentionedText`).
fn parse_inline<'a>(prose: &'a str, room_files: &[String]) -> Vec<InlinePart<'a>> {
    let bytes = prose.as_bytes();
    let mut parts = Vec::new();
    let mut last = 0usize;
    let mut i = 0usize;
    let mut plain_starts_at_boundary = true;

    while i < bytes.len() {
        if bytes[i] != b'`' {
            match prose[i..].find('`') {
                Some(rel) => i += rel,
                None => break,
            }
            continue;
        }

        let mut ticks = 0usize;
        while i + ticks < bytes.len() && bytes[i + ticks] == b'`' {
            ticks += 1;
        }

        let line_end = prose[i + ticks..]
            .find('\n')
            .map_or(bytes.len(), |rel| i + ticks + rel);

        let mut scan = i + ticks;
        let mut matched: Option<(usize, Option<&'a str>)> = None;
        while scan < line_end {
            if bytes[scan] == b'`' {
                let mut close_ticks = 0usize;
                while scan + close_ticks < line_end && bytes[scan + close_ticks] == b'`' {
                    close_ticks += 1;
                }
                if close_ticks == ticks && scan > i + ticks {
                    let raw = &prose[i + ticks..scan];
                    // Strip one leading and one trailing space when both are present and the
                    // span is not all spaces (CommonMark / web `CodedText`).
                    let inner = if raw.len() >= 3
                        && raw.starts_with(' ')
                        && raw.ends_with(' ')
                        && raw[1..raw.len() - 1].bytes().any(|b| b != b' ')
                    {
                        &raw[1..raw.len() - 1]
                    } else {
                        raw
                    };
                    let code = (!inner.trim().is_empty()).then_some(inner);
                    matched = Some((scan + close_ticks, code));
                    break;
                }
                scan += close_ticks;
            } else {
                scan += 1;
            }
        }

        if let Some((after_close, code_opt)) = matched {
            if let Some(code_text) = code_opt {
                if i > last {
                    push_mentions(
                        &prose[last..i],
                        plain_starts_at_boundary,
                        room_files,
                        &mut parts,
                    );
                }
                parts.push(InlinePart::Code(code_text));
                last = after_close;
                plain_starts_at_boundary = false;
            }
            i = after_close;
        } else {
            i += ticks;
        }
    }

    if last < prose.len() {
        push_mentions(
            &prose[last..],
            plain_starts_at_boundary,
            room_files,
            &mut parts,
        );
    }

    parts
}

fn kit_focus_ring(el: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, fr.offset)
}

fn build_highlighted_code(code: &str, lang: Option<&str>, k: &Kit) -> El {
    if let Some(lang_name) = lang
        && !lang_name.is_empty()
        && code.len() <= HIGHLIGHT_BYTE_LIMIT
    {
        let syn_theme = SyntaxTheme::from_kit(k);
        if !syn_theme.has_weights()
            && let Some(cspans) =
                Highlighter::builtin().shared_color_spans(Some(lang_name), code, &syn_theme, 0)
            && !cspans.is_empty()
        {
            return rich(code, Vec::new()).color_spans_shared(cspans);
        }
        let spans = Highlighter::builtin().shared_spans(Some(lang_name), code, &syn_theme, 0);
        if !spans.is_empty() {
            return El::rich_shared(code, spans);
        }
    }
    rich(code, Vec::new())
}

fn render_skill_chip(
    skill: &SkillChip<'_>,
    conv_id: ConversationId,
    pane_key: &str,
    entry_id: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let key = format!("{pane_key}-user-{entry_id}-skill");
    let pill = row()
        .key(key)
        .fluid()
        .min_w(24.0)
        .min_h(24.0)
        .items_center()
        .gap(5.0)
        .px(8.0)
        .py(3.0)
        .radius(t.r_pill)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.32))
        .child(icons::svg(&icons::SPARKLE, 11.5, t.brand).a11y_hidden())
        .child(
            text(skill.name)
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        );

    let chip = if let Some(location) = skill.location {
        let loc_owned = location.to_string();
        let content = kit_focus_ring(
            pill.hover_fill(t.brand.alpha(0.22))
                .cursor(Cursor::Pointer)
                .hit()
                .help(location.to_string()),
            k,
        );
        headless::Button::new(content)
            .label(format!("{}, open skill", skill.name))
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState| {
                st.open_file_in_viewer(conv_id, &loc_owned, None);
            })
            .build()
    } else {
        pill
    };

    row()
        .key(format!("{pane_key}-user-{entry_id}-skill-row"))
        .min_w(0.0)
        .child(chip)
}

#[allow(clippy::too_many_arguments)]
fn render_prose_chunk(
    prose: &str,
    conv_id: ConversationId,
    room_files: &[String],
    pane_key: &str,
    entry_id: u64,
    prose_idx: usize,
    mention_counter: &mut usize,
    body_font: TextStyle,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let parts = parse_inline(prose, room_files);
    let mut out_text = String::with_capacity(prose.len());
    let mut spans: Vec<Span> = Vec::new();
    let mut links: Vec<(Link, String)> = Vec::new();

    let code_bg = k.alpha(k.c.text_base, 0.09);
    let code_color = k.roles.code.unwrap_or(t.text);
    let code_size = (body_font.size * 0.88).max(11.0);

    for part in parts {
        match part {
            InlinePart::Plain(s) => out_text.push_str(s),
            InlinePart::Code(code) => {
                let start = out_text.len();
                out_text.push_str(code);
                let end = out_text.len();
                spans.push(
                    Span::new(start, end)
                        .mono()
                        .size(code_size)
                        .color(code_color)
                        .bg(code_bg, 2.5),
                );
            }
            InlinePart::Mention { written, path } => {
                let start = out_text.len();
                out_text.push_str(written);
                let end = out_text.len();
                spans.push(
                    Span::new(start, end)
                        .color(t.link)
                        .underline(t.link.alpha(0.55)),
                );
                let link_id = format!("{pane_key}-user-{entry_id}-mention-{}", *mention_counter);
                *mention_counter += 1;
                let link = Link::new(start..end, link_id)
                    .role("button")
                    .label(format!("Open {path}"))
                    .help(format!("Open {path}"))
                    .hover(
                        LinkPaint::new()
                            .color(t.link)
                            .underline(t.link)
                            .bg(t.brand_soft),
                    )
                    .pressed(
                        LinkPaint::new()
                            .color(t.link)
                            .underline(t.link)
                            .bg(t.brand_soft),
                    )
                    .focused(
                        LinkPaint::new()
                            .color(t.link)
                            .underline(t.link)
                            .ring(t.focus_ring, 2.0),
                    );
                links.push((link, path.to_string()));
            }
        }
    }

    let mut el = rich(out_text, spans)
        .key(format!("{pane_key}-user-{entry_id}-prose-{prose_idx}"))
        .font(body_font)
        .color(t.text)
        .flow()
        .selectable(true)
        .selection_color(k.selection());

    if !links.is_empty() {
        let mut targets: Vec<(String, String)> = Vec::with_capacity(links.len());
        for (link, path) in links {
            targets.push((link.id.clone(), path));
            el = el.link(link);
        }
        el = el.link_cursor(Cursor::Pointer).on_link(
            move |st: &mut DesktopState, link_id: &str, tx: &mut Tx| {
                if tx.button() == PointerButton::Middle {
                    return;
                }
                if let Some((_, path)) = targets.iter().find(|(id, _)| id == link_id) {
                    let (path, line) = crate::ui::markdown::split_line(path);
                    st.open_file_in_viewer(conv_id, path, line);
                }
            },
        );
    }

    el
}

#[allow(clippy::too_many_arguments)]
fn render_user_body_content(
    body: &str,
    room: &RoomState,
    pane_key: &str,
    entry_id: u64,
    body_font: TextStyle,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if body.is_empty() {
        return None;
    }

    let conv_id = room.header.id;
    let (skill, rest) = split_leading_skill(body, &room.prompts);

    let mut content = col()
        .key(format!("{pane_key}-user-{entry_id}-body"))
        .min_w(0.0)
        .gap(6.0);

    if let Some(ref chip) = skill {
        content = content.child(render_skill_chip(chip, conv_id, pane_key, entry_id, k, t));
    }

    if !rest.is_empty() {
        let mut quote_idx = 0usize;
        let mut fence_idx = 0usize;
        let mut prose_idx = 0usize;
        let mut mention_counter = 0usize;

        let code_font = TextStyle {
            size: (body_font.size * 0.88).max(11.0),
            line_height: (body_font.line_px() * 0.92).max(16.0),
            ..k.ty.mono
        };

        for part in quote_parts(rest) {
            match part {
                QuotePart::Quote(passage) => {
                    let q_key = format!("{pane_key}-user-{entry_id}-quote-{quote_idx}");
                    quote_idx += 1;
                    content = content.child(
                        col()
                            .key(q_key.clone())
                            .role("blockquote")
                            .min_w(0.0)
                            .pl(11.0)
                            .py(2.0)
                            .border_sides([0.0, 0.0, 0.0, 2.0], t.hair_strong)
                            .child(
                                text(passage)
                                    .key(format!("{q_key}-text"))
                                    .font(body_font)
                                    .color(t.muted)
                                    .flow()
                                    .selectable(true)
                                    .selection_color(k.selection()),
                            ),
                    );
                }
                QuotePart::Text(segment) => {
                    for chunk in split_code_fences(&segment) {
                        match chunk {
                            TextBlock::Prose(prose) => {
                                let p_el = render_prose_chunk(
                                    &prose,
                                    conv_id,
                                    &room.files,
                                    pane_key,
                                    entry_id,
                                    prose_idx,
                                    &mut mention_counter,
                                    body_font,
                                    k,
                                    t,
                                );
                                prose_idx += 1;
                                content = content.child(p_el);
                            }
                            TextBlock::CodeFence { lang, code } => {
                                let f_key = format!("{pane_key}-user-{entry_id}-fence-{fence_idx}");
                                fence_idx += 1;
                                let code_el = build_highlighted_code(&code, lang.as_deref(), k)
                                    .key(format!("{f_key}-code"))
                                    .font(code_font)
                                    .color(t.body)
                                    .by_line()
                                    .selectable(true)
                                    .selection_color(k.selection());
                                let well = col()
                                    .key(f_key.clone())
                                    .min_w(0.0)
                                    .radius(t.r_row)
                                    .fill(t.well)
                                    .border(1.0, t.hair)
                                    .clip_rounded(t.r_row)
                                    .child(
                                        col()
                                            .key(format!("{f_key}-scroll"))
                                            .min_w(0.0)
                                            .scroll_x()
                                            .child(
                                                col()
                                                    .key(format!("{f_key}-pad"))
                                                    .px(12.0)
                                                    .py(10.0)
                                                    .child(code_el),
                                            ),
                                    );
                                content = content.child(well);
                            }
                        }
                    }
                }
            }
        }
    }

    Some(content)
}

fn render_author_header(
    author: &str,
    color: Color,
    pane_key: &str,
    id: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let avatar = el()
        .key(format!("{pane_key}-user-{id}-avatar"))
        .size(20.0, 20.0)
        .center()
        .radius(t.r_pill)
        .fill(color.alpha(0.20))
        .child(
            text(author_initials(author))
                .font(TextStyle {
                    size: 9.5,
                    weight: 650.0,
                    line_height: 11.0,
                    ..k.ty.small_medium
                })
                .color(color),
        );

    row()
        .key(format!("{pane_key}-user-{id}-meta"))
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .child(avatar)
        .child(
            text(author)
                .key(format!("{pane_key}-user-{id}-author"))
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_user_look_body(
    s: &DesktopState,
    room: &RoomState,
    id: u64,
    body: &str,
    from: Option<&str>,
    pane_key: &str,
    metrics: TranscriptMetrics,
    entry_images_el: Option<El>,
    attachments: Option<El>,
    actions_row: El,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let spec = PocketTheme::from_state(s).spec;
    let author = resolve_author(s, room, id, from, &spec, t);

    match s.app.look {
        ThemeLook::Pocket => {
            let mut bubble = col()
                .key(format!("{pane_key}-user-{id}-card"))
                .max_w_frac(0.78)
                .min_w(0.0)
                .px(metrics.card_pad + 2.0)
                .py(metrics.card_pad - 2.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.card_raised)
                .border(1.0, t.hair);

            if let Some(name) = author.name {
                bubble = bubble.child(render_author_header(name, author.color, pane_key, id, k, t));
            }

            if let Some(body_el) =
                render_user_body_content(body, room, pane_key, id, k.ty.body, k, t)
            {
                bubble = bubble.child(body_el);
            }

            if let Some(imgs) = entry_images_el {
                bubble = bubble.child(imgs);
            }

            if let Some(strip) = attachments {
                bubble = bubble.child(strip);
            }

            col()
                .key(format!("{pane_key}-user-{id}"))
                .w_full()
                .min_w(0.0)
                .items_end()
                .gap(3.0)
                .child(bubble)
                .child(actions_row)
        }
        ThemeLook::Lantern => {
            let warm_tint = mix(t.pane, t.brand, if t.is_light { 0.065 } else { 0.06 });
            let editorial_font = k.ty.body.lh(k.ty.body.line_px() * 1.15);

            let mut block = col()
                .key(format!("{pane_key}-user-{id}"))
                .w_full()
                .min_w(0.0)
                .pl(16.0)
                .pr(14.0)
                .py(metrics.card_pad)
                .gap(6.0)
                .radius(t.r_row)
                .fill(warm_tint)
                .border_sides([0.0, 0.0, 0.0, 3.0], author.color);

            if let Some(name) = author.name {
                block = block.child(render_author_header(name, author.color, pane_key, id, k, t));
            }

            if let Some(body_el) =
                render_user_body_content(body, room, pane_key, id, editorial_font, k, t)
            {
                block = block.child(body_el);
            }

            if let Some(imgs) = entry_images_el {
                block = block.child(imgs);
            }

            if let Some(strip) = attachments {
                block = block.child(strip);
            }

            block.child(actions_row)
        }
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientEntry, PromptTemplate, UserSummary};
    use pp_state::{InspectorTab, ThemeLook};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use super::*;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;

    const START_MS: u64 = 1_700_000_000_000;

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn room_state(entries: Vec<ClientEntry>) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.inspector = InspectorTab::None;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.history_entries.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.authors.clear();
        room.clients = 1;
        room.presence.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        for entry in entries {
            let id = entry.id();
            room.entries.insert(id, entry);
            room.order.push(id);
        }
        room.entries_rev = room.entries_rev.wrapping_add(1);
        st
    }

    fn user_entry(id: u64, words: &str, from: Option<&str>) -> ClientEntry {
        ClientEntry::User {
            id,
            text: words.into(),
            images: 0,
            from: from.map(str::to_string),
            files: None,
            at: Some(START_MS + id * 1000),
            presentation: None,
        }
    }

    fn make_user(id: &str, name: &str, role: &str) -> UserSummary {
        UserSummary {
            id: id.into(),
            name: name.into(),
            role: role.into(),
            online: true,
            avatar: None,
            last_seen: None,
            sessions: None,
        }
    }

    fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn has_exact_text(rt: &Runtime<DesktopState>, exact: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(exact))
    }

    #[test]
    fn b218b_p062_user_entry_with_authors_record_shows_person_name_and_color() {
        for look in [ThemeLook::Pocket, ThemeLook::Lantern] {
            let mut st = room_state(vec![
                user_entry(1, "Solo message by self.", None),
                user_entry(2, "Message by Elena.", None),
                user_entry(3, "Unknown author id.", None),
                user_entry(4, "Fallback from field.", Some("Legacy Sender")),
            ]);
            st.app.look = look;
            st.app.user.id = "u-self".into();
            st.app.user.name = "Self Owner".into();
            st.app.users = vec![
                make_user("u-self", "Self Owner", "owner"),
                make_user("u-elena", "Elena Vance", "member"),
            ];
            let room = st.app.rooms.get_mut(&101).expect("room 101");
            room.authors.insert("1".into(), "u-self".into());
            room.authors.insert("2".into(), "u-elena".into());
            room.authors.insert("3".into(), "u-deleted-uuid".into());

            let rt = run(st, (1280.0, 1200.0));
            assert!(
                has_exact_text(&rt, "Self Owner"),
                "P-062 ({look:?}): self author from room.authors must display"
            );
            assert!(
                has_exact_text(&rt, "Elena Vance"),
                "P-062 ({look:?}): other author from room.authors must resolve to person name"
            );
            assert!(
                has_exact_text(&rt, "Someone"),
                "P-062 ({look:?}): unknown room.authors id must show Someone, not raw id"
            );
            assert!(
                !has_text(&rt, "u-deleted-uuid"),
                "P-062 ({look:?}): raw user id must not leak into transcript"
            );
            assert!(
                has_exact_text(&rt, "Legacy Sender"),
                "P-062 ({look:?}): entry.from fallback must still render"
            );
            let avatar_self = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-avatar"))
                .expect("P-062: self avatar circle must render");
            let avatar_elena = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-2-avatar"))
                .expect("P-062: Elena avatar circle must render");
            assert_ne!(
                avatar_self.fill, avatar_elena.fill,
                "P-062 ({look:?}): another person's avatar color must come from personColor"
            );
        }
    }

    #[test]
    fn b218b_p062_late_arriving_users_update_memoized_author_name() {
        let mut st = room_state(vec![user_entry(1, "Waiting for users list.", None)]);
        st.app.users.clear();
        st.app
            .rooms
            .get_mut(&101)
            .expect("room 101")
            .authors
            .insert("1".into(), "u-ada".into());

        let mut rt = run(st, (1280.0, 800.0));
        assert!(has_exact_text(&rt, "Someone"));

        rt.update(|s, _| {
            s.app.users.push(make_user("u-ada", "Ada Lovelace", "member"));
        });
        rt.frame(3.0);
        rt.frame(3.5);
        assert!(
            has_exact_text(&rt, "Ada Lovelace"),
            "P-062: memoized user row must update when users list loads"
        );
    }

    #[test]
    fn b218b_p063_quotes_render_as_blockquote_elements() {
        let st = room_state(vec![user_entry(
            1,
            "> First quoted line\n> Second quoted line\n\nMy reply underneath.\n\n```sh\n> not a quote inside fence\n```",
            None,
        )]);
        let rt = run(st, (1280.0, 900.0));
        let quotes: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.role == "blockquote")
            .collect();
        assert_eq!(
            quotes.len(),
            1,
            "P-063: `> …` quote must render as a blockquote element while `>` inside a code fence stays code"
        );
        assert!(
            has_text(&rt, "First quoted line\nSecond quoted line"),
            "P-063: blockquote should contain the stripped quote passage"
        );
        assert!(
            !has_text(&rt, "> First quoted line"),
            "P-063: raw `> ` prefix must not appear in rendered blockquote"
        );
        assert!(has_text(&rt, "My reply underneath."));
        assert!(
            has_text(&rt, "> not a quote inside fence"),
            "P-063: `>` inside closed code fence must stay intact"
        );
    }

    #[test]
    fn b218b_p064_code_spans_and_fences_render_and_keep_plain_markdown_text() {
        let st = room_state(vec![user_entry(
            1,
            "Run `cargo test` and ``a ` b`` now.\n\n```rust\nfn answer() -> u32 {\n    42\n}\n```\n\n# Not a heading and **not bold** and | a | b |",
            None,
        )]);
        let rt = run(st, (1280.0, 1000.0));
        assert!(
            !has_text(&rt, "`cargo test`"),
            "P-064: backticks around inline code span must be stripped and styled"
        );
        assert!(
            has_text(&rt, "cargo test"),
            "P-064: inline code content must be visible"
        );
        assert!(
            has_text(&rt, "a ` b"),
            "P-064: double-backtick inline code span must preserve inner backtick"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-fence-0")),
            "P-064: fenced code block must render as a dedicated code well"
        );
        assert!(
            has_text(&rt, "fn answer() -> u32"),
            "P-064: fenced code block content must render"
        );
        assert!(
            has_text(&rt, "# Not a heading and **not bold** and | a | b |"),
            "P-064: non-code Markdown syntax (headings, bold, tables) must stay plain text"
        );
    }

    #[test]
    fn b218b_p065_file_mention_is_button_and_opens_files_viewer() {
        let mut st = room_state(vec![user_entry(
            1,
            "Please check @src/main.rs:7, @\"docs/my file.md\", @Makefile and ask @alice about foo@bar.com and `@not/a/mention.rs`.",
            None,
        )]);
        st.app
            .rooms
            .get_mut(&101)
            .expect("room 101")
            .files
            .push("Makefile".into());
        let mut rt = run(st, (1280.0, 900.0));
        let pos = rt
            .find("primary-user-1-mention-0")
            .expect("P-065: @src/main.rs must render as a pressable mention button");
        assert!(
            rt.find("primary-user-1-mention-1").is_some(),
            "P-065: quoted @\"docs/my file.md\" must render as a pressable mention button"
        );
        assert!(
            rt.find("primary-user-1-mention-2").is_some(),
            "P-065: @Makefile present in room.files must render as a pressable mention button"
        );
        assert!(
            rt.find("primary-user-1-mention-3").is_none(),
            "P-065: @alice, foo@bar.com and `@not/a/mention.rs` must not become file mention buttons"
        );

        // Verify button role and accessible name in a11y tree.
        let a11y = rt.a11y_json();
        assert!(
            a11y.contains("Open src/main.rs"),
            "P-065: @src/main.rs mention must expose accessible name 'Open src/main.rs': {a11y}"
        );

        // Mouse click opens Files viewer and selects src/main.rs.
        rt.pointer_move(pos.0, pos.1);
        rt.frame(3.0);
        rt.pointer_down(pos.0, pos.1);
        rt.pointer_up(pos.0, pos.1);
        rt.frame(3.2);

        assert_eq!(
            rt.state.app.inspector,
            InspectorTab::Files,
            "P-065: pressing @src/main.rs must open the Files viewer"
        );
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/main.rs"),
            "P-065: pressing @src/main.rs must select src/main.rs in the Files viewer"
        );

        assert_eq!(rt.state.app.rooms[&101].selected_file_line, Some(7));

        // Quoted path click selects docs/my file.md (re-query after Files pane opens and shifts layout).
        let quoted_pos = rt
            .find("primary-user-1-mention-1")
            .expect("P-065: quoted mention stays findable after Files pane opens");
        rt.pointer_move(quoted_pos.0, quoted_pos.1);
        rt.frame(4.0);
        rt.pointer_down(quoted_pos.0, quoted_pos.1);
        rt.pointer_up(quoted_pos.0, quoted_pos.1);
        rt.frame(4.2);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("docs/my file.md"),
        );

        // Session file without extension selects Makefile.
        let makefile_pos = rt
            .find("primary-user-1-mention-2")
            .expect("P-065: Makefile mention stays findable");
        rt.pointer_move(makefile_pos.0, makefile_pos.1);
        rt.frame(5.0);
        rt.pointer_down(makefile_pos.0, makefile_pos.1);
        rt.pointer_up(makefile_pos.0, makefile_pos.1);
        rt.frame(5.2);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("Makefile"),
        );
    }

    #[test]
    fn b218b_p065_file_mention_activates_with_keyboard_return_and_space() {
        let mut st = room_state(vec![user_entry(1, "Inspect @src/main.rs please.", None)]);
        st.app.sidebar_folded = true;
        let mut rt = run(st, (1280.0, 900.0));
        let mention_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-mention-0"))
            .expect("P-065: @src/main.rs must appear as its own button element");
        assert_eq!(mention_el.role, "button");
        assert_eq!(
            mention_el.accessible_name.as_deref(),
            Some("Open src/main.rs")
        );
        assert_eq!(mention_el.text.as_deref(), Some("@src/main.rs"));
        assert!(
            mention_el.focusable,
            "P-065: @src/main.rs mention button must be keyboard focusable"
        );

        // Tab until the inline mention button receives focus, then press Return.
        let mut focused_mention = false;
        let mut visited: Vec<Option<String>> = Vec::new();
        let mut now = 3.0;
        for _ in 0..80 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            rt.frame(now);
            now += 0.1;
            visited.push(rt.presented_focus_key().map(str::to_string));
            if rt.elements().iter().any(|e| {
                !e.exiting
                    && e.focused
                    && e.focus_visible
                    && e.key.as_deref() == Some("primary-user-1-mention-0")
            }) {
                focused_mention = true;
                break;
            }
        }
        assert!(
            focused_mention,
            "P-065: Tab must reach the @src/main.rs mention button with visible focus; visited={visited:?}"
        );

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(now + 0.1);
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/main.rs")
        );

        // Close Files inspector and verify Space activates the focused mention button too.
        rt.update(|s, _| {
            s.app.inspector = InspectorTab::None;
            if let Some(room) = s.app.rooms.get_mut(&101) {
                room.selected_file_path = None;
            }
        });
        rt.frame(now + 0.2);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        rt.key_up(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        rt.frame(now + 0.3);
        assert_eq!(
            rt.state.app.inspector,
            InspectorTab::Files,
            "P-065: Space on focused @src/main.rs mention button must open Files viewer"
        );
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/main.rs")
        );
    }

    #[test]
    fn b218b_skill_chip_renders_at_start_of_user_message() {
        let mut st = room_state(vec![
            user_entry(1, "/skill:deploy Ship v2 to staging", None),
            user_entry(2, "/bench-render profile 200 turns", None),
            user_entry(3, "/etc/hosts is a path not a skill", None),
        ]);
        st.app.rooms.get_mut(&101).expect("room 101").prompts = vec![PromptTemplate {
            name: "bench-render".into(),
            description: "Profile render".into(),
            argument_hint: None,
            skill: Some(true),
        }];
        let rt = run(st, (1280.0, 1000.0));
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-skill")),
            "B2-18b: leading /skill:deploy must render as a skill chip"
        );
        assert!(has_exact_text(&rt, "deploy"));
        assert!(has_text(&rt, "Ship v2 to staging"));
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-2-skill")),
            "B2-18b: leading /bench-render matching room skill must render as a skill chip"
        );
        assert!(has_exact_text(&rt, "bench-render"));
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-3-skill")),
            "B2-18b: /etc/hosts must not be treated as a skill chip"
        );
    }

    #[test]
    fn b218b_narrow_viewport_has_no_horizontal_overflow() {
        let mut st = room_state(vec![user_entry(
            1,
            "/skill:super-long-skill-name-for-narrow-wrapping-check\n\
             > A very long quoted line with_an_unbroken_identifier_that_must_wrap_cleanly_inside_narrow_viewports\n\n\
             Check @crates/pp-desktop/src/ui/transcript/user/body.rs and `extremely_long_inline_code_token_for_wrapping_verification`.\n\n\
             ```rust\n\
             let very_long_line_that_must_scroll_horizontally_without_overflowing = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\";\n\
             ```",
            None,
        )]);
        st.app.users = vec![make_user(
            "u-long",
            "Maximilian Bartholomew Alexander Kensington-Smythe III",
            "member",
        )];
        st.app
            .rooms
            .get_mut(&101)
            .expect("room 101")
            .authors
            .insert("1".into(), "u-long".into());

        let rt = run(st, (390.0, 844.0));
        assert_no_horizontal_overflow(&rt, "primary-user-1", "B2-18b user message at 390x844");

        // Short Pocket bubble must stay compact instead of stretching to 78% width.
        let mut short_st = room_state(vec![user_entry(1, "Hi", None)]);
        short_st.app.look = ThemeLook::Pocket;
        let short_rt = run(short_st, (1280.0, 800.0));
        let card = crate::text_flow::check::rect_of(&short_rt, "primary-user-1-card");
        assert!(
            card[2] < 200.0,
            "Pocket short user bubble should hug its text, not stretch full width: {card:?}"
        );
    }

    #[test]
    fn b218b_parsers_cover_edge_cases() {
        assert_eq!(author_initials("Jordan - Mac"), "JM");
        assert_eq!(author_initials("alex"), "AL");
        assert_eq!(author_initials(""), "?");

        // Unclosed fence must not swallow quote lines or turn into a code fence.
        let unclosed = "```rust\n> quoted after unclosed fence";
        assert_eq!(
            quote_parts(unclosed),
            vec![
                QuotePart::Text("```rust".into()),
                QuotePart::Quote("quoted after unclosed fence".into()),
            ]
        );
        assert_eq!(
            split_code_fences("```rust\nunclosed code"),
            vec![TextBlock::Prose("```rust\nunclosed code".into())]
        );

        // Inline parser: whitespace-only code span stays plain; unclosed backtick stays plain.
        assert_eq!(
            parse_inline("keep ` ` and `ok` and `unclosed", &[]),
            vec![
                InlinePart::Plain("keep ` ` and "),
                InlinePart::Code("ok"),
                InlinePart::Plain(" and `unclosed"),
            ]
        );

        // XML skill parsing matches web `SKILL`.
        let xml = "<skill name=\"deploy\" location=\"/repo/skills/deploy/SKILL.md\">\nSteps\n</skill>\n\nShip now";
        assert_eq!(
            split_leading_skill(xml, &[]),
            (
                Some(SkillChip {
                    name: "deploy",
                    location: Some("/repo/skills/deploy/SKILL.md"),
                }),
                "Ship now",
            )
        );
    }

    fn dump_entry_layout(rt: &Runtime<DesktopState>, tag: &str) {
        let all = rt.elements();
        println!("=== T-87 headless 1280x800 layout ({tag}) ===");
        for e in &all {
            if e.exiting {
                continue;
            }
            let key = e.key.as_deref().unwrap_or("");
            let interesting = key.starts_with("primary-user-1")
                || key.starts_with("primary-agent-1")
                || key.starts_with("primary-agent-raw-1")
                || e.text.as_deref().is_some_and(|txt| {
                    txt.contains("demo-skill")
                        || txt.contains("pricing.ts")
                        || txt.contains("subtotalCents")
                        || txt.contains("Show raw")
                        || txt.contains("<skill")
                });
            if interesting {
                println!(
                    "  key={:?} role={:?} label={:?} help={:?} text={:?} rect=[{:.1}, {:.1}, {:.1}, {:.1}]",
                    e.key,
                    e.role,
                    e.accessible_name,
                    e.help,
                    e.text,
                    e.rect[0],
                    e.rect[1],
                    e.rect[2],
                    e.rect[3],
                );
            }
        }
    }

    #[test]
    fn t87_si01_skill_message_renders_user_bubble_with_chip_code_and_mention() {
        let skill_path = "/tmp/shop-web/.pi/skills/demo-skill/SKILL.md";
        let swi_msg = format!(
            "<skill name=\"demo-skill\" location=\"{skill_path}\">\n\
             References are relative to /tmp/shop-web/.pi/skills/demo-skill.\n\n\
             Review pricing carefully.\n\
             </skill>\n\n\
             Review @src/pricing.ts with `subtotalCents`"
        );
        let mut st = room_state(vec![user_entry(1, &swi_msg, None)]);
        st.app.look = ThemeLook::Pocket;
        st.app.user.id = "u-owner".into();
        st.app.user.name = "Owner".into();
        st.app.users = vec![make_user("u-owner", "Owner", "owner")];
        st.app
            .rooms
            .get_mut(&101)
            .expect("room 101")
            .authors
            .insert("1".into(), "u-owner".into());

        let mut rt = run(st, (1280.0, 800.0));
        dump_entry_layout(&rt, "SW-I skill message");

        // Must render as the person's bubble, never as an agent card with Show raw.
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-card")),
            "SI-01: skill message must render inside the user bubble card"
        );
        assert!(
            !rt.elements().iter().any(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("primary-agent-1"))
            }),
            "SI-01: skill message must not render as an agent card"
        );
        assert!(
            !has_text(&rt, "Show raw"),
            "SI-01: skill user bubble must not show agent card 'Show raw'"
        );
        assert!(
            !has_text(&rt, "<skill") && !has_text(&rt, "References are relative"),
            "SI-01: expanded skill XML wrapper must stay hidden"
        );

        // Author header is preserved.
        assert!(
            has_exact_text(&rt, "Owner"),
            "SI-01: author name 'Owner' must appear in the user bubble"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-avatar")),
            "SI-01: author avatar must appear in the user bubble"
        );

        // Skill chip shows skill name, location tooltip/help, and opens the skill file on click.
        let chip_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-skill"))
            .expect("SI-01: skill chip must render inside the user bubble");
        assert_eq!(chip_el.role, "button");
        assert_eq!(
            chip_el.accessible_name.as_deref(),
            Some("demo-skill, open skill")
        );
        assert_eq!(
            chip_el.help.as_deref(),
            Some(skill_path),
            "SI-01: skill chip tooltip/help must show the skill file location"
        );
        assert!(
            has_exact_text(&rt, "demo-skill"),
            "SI-01: skill chip must display the skill name 'demo-skill'"
        );

        // Request body parses inline code run and @file mention (no literal backticks).
        assert_eq!(
            parse_inline("Review @src/pricing.ts with `subtotalCents`", &[]),
            vec![
                InlinePart::Plain("Review "),
                InlinePart::Mention {
                    written: "@src/pricing.ts",
                    path: "src/pricing.ts",
                },
                InlinePart::Plain(" with "),
                InlinePart::Code("subtotalCents"),
            ]
        );
        assert!(
            !has_text(&rt, "`subtotalCents`"),
            "SI-01: inline code backticks must be formatted, not literal"
        );
        assert!(
            has_text(&rt, "subtotalCents"),
            "SI-01: inline code run 'subtotalCents' must render in the request body"
        );

        let mention_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-mention-0"))
            .expect("SI-01: @src/pricing.ts must render as a clickable mention button");
        assert_eq!(mention_el.role, "button");
        assert_eq!(
            mention_el.accessible_name.as_deref(),
            Some("Open src/pricing.ts")
        );
        assert_eq!(mention_el.text.as_deref(), Some("@src/pricing.ts"));

        assert_no_horizontal_overflow(&rt, "primary-user-1", "SI-01 skill bubble at 1280x800");

        // Pressing the skill chip opens the skill file in the Files viewer.
        let chip_pos = rt
            .find("primary-user-1-skill")
            .expect("skill chip hittable");
        rt.pointer_move(chip_pos.0, chip_pos.1);
        rt.frame(3.0);
        rt.pointer_down(chip_pos.0, chip_pos.1);
        rt.pointer_up(chip_pos.0, chip_pos.1);
        rt.frame(3.2);
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some(skill_path),
            "SI-01: pressing skill chip must open its location in Files"
        );

        // Pressing @src/pricing.ts opens src/pricing.ts in the Files viewer.
        let mention_pos = rt
            .find("primary-user-1-mention-0")
            .expect("mention button hittable");
        rt.pointer_move(mention_pos.0, mention_pos.1);
        rt.frame(4.0);
        rt.pointer_down(mention_pos.0, mention_pos.1);
        rt.pointer_up(mention_pos.0, mention_pos.1);
        rt.frame(4.2);
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/pricing.ts"),
            "SI-01: pressing @src/pricing.ts must open src/pricing.ts in Files"
        );
    }

    #[test]
    fn t87_si01_skill_without_request_shows_chip_only() {
        let skill_path = "/repo/skills/lint/SKILL.md";
        let bare_msg = format!(
            "<skill name=\"lint\" location=\"{skill_path}\">\n\
             References are relative to /repo/skills/lint.\n\n\
             Lint instructions.\n\
             </skill>"
        );
        let mut st = room_state(vec![user_entry(1, &bare_msg, None)]);
        st.app.look = ThemeLook::Pocket;
        st.app.user.id = "u-owner".into();
        st.app.user.name = "Owner".into();
        st.app.users = vec![make_user("u-owner", "Owner", "owner")];
        st.app
            .rooms
            .get_mut(&101)
            .expect("room 101")
            .authors
            .insert("1".into(), "u-owner".into());

        let rt = run(st, (1280.0, 800.0));
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-card")),
            "SI-01: bare skill message must render inside the user bubble"
        );
        assert!(
            !has_text(&rt, "Show raw"),
            "SI-01: bare skill message must not show agent card 'Show raw'"
        );
        assert!(
            !has_text(&rt, "Lint instructions.") && !has_text(&rt, "<skill"),
            "SI-01: expanded skill XML body must not leak"
        );
        let chip_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-skill"))
            .expect("SI-01: bare skill message must render the skill chip");
        assert_eq!(chip_el.role, "button");
        assert_eq!(chip_el.help.as_deref(), Some(skill_path));
        assert!(has_exact_text(&rt, "lint"));
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-prose-0")),
            "SI-01: skill message without a request must render the chip only (no prose block)"
        );
        assert_no_horizontal_overflow(&rt, "primary-user-1", "SI-01 bare skill bubble at 1280x800");
    }

    fn a11y23_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y23_has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: rune::Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && a11y23_color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn a11y23_check_skill_chip_activate(activate: rune::Key) {
        let skill_path = "/repo/skills/demo/SKILL.md";
        let skill_msg = format!(
            "<skill name=\"demo-skill\" location=\"{skill_path}\">\n\
             References are relative to /repo/skills/demo.\n\n\
             Follow these instructions.\n\
             </skill>\n\n\
             Review src/pricing.ts"
        );
        let mut st = room_state(vec![user_entry(1, &skill_msg, None)]);
        st.app.look = ThemeLook::Pocket;
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.0;

        let chip_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-skill"))
            .expect("X-320: skill chip must render");
        assert_eq!(chip_el.role, "button", "X-320: skill chip must be a button");
        assert!(chip_el.focusable, "X-320: skill chip must be focusable");
        assert!(
            chip_el.target[2] >= 24.0 && chip_el.target[3] >= 24.0,
            "X-320: skill chip hit target must be >= 24x24 pt, got {}x{}",
            chip_el.target[2],
            chip_el.target[3]
        );
        let name = chip_el
            .accessible_name
            .clone()
            .or(chip_el.label.clone())
            .unwrap_or_default();
        assert_eq!(
            name, "demo-skill, open skill",
            "X-320: skill chip name must be \"demo-skill, open skill\", got {name:?}"
        );
        assert!(
            name.starts_with("demo-skill"),
            "X-320: skill chip name {name:?} must start with visible text \"demo-skill\""
        );
        assert_eq!(
            chip_el.help.as_deref(),
            Some(skill_path),
            "X-320: skill chip help must keep the skill location"
        );

        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some("primary-user-1-skill")
                    && matches!(
                        i.rule,
                        rune::A11yAuditRule::UnnamedControl
                            | rune::A11yAuditRule::LabelInNameMismatch
                            | rune::A11yAuditRule::SmallTarget
                            | rune::A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-320: `primary-user-1-skill` must have zero a11y audit issues, got {bad:#?}"
        );

        // The decorative SPARKLE icon inside the skill chip must be hidden from a11y.
        let all = rt.elements();
        let row_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-skill-row"))
            .expect("X-320: skill chip row must render");
        let chip_imgs: Vec<_> = all
            .iter()
            .enumerate()
            .filter(|(idx, e)| {
                if e.exiting || (e.role != "image" && e.role != "img") {
                    return false;
                }
                let mut cur = Some(*idx);
                while let Some(i) = cur {
                    if i == row_idx {
                        return true;
                    }
                    cur = all[i].parent;
                }
                false
            })
            .map(|(_, e)| (e.key.clone(), e.path.clone(), e.role))
            .collect();
        assert!(
            chip_imgs.is_empty(),
            "X-320: SPARKLE icon inside skill chip must be a11y_hidden, got {chip_imgs:?}"
        );

        assert_no_horizontal_overflow(&rt, "primary-user-1", "A11Y-23 X-320 skill chip at 1280x800");

        let mut count = 0usize;
        let mut reached = false;
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            count = step;
            if rt.presented_focus_key() == Some("primary-user-1-skill") {
                reached = true;
                break;
            }
        }
        eprintln!("a11y23_x320 ({activate:?}): Tab presses to `primary-user-1-skill`: {count}");
        assert!(
            reached,
            "X-320: Tab must reach `primary-user-1-skill` within 400 steps (last focused = {:?})",
            rt.presented_focus_key()
        );
        clock += 0.05;
        assert!(
            a11y23_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-320: focused `primary-user-1-skill` must paint the kit focus ring"
        );

        rt.key(rune::KeyEvent {
            key: activate.clone(),
            mods: rune::Mods::NONE,
        });
        for _ in 0..3 {
            clock += 0.1;
            rt.frame(clock);
        }
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some(skill_path),
            "X-320: {activate:?} on skill chip must open its location in Files"
        );
    }

    #[inline(never)]
    fn a11y23_check_non_interactive_skill_chip() {
        let skill_msg = "/skill:local-only Hello";
        let mut st = room_state(vec![user_entry(1, skill_msg, None)]);
        st.app.look = ThemeLook::Pocket;

        let rt = run(st, (1280.0, 800.0));
        let chip_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-skill"))
            .expect("X-320: non-interactive skill chip must render");
        assert!(
            chip_el.target[2] >= 24.0 && chip_el.target[3] >= 24.0,
            "X-320: non-interactive skill chip must be >= 24x24 pt, got {}x{}",
            chip_el.target[2],
            chip_el.target[3]
        );
        let all = rt.elements();
        let row_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-skill-row"))
            .expect("X-320: non-interactive skill chip row must render");
        let chip_imgs: Vec<_> = all
            .iter()
            .enumerate()
            .filter(|(idx, e)| {
                if e.exiting || (e.role != "image" && e.role != "img") {
                    return false;
                }
                let mut cur = Some(*idx);
                while let Some(i) = cur {
                    if i == row_idx {
                        return true;
                    }
                    cur = all[i].parent;
                }
                false
            })
            .map(|(_, e)| (e.key.clone(), e.path.clone(), e.role))
            .collect();
        assert!(
            chip_imgs.is_empty(),
            "X-320: SPARKLE icon inside non-interactive skill chip must be a11y_hidden, got {chip_imgs:?}"
        );
        assert_no_horizontal_overflow(
            &rt,
            "primary-user-1",
            "A11Y-23 X-320 non-interactive skill chip at 1280x800",
        );
    }

    #[test]
    fn a11y23_x320_skill_chip_name_starts_with_visible_text() {
        a11y23_check_skill_chip_activate(rune::Key::Enter);
        a11y23_check_skill_chip_activate(rune::Key::Text(" ".into()));
        a11y23_check_non_interactive_skill_chip();
    }
}
