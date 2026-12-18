use pp_protocol::types::ConversationId;
use rune::{Cursor, El, LiveRegion, Tx, WakeKey, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::util::extract_edit_diff_lines;

/// Duration the step toolbar Copy button displays `"Copied"` after a press (T-27 pattern).
const STEP_COPY_SECS: f64 = 1.2;

/// Wake key for expiring the transient `"Copied"` label on a step toolbar button.
const STEP_COPY_WAKE_KEY: WakeKey = WakeKey::new(0x5354_4550_4350);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OpenFileAction {
    pub(super) path: String,
    pub(super) basename: String,
    pub(super) line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CopyAction {
    pub(super) slot: &'static str,
    pub(super) label: &'static str,
    pub(super) text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ToolbarSpec {
    pub(super) open_file: Option<OpenFileAction>,
    pub(super) command_copy: Option<CopyAction>,
    pub(super) output_copy: Option<CopyAction>,
}

impl ToolbarSpec {
    fn is_empty(&self) -> bool {
        self.open_file.is_none() && self.command_copy.is_none() && self.output_copy.is_none()
    }
}

fn tool_path(args: &Value) -> Option<&str> {
    args.get("path")
        .or_else(|| args.get("file_path"))
        .or_else(|| args.get("file"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn file_basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

/// Unwraps `<harness>...</harness>` and `<historical-transcript-evidence>...</historical-transcript-evidence>`
/// tags matching `web/transcript-activity.js:637-646`, leaving ordinary output unchanged.
fn clean_tool_output(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut s = raw.to_owned();

    // Trailing `(^|\n)<harness>([\s\S]*?)</harness>\s*$` -> before + note.trim()
    let trimmed_end = s.trim_end();
    if let Some(before_close) = trimmed_end.strip_suffix("</harness>")
        && let Some(open_pos) = before_close.rfind("<harness>")
        && (open_pos == 0 || before_close.as_bytes()[open_pos - 1] == b'\n')
    {
        let before = &before_close[..open_pos];
        let note = before_close[open_pos + "<harness>".len()..].trim();
        s = format!("{before}{note}");
    }

    // Leading `^<harness>\s*`
    if let Some(rest) = s.strip_prefix("<harness>") {
        s = rest.trim_start().to_owned();
    }

    // Leading `<historical-transcript-evidence ...>\n?`
    if let Some(rest) = s.strip_prefix("<historical-transcript-evidence")
        && let Some(gt) = rest.find('>')
    {
        let after = &rest[gt + 1..];
        s = after.strip_prefix('\n').unwrap_or(after).to_owned();
    }

    // Trailing `\n?</historical-transcript-evidence>\s*$`
    let trimmed_end = s.trim_end();
    if let Some(before_close) = trimmed_end.strip_suffix("</historical-transcript-evidence>") {
        s = before_close
            .strip_suffix('\n')
            .unwrap_or(before_close)
            .to_owned();
    }

    s
}

fn extract_edit_diff_text(args: &Value, details: Option<&Value>, output: &str) -> Option<String> {
    if let Some(diff) = details
        .and_then(|d| d.get("diff"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return Some(diff.to_owned());
    }

    let lines = extract_edit_diff_lines(args, details, output);
    if !lines.is_empty() {
        return Some(lines.join("\n"));
    }

    if let Some(edits) = args.get("edits").and_then(Value::as_array) {
        let mut chunks = Vec::new();
        for edit in edits {
            let old = edit
                .get("oldText")
                .or_else(|| edit.get("old_text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let new = edit
                .get("newText")
                .or_else(|| edit.get("new_text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if !old.is_empty() || !new.is_empty() {
                chunks.push(format!("- {old}\n+ {new}"));
            }
        }
        if !chunks.is_empty() {
            return Some(chunks.join("\n\n"));
        }
    }

    None
}

pub(super) fn build_toolbar_spec(
    lower: &str,
    args: &Value,
    details: Option<&Value>,
    result_text: &str,
    is_error: bool,
) -> ToolbarSpec {
    let is_read = matches!(lower, "read" | "view" | "cat" | "file_read");
    let is_write = lower == "write";
    let is_edit = matches!(lower, "edit" | "str_replace" | "patch" | "apply_patch");

    let open_file = if ((is_read && !is_error) || is_write || is_edit)
        && let Some(path) = tool_path(args)
    {
        let line = if is_read {
            args.get("offset")
                .and_then(Value::as_u64)
                .filter(|&n| n > 0)
                .and_then(|n| u32::try_from(n).ok())
        } else {
            None
        };
        Some(OpenFileAction {
            path: path.to_owned(),
            basename: file_basename(path).to_owned(),
            line,
        })
    } else {
        None
    };

    let command_copy = match lower {
        "bash" | "shell" | "sh" | "exec" | "terminal" => args
            .get("command")
            .or_else(|| args.get("cmd"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|text| CopyAction {
                slot: "cmd",
                label: "command",
                text: text.to_owned(),
            }),
        "codemode" => args
            .get("code")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|text| CopyAction {
                slot: "cmd",
                label: "code",
                text: text.to_owned(),
            }),
        "browser" => args
            .get("script")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|text| CopyAction {
                slot: "cmd",
                label: "script",
                text: text.to_owned(),
            }),
        _ => None,
    };

    let output = clean_tool_output(result_text);
    let output_copy = if is_edit {
        let diff_text = extract_edit_diff_text(args, details, &output);
        if !is_error && let Some(diff) = diff_text {
            Some(CopyAction {
                slot: "out",
                label: "diff",
                text: diff,
            })
        } else if !output.is_empty() {
            Some(CopyAction {
                slot: "out",
                label: "output",
                text: output,
            })
        } else {
            diff_text.map(|diff| CopyAction {
                slot: "out",
                label: "diff",
                text: diff,
            })
        }
    } else if is_write {
        let content = args
            .get("content")
            .or_else(|| args.get("text"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        if !is_error && let Some(text) = content {
            Some(CopyAction {
                slot: "out",
                label: "content",
                text: text.to_owned(),
            })
        } else if !output.is_empty() {
            Some(CopyAction {
                slot: "out",
                label: "output",
                text: output,
            })
        } else {
            content.map(|text| CopyAction {
                slot: "out",
                label: "content",
                text: text.to_owned(),
            })
        }
    } else if !output.is_empty() {
        Some(CopyAction {
            slot: "out",
            label: "output",
            text: output,
        })
    } else {
        None
    };

    ToolbarSpec {
        open_file,
        command_copy,
        output_copy,
    }
}

fn kit_focus_ring(content: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(content, fr.width, fr.offset)
}

fn is_step_copied(s: &DesktopState, copy_id: &str) -> bool {
    s.code_copied
        .as_ref()
        .is_some_and(|(id, until)| id == copy_id && s.now_secs < *until)
}

fn render_open_file_button(
    conv_id: ConversationId,
    stable_id: &str,
    action: OpenFileAction,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let visible_text = format!("Open {} →", action.basename);
    let accessible_name = if action.path == action.basename {
        visible_text.clone()
    } else {
        format!("{visible_text} ({})", action.path)
    };
    let open_path = action.path;
    let open_line = action.line;
    let btn_key = format!("{pane_key}-tc-{stable_id}-tb-open");

    let visual = kit_focus_ring(
        row()
            .key(btn_key.clone())
            .min_h(24.0)
            .min_w(24.0)
            .px(8.0)
            .py(3.0)
            .items_center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .cursor(Cursor::Pointer)
            .fluid()
            .help(open_path.clone())
            .hit()
            .child(
                text(visible_text)
                    .key(format!("{btn_key}-lbl"))
                    .font(k.ty.small_medium)
                    .color(t.link)
                    .truncate()
                    .fluid(),
            ),
        k,
    );

    headless::Button::new(visual)
        .label(accessible_name)
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState| {
            st.open_file_in_viewer(conv_id, &open_path, open_line);
        })
        .build()
}

fn render_copy_button(
    s: &DesktopState,
    conv_id: ConversationId,
    stable_id: &str,
    action: CopyAction,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let copy_id = format!("step:{conv_id}:{stable_id}:{}", action.slot);
    let copied = is_step_copied(s, &copy_id);
    let visible_text = if copied {
        "Copied".to_owned()
    } else {
        format!("Copy {}", action.label)
    };
    let accessible_name = if copied {
        format!("Copied {}", action.label)
    } else {
        format!("Copy {}", action.label)
    };
    let color = if copied { t.link } else { t.muted };
    let icon_glyph = if copied { &icons::CHECK } else { &icons::COPY };
    let btn_key = format!("{pane_key}-tc-{stable_id}-tb-copy-{}", action.slot);
    let payload = action.text;

    let visual = kit_focus_ring(
        row()
            .key(btn_key.clone())
            .min_h(24.0)
            .min_w(24.0)
            .px(8.0)
            .py(3.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .cursor(Cursor::Pointer)
            .help(format!("Copy {}", action.label))
            .hit()
            .child(
                icons::svg(icon_glyph, 12.0, color)
                    .key(format!("{btn_key}-ico"))
                    .a11y_hidden(),
            )
            .child(
                text(visible_text)
                    .key(format!("{btn_key}-lbl"))
                    .font(k.ty.small_medium)
                    .color(color),
            ),
        k,
    );

    headless::Button::new(visual)
        .label(accessible_name)
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            tx.copy(payload.clone());
            tx.announce("Copied", LiveRegion::Polite);
            let until = st.now_secs + STEP_COPY_SECS;
            st.code_copied = Some((copy_id.clone(), until));
            tx.wake_at_key(STEP_COPY_WAKE_KEY, until);
        })
        .build()
}

/// Renders the step action toolbar (`Open <name> →`, `Copy command/code/script/output/diff/content`)
/// at the top of an opened tool step body (P-092, P-093).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_step_toolbar(
    s: &DesktopState,
    conv_id: ConversationId,
    stable_id: &str,
    lower: &str,
    args: &Value,
    details: Option<&Value>,
    result_text: &str,
    is_error: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let spec = build_toolbar_spec(lower, args, details, result_text, is_error);
    if spec.is_empty() {
        return None;
    }

    let has_open = spec.open_file.is_some();
    let has_copy = spec.command_copy.is_some() || spec.output_copy.is_some();

    let mut bar = row()
        .key(format!("{pane_key}-tc-{stable_id}-toolbar"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .flex_wrap()
        .gaps(4.0, 8.0);

    if let Some(open) = spec.open_file {
        bar = bar.child(render_open_file_button(
            conv_id, stable_id, open, pane_key, k, t,
        ));
    }

    if has_open && has_copy {
        bar = bar.child(
            el().key(format!("{pane_key}-tc-{stable_id}-tb-grow"))
                .grow(1.0)
                .min_w(0.0),
        );
    }

    if let Some(cmd_copy) = spec.command_copy {
        bar = bar.child(render_copy_button(
            s, conv_id, stable_id, cmd_copy, pane_key, k, t,
        ));
    }

    if let Some(out_copy) = spec.output_copy {
        bar = bar.child(render_copy_button(
            s, conv_id, stable_id, out_copy, pane_key, k, t,
        ));
    }

    Some(bar)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientBlock, ClientEntry};
    use pp_state::{InspectorTab, ThinkingMode};
    use rune::{A11yAuditRule, Color, ElementInfo, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;

    use super::{build_toolbar_spec, clean_tool_output};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn press_at(rt: &mut Runtime<DesktopState>, x: f32, y: f32, now: f64) {
        rt.pointer_move(x, y);
        rt.frame(now);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for step in 0..3 {
            rt.frame(now + 0.05 + step as f64 * 0.05);
        }
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn room_with_tool(
        call_id: &str,
        tool_name: &str,
        args: serde_json::Value,
        result_text: &str,
        details: Option<serde_json::Value>,
        is_error: bool,
        open_card: bool,
    ) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.thinking_mode = ThinkingMode::Folded;
        st.app.fold_activity = false;
        st.app.inspector = InspectorTab::None;
        st.now_secs = 10.0;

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
        room.selected_file_path = None;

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
                details,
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

    fn find_by_key_suffix<'a>(els: &'a [ElementInfo], suffix: &str) -> Option<&'a ElementInfo> {
        els.iter()
            .find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.ends_with(suffix)))
    }

    fn find_by_text<'a>(els: &'a [ElementInfo], exact: &str) -> Option<&'a ElementInfo> {
        els.iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some(exact))
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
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

    #[test]
    fn b216b_p092_read_step_has_open_file_and_press_opens_viewer() {
        let st = room_with_tool(
            "c-read-open",
            "read",
            json!({ "path": "src/app.rs", "offset": 42 }),
            "pub fn run() {}",
            None,
            false,
            true,
        );
        let mut rt = run(st, (960.0, 700.0));
        let els = rt.elements();

        let open_text = find_by_text(&els, "Open app.rs →")
            .expect("opened read step must render 'Open app.rs →'");
        let open_btn = find_by_key_suffix(&els, "-tb-open")
            .expect("opened read step must have a keyed Open file button");
        assert_eq!(open_btn.role, "button");
        assert!(open_btn.focusable);
        assert_eq!(open_btn.help.as_deref(), Some("src/app.rs"));
        assert!(
            open_btn
                .accessible_name
                .as_deref()
                .or(open_btn.label.as_deref())
                .is_some_and(|n| n.contains("Open app.rs →")),
            "accessible name must include visible text: {open_btn:?}"
        );
        assert!(open_text.rect[2] > 1.0 && open_text.rect[3] > 1.0);
        assert_no_horizontal_overflow(&rt, "", "b216b read toolbar");

        let r = open_btn.visible;
        press_at(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5, 1.5);

        assert_eq!(
            rt.state.app.inspector,
            InspectorTab::Files,
            "pressing Open <name> → must open the Files viewer"
        );
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/app.rs"),
            "pressing Open <name> → must select the step's file path"
        );
    }

    #[test]
    fn b216b_p092_p093_write_edit_and_errored_read_toolbars() {
        // 1. Write step: Open new.rs → + Copy content
        let content = "pub const GREETING: &str = \"hello\";\n";
        let st_write = room_with_tool(
            "c-write-tb",
            "write",
            json!({ "path": "src/new.rs", "content": content }),
            "Successfully wrote 36 bytes to src/new.rs",
            None,
            false,
            true,
        );
        let mut rt_write = run(st_write, (960.0, 700.0));
        let board_write = rune::clipboard::memory();
        rt_write.use_clipboard(&board_write);

        let els_write = rt_write.elements();
        assert!(
            find_by_text(&els_write, "Open new.rs →").is_some(),
            "write step must show Open new.rs →"
        );
        assert!(
            find_by_text(&els_write, "Copy content").is_some(),
            "write step must show Copy content"
        );

        let copy_btn = find_by_key_suffix(&els_write, "-tb-copy-out")
            .expect("write step copy content button");
        press_at(
            &mut rt_write,
            copy_btn.visible[0] + copy_btn.visible[2] * 0.5,
            copy_btn.visible[1] + copy_btn.visible[3] * 0.5,
            1.5,
        );
        assert_eq!(board_write.text().as_deref().map(String::as_str), Some(content));
        assert!(
            find_by_text(&rt_write.elements(), "Copied").is_some(),
            "write Copy content must flip to Copied"
        );

        let open_rect = find_by_key_suffix(&rt_write.elements(), "-tb-open")
            .expect("write step open button")
            .visible;
        press_at(
            &mut rt_write,
            open_rect[0] + open_rect[2] * 0.5,
            open_rect[1] + open_rect[3] * 0.5,
            2.0,
        );
        assert_eq!(rt_write.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt_write.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/new.rs")
        );

        // 2. Edit step: Open lib.rs → + Copy diff
        let diff = "@@ -1,1 +1,1 @@\n-old();\n+new();";
        let st_edit = room_with_tool(
            "c-edit-tb",
            "edit",
            json!({ "path": "src/lib.rs", "oldText": "old();", "newText": "new();" }),
            "Edited src/lib.rs",
            Some(json!({ "diff": diff })),
            false,
            true,
        );
        let mut rt_edit = run(st_edit, (960.0, 700.0));
        let board_edit = rune::clipboard::memory();
        rt_edit.use_clipboard(&board_edit);

        let els_edit = rt_edit.elements();
        assert!(
            find_by_text(&els_edit, "Open lib.rs →").is_some(),
            "edit step must show Open lib.rs →"
        );
        assert!(
            find_by_text(&els_edit, "Copy diff").is_some(),
            "edit step must show Copy diff"
        );

        let diff_btn = find_by_key_suffix(&els_edit, "-tb-copy-out")
            .expect("edit step copy diff button");
        press_at(
            &mut rt_edit,
            diff_btn.visible[0] + diff_btn.visible[2] * 0.5,
            diff_btn.visible[1] + diff_btn.visible[3] * 0.5,
            1.5,
        );
        assert_eq!(board_edit.text().as_deref().map(String::as_str), Some(diff));
        assert!(
            find_by_text(&rt_edit.elements(), "Copied").is_some(),
            "edit Copy diff must flip to Copied"
        );

        let open_rect = find_by_key_suffix(&rt_edit.elements(), "-tb-open")
            .expect("edit step open button")
            .visible;
        press_at(
            &mut rt_edit,
            open_rect[0] + open_rect[2] * 0.5,
            open_rect[1] + open_rect[3] * 0.5,
            2.0,
        );
        assert_eq!(rt_edit.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt_edit.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/lib.rs")
        );

        // 3. Errored read step: hides Open file, keeps Copy output
        let st_err = room_with_tool(
            "c-read-err-tb",
            "read",
            json!({ "path": "src/missing.rs" }),
            "ENOENT: no such file",
            None,
            true,
            false, // errors open by default
        );
        let rt_err = run(st_err, (960.0, 700.0));
        let els_err = rt_err.elements();
        assert!(
            find_by_key_suffix(&els_err, "-tb-open").is_none(),
            "errored read must hide Open file button"
        );
        assert!(
            find_by_text(&els_err, "Copy output").is_some(),
            "errored read must still show Copy output"
        );
    }

    #[test]
    fn b216b_p093_bash_step_copy_puts_command_on_clipboard_and_shows_copied() {
        let cmd = "cargo test -p pp-desktop --lib";
        let out = "test result: ok. 42 passed";
        let st = room_with_tool(
            "c-bash-copy",
            "bash",
            json!({ "command": cmd }),
            out,
            None,
            false,
            true,
        );
        let mut rt = run(st, (960.0, 700.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        let els = rt.elements();
        let copy_cmd = find_by_key_suffix(&els, "-tb-copy-cmd")
            .expect("bash step must have Copy command button");
        assert!(find_by_text(&els, "Copy command").is_some());
        assert!(find_by_text(&els, "Copy output").is_some());
        assert_no_horizontal_overflow(&rt, "", "b216b bash toolbar");

        press_at(
            &mut rt,
            copy_cmd.visible[0] + copy_cmd.visible[2] * 0.5,
            copy_cmd.visible[1] + copy_cmd.visible[3] * 0.5,
            1.5,
        );

        assert_eq!(board.text().as_deref().map(String::as_str), Some(cmd));
        assert!(
            rt.state.app.notices.is_empty(),
            "step Copy must use transient label, not a notice"
        );
        let els_after = rt.elements();
        assert!(
            find_by_text(&els_after, "Copied").is_some(),
            "pressing Copy command must show 'Copied'"
        );
        assert!(
            find_by_text(&els_after, "Copy output").is_some(),
            "sibling Copy output button must stay 'Copy output'"
        );

        // Still "Copied" at +0.6 s.
        rt.update(|st, _| {
            st.now_secs = 10.6;
        });
        rt.frame(2.0);
        assert!(
            find_by_text(&rt.elements(), "Copied").is_some(),
            "'Copied' must persist for ~1 s"
        );

        // Expired at +1.3 s -> returns to "Copy command".
        rt.update(|st, _| {
            st.now_secs = 11.3;
            let expired = st.drain_events();
            assert!(expired, "drain_events must expire step Copied state");
        });
        rt.frame(2.5);
        let els_reverted = rt.elements();
        assert!(
            find_by_text(&els_reverted, "Copy command").is_some(),
            "Copy command label must return after expiry"
        );
        assert!(
            find_by_text(&els_reverted, "Copied").is_none(),
            "'Copied' must clear after expiry"
        );

        // Now press Copy output and verify clipboard gets output.
        let copy_out = find_by_key_suffix(&els_reverted, "-tb-copy-out")
            .expect("bash step must have Copy output button");
        press_at(
            &mut rt,
            copy_out.visible[0] + copy_out.visible[2] * 0.5,
            copy_out.visible[1] + copy_out.visible[3] * 0.5,
            3.0,
        );
        assert_eq!(board.text().as_deref().map(String::as_str), Some(out));
        assert!(find_by_text(&rt.elements(), "Copied").is_some());
    }

    #[test]
    fn b216b_p093_codemode_browser_and_other_steps_copy_labels() {
        // codemode: Copy code + Copy output
        let st_cm = room_with_tool(
            "c-cm-copy",
            "codemode",
            json!({ "code": "return 1 + 2;" }),
            "3",
            None,
            false,
            true,
        );
        let mut rt_cm = run(st_cm, (960.0, 700.0));
        let board_cm = rune::clipboard::memory();
        rt_cm.use_clipboard(&board_cm);
        let els_cm = rt_cm.elements();
        assert!(find_by_text(&els_cm, "Copy code").is_some());
        assert!(find_by_text(&els_cm, "Copy output").is_some());
        let cm_btn = find_by_key_suffix(&els_cm, "-tb-copy-cmd").expect("codemode Copy code");
        press_at(
            &mut rt_cm,
            cm_btn.visible[0] + cm_btn.visible[2] * 0.5,
            cm_btn.visible[1] + cm_btn.visible[3] * 0.5,
            1.5,
        );
        assert_eq!(
            board_cm.text().as_deref().map(String::as_str),
            Some("return 1 + 2;")
        );

        // browser: Copy script + Copy output
        let st_br = room_with_tool(
            "c-br-copy",
            "browser",
            json!({ "script": "await page.goto('https://example.com');" }),
            "loaded",
            None,
            false,
            true,
        );
        let mut rt_br = run(st_br, (960.0, 700.0));
        let board_br = rune::clipboard::memory();
        rt_br.use_clipboard(&board_br);
        let els_br = rt_br.elements();
        assert!(find_by_text(&els_br, "Copy script").is_some());
        assert!(find_by_text(&els_br, "Copy output").is_some());
        let br_btn = find_by_key_suffix(&els_br, "-tb-copy-cmd").expect("browser Copy script");
        press_at(
            &mut rt_br,
            br_btn.visible[0] + br_btn.visible[2] * 0.5,
            br_btn.visible[1] + br_btn.visible[3] * 0.5,
            1.5,
        );
        assert_eq!(
            board_br.text().as_deref().map(String::as_str),
            Some("await page.goto('https://example.com');")
        );

        // grep: Copy output only
        let st_gr = room_with_tool(
            "c-grep-copy",
            "grep",
            json!({ "pattern": "fn main" }),
            "src/main.rs:1:fn main() {}",
            None,
            false,
            true,
        );
        let rt_gr = run(st_gr, (960.0, 700.0));
        let els_gr = rt_gr.elements();
        assert!(find_by_key_suffix(&els_gr, "-tb-open").is_none());
        assert!(find_by_key_suffix(&els_gr, "-tb-copy-cmd").is_none());
        assert!(find_by_text(&els_gr, "Copy output").is_some());
    }

    #[test]
    fn b216b_p092_p093_toolbar_buttons_keyboard_focus_return_space_and_a11y() {
        let st = room_with_tool(
            "c-kb-read",
            "read",
            json!({ "path": "src/main.rs", "offset": 5 }),
            "fn main() {}",
            None,
            false,
            true,
        );
        let k_ref = build_kit_cached_for_state(&st);
        let focus_ring_color = k_ref.c.border_focus;

        let mut rt = run(st, (960.0, 700.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        let els = rt.elements();
        let open_key = find_by_key_suffix(&els, "-tb-open")
            .expect("open button")
            .key
            .clone()
            .expect("open key");
        let copy_key = find_by_key_suffix(&els, "-tb-copy-out")
            .expect("copy button")
            .key
            .clone()
            .expect("copy key");

        // Tab until we reach the Open button (verify keyboard reachability via Tab).
        let mut clock = 1.5;
        let mut reached_open = false;
        for _ in 0..80 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some(open_key.as_str()) {
                reached_open = true;
                break;
            }
        }
        assert!(
            reached_open,
            "Open file toolbar button must be reachable via Tab (last focus: {:?})",
            rt.presented_focus_key()
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "Tab-focused Open file button must paint the kit focus ring"
        );

        // Return activates Open file button.
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("src/main.rs")
        );

        // Tab to the Copy output button.
        let mut reached_copy = false;
        for _ in 0..10 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some(copy_key.as_str()) {
                reached_copy = true;
                break;
            }
        }
        assert!(
            reached_copy,
            "Copy output toolbar button must be reachable via Tab (last focus: {:?})",
            rt.presented_focus_key()
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "Tab-focused Copy button must paint the kit focus ring"
        );

        // Space activates Copy output button.
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("fn main() {}")
        );
        assert!(
            find_by_text(&rt.elements(), "Copied").is_some(),
            "Space on focused Copy button must show 'Copied'"
        );

        // Expire Copied, then verify Return also activates Copy output button.
        rt.update(|st, _| {
            st.now_secs = 12.0;
            st.drain_events();
        });
        rt.frame(clock + 0.1);
        board.set_text("");
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("fn main() {}")
        );
        assert!(
            find_by_text(&rt.elements(), "Copied").is_some(),
            "Return on focused Copy button must show 'Copied'"
        );

        // Accessibility audit: zero LabelInNameMismatch / UnnamedControl / FocusRoleMismatch on toolbar.
        let issues = rt.a11y_audit();
        let toolbar_bad: Vec<_> = issues
            .iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.contains("-tb-open") || k.contains("-tb-copy-"))
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::LabelInNameMismatch
                    )
            })
            .collect();
        assert!(
            toolbar_bad.is_empty(),
            "toolbar buttons must have zero a11y audit mismatches: {toolbar_bad:#?}"
        );
    }

    #[test]
    fn b216b_p092_p093_long_filename_and_narrow_width_never_overflow() {
        let long_name = format!(
            "deeply/nested/{}.rs",
            "very_long_module_file_name_segment".repeat(6)
        );
        let st_wide = room_with_tool(
            "c-long-name",
            "read",
            json!({ "path": long_name }),
            "pub fn ok() {}",
            None,
            false,
            true,
        );
        let rt_wide = run(st_wide, (900.0, 700.0));
        assert!(find_by_key_suffix(&rt_wide.elements(), "-tb-open").is_some());
        assert!(find_by_key_suffix(&rt_wide.elements(), "-tb-copy-out").is_some());
        assert_no_horizontal_overflow(&rt_wide, "", "b216b long filename at 900x700");

        let mut st_narrow = room_with_tool(
            "c-long-name-narrow",
            "read",
            json!({ "path": long_name }),
            "pub fn ok() {}",
            None,
            false,
            true,
        );
        st_narrow.app.sidebar_folded = true;
        let rt_narrow = run(st_narrow, (420.0, 700.0));
        assert!(find_by_key_suffix(&rt_narrow.elements(), "-tb-open").is_some());
        assert!(find_by_key_suffix(&rt_narrow.elements(), "-tb-copy-out").is_some());
        assert_no_horizontal_overflow(&rt_narrow, "", "b216b long filename at 420x700");
    }

    #[test]
    fn b216b_spec_and_clean_output_helpers() {
        assert_eq!(clean_tool_output("plain text"), "plain text");
        assert_eq!(
            clean_tool_output("hello\n<harness>\nnote here\n</harness>\n"),
            "hello\nnote here"
        );
        assert_eq!(
            clean_tool_output(
                "<historical-transcript-evidence id=\"1\">\nline 1\n</historical-transcript-evidence>\n"
            ),
            "line 1"
        );

        let empty = build_toolbar_spec("unknown", &json!({}), None, "", false);
        assert!(empty.is_empty());

        let read_spec = build_toolbar_spec(
            "read",
            &json!({ "path": "a/b/c.ts", "offset": 15 }),
            None,
            "export const x = 1;",
            false,
        );
        assert_eq!(
            read_spec.open_file.as_ref().map(|o| (&o.basename[..], o.line)),
            Some(("c.ts", Some(15)))
        );
        assert_eq!(
            read_spec.output_copy.as_ref().map(|c| c.label),
            Some("output")
        );
    }
}
