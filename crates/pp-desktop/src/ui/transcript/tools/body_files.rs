
use pp_protocol::types::{ClientEntry, ConversationId};
use rune::{Cursor, El, TextStyle, col, el, rich, row, text};
use rune_kit::Kit;
use rune_kit::syntax::{Highlighter, SyntaxTheme, lang_for_path};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

use super::super::util::{
    MAX_TOOL_OUTPUT_BYTES, MAX_TOOL_OUTPUT_LINES, cap_output, extract_edit_diff_lines,
    looks_like_diff,
};
use super::super::wells::{render_ansi_well, render_diff_well};
use super::body::BodyStep;
use super::body_other::append_other_args;
use super::maybe_append_load_full;

/// Code blocks larger than this byte count stay plain (`COLOR_LIMIT` in `web/ui.js`).
const COLOR_LIMIT: usize = 200_000;

/// Code blocks longer than this many lines fold to their first lines (`LONG_CODE` in `web/ui.js`).
const LONG_CODE_LINES: usize = 40;

/// Number of leading lines shown while a long `write` code block is folded
/// (matches `.code.long:not(.open) pre { max-height: 22em }` at `1.6` line-height in `web/style.css`).
const FOLDED_PREVIEW_LINES: usize = 14;

/// Safety cap when an oversized `write` block is expanded.
const MAX_EXPANDED_WRITE_LINES: usize = 2_000;
const MAX_EXPANDED_WRITE_BYTES: usize = 200_000;

