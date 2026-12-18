
use pp_protocol::types::ConversationId;
use pp_state::ThinkingMode;
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;

use super::super::util::truncate_chars;

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_thinking_item(
    s: &DesktopState,
    conv_id: ConversationId,
    thought_id: String,
    thought: &str,
    redacted: bool,
    partial: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let default_open = s.app.thinking_mode == ThinkingMode::Open;
    render_thinking_line(
        s,
        conv_id,
        thought_id,
        thought,
        redacted,
        partial,
        default_open,
        None,
        pane_key,
        k,
        t,
    )
}

/// A Thought's line, which opens to its words. `default_open`: it shows its words before a
/// click; `time`: an element at its right end (a lone Thought's group time, X-129).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_thinking_line(
    s: &DesktopState,
    conv_id: ConversationId,
    thought_id: String,
    thought: &str,
    redacted: bool,
    partial: bool,
    default_open: bool,
    time: Option<El>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if s.app.thinking_mode == ThinkingMode::Off {
        return None;
    }

    let trimmed = thought.trim();
    if trimmed.is_empty() && !redacted && !partial {
        return None;
    }

    let toggle_key = format!("{conv_id}:{thought_id}");
    let is_open = default_open ^ s.app.expanded_thoughts.contains(&toggle_key);

    let preview = if redacted {
        String::new()
    } else {
        let first_line = trimmed.lines().next().unwrap_or("");
        truncate_chars(first_line, 96)
    };

    let header_label = if partial {
        "Thinking"
    } else if redacted {
        "Thought (redacted)"
    } else {
        "Thought"
    };
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    let toggle_press = toggle_key.clone();
    let mut hdr = row()
        .key(format!("{pane_key}-{thought_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .min_h(26.0)
        .items_center()
        .gap(6.0)
        .px(6.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .role("button")
        .focusable(true)
        .press_on_return()
        .expanded(is_open)
        .label(header_label)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_thoughts.remove(&toggle_press) {
                state.app.expanded_thoughts.insert(toggle_press.clone());
            }
        })
        .child(
            icons::svg(chevron_icon, 12.0, t.muted).key(format!("{pane_key}-{thought_id}-mark")),
        )
        .child(
            text(header_label)
                .key(format!("{pane_key}-{thought_id}-label"))
                .font(k.ty.small_medium)
                .color(t.muted),
        );

    if !is_open && !preview.is_empty() {
        hdr = hdr.child(
            text(preview)
                .key(format!("{pane_key}-{thought_id}-preview"))
                .font(k.ty.small.italic())
                .color(t.faint)
                .grow(1.0)
                .fluid()
                .truncate()
                .a11y_hidden(),
        );
    } else {
        hdr = hdr.child(
            el().key(format!("{pane_key}-{thought_id}-subject"))
                .grow(1.0)
                .min_w(0.0),
        );
    }
    if let Some(time) = time {
        hdr = hdr.child(time);
    }

    let mut container = col()
        .key(format!("{pane_key}-{thought_id}"))
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(hdr);

    if is_open {
        let body_text = if redacted {
            "Reasoning content was redacted by the model provider."
        } else if trimmed.is_empty() {
            "…"
        } else {
            trimmed
        };
        container = container.child(
            col().key(format!("{pane_key}-{thought_id}-body"))
                .w_full()
                .min_w(0.0)
                .px(11.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(mix(t.pane, t.well, 0.65))
                .border(1.0, t.hair)
                .child(
                    text(body_text)
                        .key(format!("{pane_key}-{thought_id}-body-txt"))
                        .font(k.ty.ui.italic())
                        .color(t.muted)
                        .flow()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    Some(container)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientBlock, ClientEntry};
    use pp_state::ThinkingMode;
    use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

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

    fn find_by_key(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn press_at(rt: &mut Runtime<DesktopState>, x: f32, y: f32, now: f64) {
        rt.pointer_move(x, y);
        rt.frame(now);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        advance(rt, now + 0.1, 4);
    }

    fn room_with_entries(entries: Vec<ClientEntry>) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.thinking_mode = ThinkingMode::Folded;
        st.app.fold_activity = false;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.history_entries.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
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

    fn standalone_thought_state(thought: &str, redacted: bool, partial: bool) -> DesktopState {
        room_with_entries(vec![ClientEntry::Assistant {
            id: 1,
            blocks: vec![
                ClientBlock::Thinking {
                    text: thought.to_string(),
                    redacted: redacted.then_some(true),
                    partial: partial.then_some(true),
                },
                ClientBlock::Text {
                    text: "Here is the final answer.".into(),
                },
            ],
            stop_reason: Some("stop".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: Some(1_700_000_000_000),
            partial: None,
        }])
    }

    #[test]
    fn b217b_l027_standalone_thought_row_hit_covers_free_space_and_opens_on_right_end_press() {
        let st = standalone_thought_state("Short note.", false, false);
        let mut rt = run(st, (1280.0, 800.0));

        let hdr_key = "primary-thought-1-0-hdr";
        let body_key = "primary-thought-1-0-body";
        assert!(
            find_by_key(&rt, body_key).is_none(),
            "collapsed standalone thought body must not exist before press"
        );

        let hdr_rect = rect_of(&rt, hdr_key);
        let pane_rect = rect_of(&rt, "primary-col");
        assert!(
            hdr_rect[2] > pane_rect[2] * 0.7,
            "thought row rect {hdr_rect:?} must span the label and free space at its right inside pane {pane_rect:?}"
        );
        assert!(
            hdr_rect[3] >= 24.0,
            "thought row height must be a comfortable hit target: {hdr_rect:?}"
        );

        // Press near the right end of the row (free space to the right of the short preview).
        let right_x = hdr_rect[0] + hdr_rect[2] - 12.0;
        let mid_y = hdr_rect[1] + hdr_rect[3] / 2.0;
        press_at(&mut rt, right_x, mid_y, 2.0);

        assert!(
            find_by_key(&rt, body_key).is_some(),
            "pressing the right end of a standalone thought row must open its body"
        );
        assert_eq!(
            find_by_key(&rt, hdr_key).and_then(|e| e.expanded),
            Some(true),
            "thought row expanded state must be true after opening"
        );
        assert_no_horizontal_overflow(&rt, "primary-thought-1-0", "B2-17b open thought");

        // Pressing the right end again (now with no preview text) must close it cleanly.
        let hdr_rect_open = rect_of(&rt, hdr_key);
        assert!(
            hdr_rect_open[2] > pane_rect[2] * 0.7,
            "open thought row rect {hdr_rect_open:?} must still cover free space at its right"
        );
        press_at(
            &mut rt,
            hdr_rect_open[0] + hdr_rect_open[2] - 12.0,
            hdr_rect_open[1] + hdr_rect_open[3] / 2.0,
            4.0,
        );
        assert!(
            find_by_key(&rt, body_key).is_none(),
            "second press at right end must collapse the standalone thought"
        );
        assert!(
            rt.key_warnings().is_none_or(|w| w.is_empty()),
            "toggling thought must produce no Rune key warnings: {:?}",
            rt.key_warnings()
        );
    }

    #[test]
    fn b217b_l027_thought_row_role_name_and_return_toggle() {
        let st = standalone_thought_state("Deep reasoning content.", false, false);
        let mut rt = run(st, (1280.0, 800.0));

        let hdr_key = "primary-thought-1-0-hdr";
        let body_key = "primary-thought-1-0-body";
        let hdr = find_by_key(&rt, hdr_key).expect("thought header must render");
        assert_eq!(hdr.role, "button", "thought row must have role button");
        assert_eq!(
            hdr.accessible_name.as_deref(),
            Some("Thought"),
            "thought row accessible name must be Thought"
        );
        assert!(hdr.focusable, "thought row must be focusable");
        assert_eq!(
            hdr.expanded,
            Some(false),
            "collapsed thought row must expose expanded=false"
        );
        let thought_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.contains("thought-1-0")))
            .collect();
        assert!(
            thought_a11y.is_empty(),
            "thought row must have zero a11y audit issues: {thought_a11y:?}"
        );

        rt.focus_by_role("button", "Thought");
        rt.frame(2.1);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        advance(&mut rt, 2.2, 4);

        let hdr_after = find_by_key(&rt, hdr_key).expect("thought header after Return");
        assert_eq!(
            hdr_after.expanded,
            Some(true),
            "Return on focused Thought row must flip expanded to true"
        );
        assert!(
            find_by_key(&rt, body_key).is_some(),
            "Return on focused Thought row must open its body"
        );

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        advance(&mut rt, 3.5, 4);
        assert_eq!(
            find_by_key(&rt, hdr_key).and_then(|e| e.expanded),
            Some(false),
            "second Return must flip expanded back to false"
        );
        assert!(
            find_by_key(&rt, body_key).is_none(),
            "second Return must close the body"
        );
    }

    #[test]
    fn b217b_l027_thought_inside_tool_group_and_live_thinking_names() {
        // Thought inside a multi-step tool group opens on right-end press.
        let st = room_with_entries(vec![
            ClientEntry::Assistant {
                id: 1,
                blocks: vec![
                    ClientBlock::Thinking {
                        text: "Inspecting the file first.".into(),
                        redacted: None,
                        partial: None,
                    },
                    ClientBlock::ToolCall {
                        id: "c-1".into(),
                        name: "read".into(),
                        args: json!({ "path": "src/main.rs" }),
                        clipped: None,
                        partial: None,
                    },
                ],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(1_700_000_000_000),
                partial: None,
            },
            ClientEntry::ToolResult {
                id: 2,
                call_id: "c-1".into(),
                name: "read".into(),
                text: "fn main() {}".into(),
                is_error: false,
                at: Some(1_700_000_005_000),
                details: None,
                clipped: None,
                images: None,
                partial: None,
            },
        ]);
        let mut rt = run(st, (1280.0, 800.0));
        let hdr_rect = rect_of(&rt, "primary-thought-1-0-hdr");
        press_at(
            &mut rt,
            hdr_rect[0] + hdr_rect[2] - 12.0,
            hdr_rect[1] + hdr_rect[3] / 2.0,
            2.0,
        );
        assert!(
            find_by_key(&rt, "primary-thought-1-0-body").is_some(),
            "thought inside a tool group must open on right-end press"
        );

        // Partial / streaming thought exposes button name "Thinking".
        let st_live = standalone_thought_state("Still thinking...", false, true);
        let rt_live = run(st_live, (1280.0, 800.0));
        let live_hdr = find_by_key(&rt_live, "primary-thought-1-0-hdr").expect("live thought");
        assert_eq!(live_hdr.role, "button");
        assert_eq!(live_hdr.accessible_name.as_deref(), Some("Thinking"));

        // Redacted thought exposes button name "Thought (redacted)".
        let st_redacted = standalone_thought_state("", true, false);
        let rt_redacted = run(st_redacted, (1280.0, 800.0));
        let red_hdr =
            find_by_key(&rt_redacted, "primary-thought-1-0-hdr").expect("redacted thought");
        assert_eq!(red_hdr.role, "button");
        assert_eq!(
            red_hdr.accessible_name.as_deref(),
            Some("Thought (redacted)")
        );
    }
}