fn tool_path(args: &Value) -> Option<&str> {
    args.get("path")
        .or_else(|| args.get("file_path"))
        .or_else(|| args.get("file"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn write_content(args: &Value) -> Option<&str> {
    args.get("content")
        .or_else(|| args.get("text"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Resolves a Highlights language name from a tool file path, matching `web/highlight.js`
/// `langOf` for dotfiles and `Dockerfile.*` variants and delegating the rest to `rune_kit::syntax`.
fn lang_for_tool_path(path: &str) -> Option<&'static str> {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if base.is_empty() {
        return None;
    }
    if base.eq_ignore_ascii_case("dockerfile")
        || base
            .get(..11)
            .is_some_and(|p| p.eq_ignore_ascii_case("dockerfile."))
    {
        return Some("dockerfile");
    }
    if matches!(
        base.to_ascii_lowercase().as_str(),
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile"
    ) {
        return Some("bash");
    }
    lang_for_path(path)
}

/// Counts lines in a code block, ignoring a single trailing newline (`lineCount` in `web/ui.js`).
fn count_code_lines(code: &str) -> usize {
    let trimmed = code.strip_suffix('\n').unwrap_or(code);
    if trimmed.is_empty() {
        return 0;
    }
    trimmed.split('\n').count()
}

/// Returns the first `max_lines` lines of `code` without allocating.
fn take_first_lines(code: &str, max_lines: usize) -> &str {
    let mut seen = 0usize;
    for (idx, byte) in code.bytes().enumerate() {
        if byte == b'\n' {
            seen += 1;
            if seen == max_lines {
                return &code[..idx];
            }
        }
    }
    code
}

/// Highlights `code` using the same built-in `rune_kit::syntax` highlighter and `SyntaxTheme`
/// that `D:ui/markdown.rs` uses for Markdown code blocks.
fn build_highlighted_rich(code: &str, lang: Option<&str>, k: &Kit) -> El {
    if let Some(lang_name) = lang
        && code.len() <= COLOR_LIMIT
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

fn render_fold_toggle(
    key: String,
    fold_key: String,
    label: String,
    is_expanded: bool,
    header_compact: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut btn = row()
        .key(key.clone())
        .items_center()
        .justify_center()
        .cursor(Cursor::Pointer)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .hit()
        .role("button")
        .focusable(true)
        .press_on_return()
        .expanded(is_expanded)
        .label(label.clone())
        .on_press(move |st: &mut DesktopState| {
            if !st.app.expanded_tools.remove(&fold_key) {
                st.app.expanded_tools.insert(fold_key.clone());
            }
        });

    if header_compact {
        btn = btn
            .h(24.0)
            .min_w(24.0)
            .px(9.0)
            .radius(t.r_control)
            .child(
                text(label)
                    .key(format!("{key}-label"))
                    .font(k.ty.small_medium)
                    .color(t.muted),
            );
    } else {
        btn = btn
            .w_full()
            .min_w(0.0)
            .min_h(28.0)
            .px(10.0)
            .py(5.0)
            .fill(t.card)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(
                text(label)
                    .key(format!("{key}-label"))
                    .font(k.ty.small_medium)
                    .color(t.link)
                    .truncate()
                    .fluid(),
            );
    }

    btn
}

#[allow(clippy::too_many_arguments)]
fn render_highlighted_code_well(
    key: String,
    code: &str,
    lang: Option<&str>,
    show_header: bool,
    fold_state: Option<(String, usize, bool)>,
    hidden_lines: usize,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut box_el = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row);

    if show_header {
        let lang_label = lang.unwrap_or("text");
        let label_font = TextStyle {
            size: 12.0,
            weight: 600.0,
            line_height: 16.0,
            ..k.ty.mono
        };
        let mut head = row()
            .key(format!("{key}-head"))
            .w_full()
            .min_w(0.0)
            .h(30.0)
            .pl(10.0)
            .pr(6.0)
            .gap(8.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(
                text(lang_label)
                    .key(format!("{key}-lang"))
                    .font(label_font)
                    .color(t.muted)
                    .truncate()
                    .fluid(),
            )
            .child(el().key(format!("{key}-head-grow")).grow(1.0));

        if let Some((ref fold_key, _, true)) = fold_state {
            head = head.child(render_fold_toggle(
                format!("{key}-fold-top"),
                fold_key.clone(),
                "Fold".to_string(),
                true,
                true,
                k,
                t,
            ));
        }

        box_el = box_el.child(head);
    }

    let code_el = build_highlighted_rich(code, lang, k)
        .key(format!("{key}-code"))
        .font(k.ty.mono)
        .color(t.body)
        .by_line()
        .selectable(true)
        .selection_color(k.selection());

    let viewport = col()
        .key(format!("{key}-scroll"))
        .w_full()
        .min_w(0.0)
        .scroll_x()
        .child(
            col()
                .key(format!("{key}-txt"))
                .px(10.0)
                .py(8.0)
                .child(code_el),
        );

    box_el = box_el.child(viewport);

    if hidden_lines > 0 {
        box_el = box_el.child(
            el().key(format!("{key}-more"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden_lines} more lines omitted"))
                        .key(format!("{key}-more-txt"))
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    }

    if let Some((fold_key, total_lines, is_expanded)) = fold_state {
        let fold_label = if is_expanded {
            "Fold".to_string()
        } else {
            format!("Show all {total_lines} lines")
        };
        box_el = box_el.child(render_fold_toggle(
            format!("{key}-fold"),
            fold_key,
            fold_label,
            is_expanded,
            false,
            k,
            t,
        ));
    }

    box_el
}

fn render_plain_error_well(key: String, raw: &str, k: &Kit, t: &PocketTokens) -> El {
    let (capped, hidden_lines) = cap_output(raw, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);
    let mut box_el = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row)
        .child(
            col()
                .key(format!("{key}-txt"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .child(
                    text(capped)
                        .key(format!("{key}-err-txt"))
                        .font(k.ty.mono)
                        .color(t.err)
                        .flow()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );

    if hidden_lines > 0 {
        box_el = box_el.child(
            el().key(format!("{key}-more"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden_lines} more lines omitted"))
                        .key(format!("{key}-more-txt"))
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    }

    box_el
}

fn result_entry_is_error(
    s: &DesktopState,
    conv_id: ConversationId,
    result_id: Option<u64>,
) -> bool {
    result_id
        .and_then(|rid| s.app.rooms.get(&conv_id)?.entries.get(&rid))
        .is_some_and(|e| matches!(e, ClientEntry::ToolResult { is_error: true, .. }))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_render_files_body(
    s: &DesktopState,
    mut body: El,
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
    let is_error = result_entry_is_error(s, conv_id, result_id);

    // Standard `edit` / `patch`
    if matches!(lower, "edit" | "str_replace" | "patch" | "apply_patch") {
        let diff_lines = extract_edit_diff_lines(args, details, result_text);
        if !diff_lines.is_empty() {
            body = body.child(render_diff_well(
                format!("{pane_key}-tc-{stable_id}-diff"),
                &diff_lines,
                k,
                t,
            ));
            if !result_text.trim().is_empty() && !looks_like_diff(result_text) {
                body = body.child(
                    text(result_text.trim())
                        .key(format!("{pane_key}-tc-{stable_id}-edit-res"))
                        .font(k.ty.small)
                        .color(if is_error { t.err } else { t.muted })
                        .flow(),
                );
            }
            return BodyStep::Done(maybe_append_load_full(
                body,
                conv_id,
                entry_id,
                result_id,
                call_clipped,
                result_clipped,
                stable_id,
                pane_key,
                k,
                t,
            ));
        }
    }

    // Standard `write`: show `args.content` as a highlighted code block, folded past 40 lines.
    if lower == "write"
        && let Some(content) = write_content(args)
    {
        let lang = tool_path(args).and_then(lang_for_tool_path);
        let total_lines = count_code_lines(content);
        let foldable = total_lines > LONG_CODE_LINES;
        let fold_key = format!("write-open:{conv_id}:{stable_id}");
        let is_expanded = !foldable || s.app.expanded_tools.contains(&fold_key);

        let (shown_owned, hidden_lines) = if !is_expanded {
            (take_first_lines(content, FOLDED_PREVIEW_LINES).to_owned(), 0)
        } else if total_lines > MAX_EXPANDED_WRITE_LINES || content.len() > MAX_EXPANDED_WRITE_BYTES
        {
            cap_output(content, MAX_EXPANDED_WRITE_LINES, MAX_EXPANDED_WRITE_BYTES)
        } else {
            (content.to_owned(), 0)
        };

        let fold_state = foldable.then_some((fold_key, total_lines, is_expanded));
        body = body.child(render_highlighted_code_well(
            format!("{pane_key}-tc-{stable_id}-write"),
            &shown_owned,
            lang,
            true,
            fold_state,
            hidden_lines,
            k,
            t,
        ));

        if !result_text.trim().is_empty() {
            body = body.child(
                text(result_text.trim())
                    .key(format!("{pane_key}-tc-{stable_id}-write-res"))
                    .font(k.ty.small)
                    .color(if is_error { t.err } else { t.muted })
                    .flow(),
            );
        }

        return BodyStep::Done(maybe_append_load_full(
            body,
            conv_id,
            entry_id,
            result_id,
            call_clipped,
            result_clipped,
            stable_id,
            pane_key,
            k,
            t,
        ));
    }

    // Standard `read`: colour the file output by the extension of `args.path`.
    if matches!(lower, "read" | "view" | "cat" | "file_read") {
        body = append_other_args(body, lower, args, stable_id, pane_key, k, t);

        if !result_text.is_empty() {
            if result_text.contains('\x1b') {
                body = body.child(render_ansi_well(
                    format!("{pane_key}-tc-{stable_id}-ansi"),
                    result_text,
                    k,
                    t,
                ));
            } else if is_error {
                body = body.child(render_plain_error_well(
                    format!("{pane_key}-tc-{stable_id}-out"),
                    result_text,
                    k,
                    t,
                ));
            } else {
                let lang = tool_path(args).and_then(lang_for_tool_path);
                let (capped, hidden_lines) =
                    cap_output(result_text, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);
                body = body.child(render_highlighted_code_well(
                    format!("{pane_key}-tc-{stable_id}-out"),
                    &capped,
                    lang,
                    false,
                    None,
                    hidden_lines,
                    k,
                    t,
                ));
            }
        }

        return BodyStep::Done(maybe_append_load_full(
            body,
            conv_id,
            entry_id,
            result_id,
            call_clipped,
            result_clipped,
            stable_id,
            pane_key,
            k,
            t,
        ));
    }

    BodyStep::Continue(body)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use pp_protocol::types::{ClientBlock, ClientEntry};
    use pp_state::ThinkingMode;
    use rune::render::KIND_GLYPH;
    use rune::{ElementInfo, Env, Runtime};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;

    const RUST_5_LINES: &str = "/// Adds two numbers.\npub fn add(a: i32, b: i32) -> i32 {\n    let label = \"sum\";\n    a + b + label.len() as i32 + 42\n}";

    const TS_SAMPLE: &str = "// TypeScript greeting helper\nexport function greet(name: string, count: number = 42): string {\n    const prefix = \"Hello, \";\n    return `${prefix}${name} (#${count})`;\n}";

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn advance(rt: &mut Runtime<DesktopState>, start: f64, frames: usize) {
        for step in 0..frames {
            rt.frame(start + step as f64 * 0.25);
        }
    }

    fn press_at(rt: &mut Runtime<DesktopState>, x: f32, y: f32, now: f64) {
        rt.pointer_move(x, y);
        rt.frame(now);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        advance(rt, now + 0.1, 4);
    }

    fn room_with_tool(
        call_id: &str,
        tool_name: &str,
        args: serde_json::Value,
        result_text: &str,
        is_error: bool,
        open_card: bool,
    ) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.thinking_mode = ThinkingMode::Folded;
        st.app.fold_activity = false;

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        let conv = room.header.id;
        room.entries.clear();
        room.order.clear();
        room.history_entries.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();

        room.entries.insert(
            1,
            ClientEntry::Assistant {
                id: 1,
                blocks: vec![ClientBlock::ToolCall {
                    id: call_id.to_string(),
                    name: tool_name.to_string(),
                    args,
                    clipped: None,
                    partial: None,
                }],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(1_700_000_000_000),
                partial: None,
            },
        );
        room.entries.insert(
            2,
            ClientEntry::ToolResult {
                id: 2,
                call_id: call_id.to_string(),
                name: tool_name.to_string(),
                text: result_text.to_string(),
                is_error,
                at: Some(1_700_000_000_500),
                details: None,
                clipped: None,
                images: None,
                partial: None,
            },
        );
        room.order = vec![1, 2];
        room.entries_rev = room.entries_rev.wrapping_add(1);

        if open_card {
            st.app.expanded_tools.insert(format!("{conv}:{call_id}"));
        }
        st
    }

    fn find_element_with_text<'a>(
        els: &'a [ElementInfo],
        needle: &str,
    ) -> Option<&'a ElementInfo> {
        els.iter()
            .find(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn distinct_glyph_colors_in(rt: &Runtime<DesktopState>, rect: [f32; 4]) -> HashSet<(u8, u8, u8)> {
        let [x0, y0, w, h] = rect;
        let x1 = x0 + w;
        let y1 = y0 + h;
        let mut colors = HashSet::new();
        for inst in &rt.instances {
            if inst.params[1] != KIND_GLYPH || inst.fill[3] <= 0.01 {
                continue;
            }
            let cx = inst.rect[0] + inst.rect[2] * 0.5;
            let cy = inst.rect[1] + inst.rect[3] * 0.5;
            if cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1 {
                let r = (inst.fill[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                let g = (inst.fill[1].clamp(0.0, 1.0) * 255.0).round() as u8;
                let b = (inst.fill[2].clamp(0.0, 1.0) * 255.0).round() as u8;
                colors.insert((r, g, b));
            }
        }
        colors
    }

    fn make_rust_lines(count: usize) -> String {
        (1..=count)
            .map(|n| format!("pub fn line_{n}() -> usize {{ let v = {n}; v }} // line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn b216c_p094_write_5_line_rust_renders_lines_with_syntax_color_runs() {
        let st = room_with_tool(
            "c-write-5",
            "write",
            json!({ "path": "src/lib.rs", "content": RUST_5_LINES }),
            "Successfully wrote 128 bytes to src/lib.rs",
            false,
            true,
        );
        let rt = run(st, (900.0, 700.0));
        let els = rt.elements();

        let code_el = find_element_with_text(&els, "pub fn add(a: i32, b: i32) -> i32")
            .expect("write step body must render the written Rust content");
        let body_text = code_el.text.as_deref().unwrap_or("");
        for line in RUST_5_LINES.lines() {
            assert!(
                body_text.contains(line),
                "expected write body to contain line {line:?}, got:\n{body_text}"
            );
        }
        assert_eq!(
            body_text.lines().count(),
            5,
            "write body must have all 5 lines"
        );

        let colors = distinct_glyph_colors_in(&rt, code_el.visible);
        assert!(
            colors.len() >= 2,
            "expected at least 2 syntax colour runs in Rust write block, got {} ({colors:?})",
            colors.len()
        );

        assert!(
            find_element_with_text(&els, "Show all").is_none(),
            "5-line write must not show a fold control"
        );
        assert_no_horizontal_overflow(&rt, "", "b216c write 5-line Rust");
    }

    #[test]
    fn b216c_p094_write_200_lines_shows_fold_control_and_toggles() {
        let content = make_rust_lines(200);
        let st = room_with_tool(
            "c-write-200",
            "write",
            json!({ "path": "src/big.rs", "content": content }),
            "Successfully wrote src/big.rs",
            false,
            true,
        );
        let mut rt = run(st, (900.0, 700.0));
        let els = rt.elements();

        let fold_el = find_element_with_text(&els, "Show all 200 lines")
            .expect("200-line write must show a fold control");
        let code_el = find_element_with_text(&els, "pub fn line_1()")
            .expect("folded write must still show the opening lines");
        let folded_text = code_el.text.as_deref().unwrap_or("");
        assert!(
            !folded_text.contains("pub fn line_200()"),
            "folded 200-line write must hide trailing lines"
        );
        assert_no_horizontal_overflow(&rt, "", "b216c write 200-line folded");

        // Click the fold control to expand all 200 lines.
        let fold_rect = fold_el.rect;
        press_at(
            &mut rt,
            fold_rect[0] + fold_rect[2] * 0.5,
            fold_rect[1] + fold_rect[3] * 0.5,
            2.5,
        );
        let els_open = rt.elements();
        let code_open = find_element_with_text(&els_open, "pub fn line_200()")
            .expect("clicking Show all 200 lines must reveal line 200");
        assert!(
            code_open
                .text
                .as_deref()
                .is_some_and(|t| t.contains("pub fn line_1()")),
            "expanded write must keep opening lines too"
        );
        assert!(
            els_open
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Fold")),
            "expanded 200-line write must offer a Fold button"
        );

        // Click whichever Fold button is visible inside the viewport to collapse back.
        let visible_fold = els_open
            .iter()
            .find(|e| {
                !e.exiting
                    && e.visible[2] > 1.0
                    && e.visible[3] > 1.0
                    && e.key.as_deref().is_some_and(|k| {
                        k.ends_with("-write-fold-top") || k.ends_with("-write-fold")
                    })
            })
            .expect("expanded 200-line write must have a visible Fold button");
        press_at(
            &mut rt,
            visible_fold.visible[0] + visible_fold.visible[2] * 0.5,
            visible_fold.visible[1] + visible_fold.visible[3] * 0.5,
            5.0,
        );
        let els_refolded = rt.elements();
        assert!(
            find_element_with_text(&els_refolded, "Show all 200 lines").is_some(),
            "clicking Fold must collapse back to Show all 200 lines"
        );
        assert!(
            find_element_with_text(&els_refolded, "pub fn line_200()").is_none(),
            "re-folded write must hide line 200 again"
        );
    }

    #[test]
    fn b216c_lang_and_line_helpers_match_web_rules() {
        assert_eq!(super::lang_for_tool_path("src/main.rs"), Some("rust"));
        assert_eq!(super::lang_for_tool_path("x.ts"), Some("typescript"));
        assert_eq!(super::lang_for_tool_path("Dockerfile.prod"), Some("dockerfile"));
        assert_eq!(super::lang_for_tool_path("/home/u/.bashrc"), Some("bash"));
        assert_eq!(super::lang_for_tool_path("notes.txt"), None);
        assert_eq!(super::count_code_lines(""), 0);
        assert_eq!(super::count_code_lines("a\nb\nc\n"), 3);
        assert_eq!(super::count_code_lines("a\nb\nc"), 3);
        assert_eq!(super::take_first_lines("a\nb\nc\nd", 2), "a\nb");
    }

    #[test]
    fn b216c_p094_write_fold_threshold_matches_web_40_lines() {
        let st_40 = room_with_tool(
            "c-write-40",
            "write",
            json!({ "path": "src/forty.rs", "content": make_rust_lines(40) }),
            "ok",
            false,
            true,
        );
        let rt_40 = run(st_40, (900.0, 1200.0));
        assert!(
            find_element_with_text(&rt_40.elements(), "Show all").is_none(),
            "40-line write must not fold (web LONG_CODE = 40)"
        );

        let st_41 = room_with_tool(
            "c-write-41",
            "write",
            json!({ "path": "src/forty_one.rs", "content": make_rust_lines(41) }),
            "ok",
            false,
            true,
        );
        let rt_41 = run(st_41, (900.0, 1200.0));
        assert!(
            find_element_with_text(&rt_41.elements(), "Show all 41 lines").is_some(),
            "41-line write must fold (web LONG_CODE = 40)"
        );
    }

    #[test]
    fn b216c_x12_read_ts_has_syntax_color_runs_and_no_overflow() {
        let long_ts = format!(
            "{TS_SAMPLE}\nconst veryLongUrl = \"https://example.com/{}\";",
            "segment/".repeat(32)
        );
        let st = room_with_tool(
            "c-read-ts",
            "read",
            json!({ "path": "x.ts" }),
            &long_ts,
            false,
            true,
        );
        let rt = run(st, (900.0, 700.0));
        let els = rt.elements();

        let code_el = find_element_with_text(&els, "export function greet")
            .expect("read body must render the file contents");
        let colors = distinct_glyph_colors_in(&rt, code_el.visible);
        assert!(
            colors.len() >= 2,
            "expected at least 2 syntax colour runs in x.ts read output, got {} ({colors:?})",
            colors.len()
        );

        assert_no_horizontal_overflow(&rt, "", "b216c read x.ts at 900x700");
    }

    #[test]
    fn b216c_x12_read_error_stays_plain_without_overflow() {
        let st = room_with_tool(
            "c-read-err",
            "read",
            json!({ "path": "x.ts" }),
            "ENOENT: no such file or directory, open 'x.ts'",
            true,
            false, // errors are open by default
        );
        let rt = run(st, (900.0, 700.0));
        let els = rt.elements();

        let err_el = find_element_with_text(&els, "ENOENT:")
            .expect("failed read must still show its error message");
        let colors = distinct_glyph_colors_in(&rt, err_el.visible);
        assert_eq!(
            colors.len(),
            1,
            "failed read error text must stay a single error colour, got {colors:?}"
        );
        assert_no_horizontal_overflow(&rt, "", "b216c read error at 900x700");
    }

    #[test]
    fn b216c_write_long_line_scrolls_inside_block_without_overflow() {
        let long_line = format!(
            "pub const PATH: &str = \"/{}\";\npub fn ok() -> bool {{ true }}",
            "very_long_directory_segment/".repeat(16)
        );
        let st = room_with_tool(
            "c-write-long",
            "write",
            json!({ "path": "src/long.rs", "content": long_line }),
            &format!("Wrote /{}", "very_long_result_path_segment/".repeat(12)),
            false,
            true,
        );
        let rt = run(st, (900.0, 700.0));
        let els = rt.elements();

        assert!(
            els.iter().any(|e| {
                !e.exiting
                    && e.scroll_axes[0]
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.contains("c-write-long-write-scroll"))
            }),
            "write code block must sit inside a horizontal scroll container"
        );
        assert_no_horizontal_overflow(&rt, "", "b216c write long line at 900x700");
    }
}
