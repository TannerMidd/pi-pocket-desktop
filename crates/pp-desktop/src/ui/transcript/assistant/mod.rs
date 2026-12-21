mod actions;
mod reactions;
mod recovery;


use pp_protocol::types::{
    ClientBlock, ClientEntry,
};
use pp_state::{
    AppAction, RoomState,
    SendMode,
};
use rune::{Color, El, TextStyle, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, full_entry_markdown};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::markdown::reply_md;
use crate::ui::sheets_settings::widgets::sheet_button;

use super::util::extract_quote_excerpt;
use super::TranscriptMetrics;
use super::activity::render_thinking_item;
use self::actions::{action_chip_icon, render_answer_actions};
use self::recovery::render_turn_recovery_error;

// ---------------------------------------------------------------------------
// Assistant Entries, Coral `π` Avatar, Inline Footer, & TurnRecovery
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_assistant_entry(
    s: &DesktopState,
    room: &RoomState,
    entry: &ClientEntry,
    id: u64,
    blocks: &[ClientBlock],
    stop_reason: Option<&str>,
    error: Option<&str>,
    model: Option<&str>,
    at: Option<u64>,
    is_latest: bool,
    answer_end: bool,
    room_busy: bool,
    has_ask_someone: bool,
    pane_key: &str,
    column_pane: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    const AVATAR: f32 = 22.0;
    const GAP: f32 = 8.0;
    // Highlight wrappers add their own padding; use the measured child there.
    let column = (s.highlighted_entry_id != Some(id))
        .then_some((column_pane, metrics.pad_x * 2.0 + AVATAR + GAP));
    let mut thoughts_col = col()
        .key(format!("{pane_key}-asst-{id}-thoughts"))
        .w_full()
        .min_w(0.0)
        .gap(4.0);
    let mut has_thoughts = false;

    let mut body_col = col()
        .key(format!("{pane_key}-asst-{id}-body"))
        .grow(1.0)
        .min_w(0.0)
        .gap(metrics.block_gap);
    let mut has_reply_body = false;
    let mut quote_source = String::new();

    for (idx, block) in blocks.iter().enumerate() {
        match block {
            ClientBlock::Thinking {
                text: thought,
                redacted,
                partial,
            } => {
                if let Some(node) = render_thinking_item(
                    s,
                    room.header.id,
                    format!("asst-thought-{id}-{idx}"),
                    thought,
                    redacted.unwrap_or(false),
                    partial.unwrap_or(false),
                    pane_key,
                    k,
                    t,
                ) {
                    thoughts_col = thoughts_col.child(node);
                    has_thoughts = true;
                }
            }
            ClientBlock::Text { text: md } if !md.trim().is_empty() => {
                if quote_source.is_empty() {
                    quote_source = extract_quote_excerpt(md);
                }
                let md_el = reply_md(md, s, Some(room.header.id), k)
                    .key(format!("{pane_key}-md-{id}-{idx}"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .windowed(md.len() > 2048)
                    .build_in_column(k, column);
                body_col = body_col.child(md_el);
                has_reply_body = true;
            }
            ClientBlock::Text { .. } | ClientBlock::ToolCall { .. } | ClientBlock::Unknown => {}
        }
    }

    let is_error_stop = error.is_some_and(|e| !e.trim().is_empty()) || stop_reason == Some("error");
    let is_aborted = stop_reason == Some("aborted");

    if is_error_stop {
        let err_msg = error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or("The model request failed.");
        let mut err_card = col()
            .key(format!("{pane_key}-asst-{id}-err"))
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(10.0)
            .gap(8.0)
            .radius(t.r_card)
            .fill(t.err_soft)
            .border(1.0, t.err)
            .child(
                row()
                    .key(format!("{pane_key}-asst-{id}-err-hdr"))
                    .items_center()
                    .gap(6.0)
                    .child(icons::svg(&icons::ALERT, 14.5, t.err))
                    .child(text("Model request failed").font(k.ty.ui_medium).color(t.err)),
            )
            .child(
                text(err_msg)
                    .font(k.ty.ui)
                    .color(t.text)
                    .wrap()
                    .wrap_anywhere()
                    .selectable(true)
                    .selection_color(k.selection()),
            );

        if is_latest && !room_busy {
            err_card = err_card.child(render_turn_recovery_error(
                room,
                id,
                err_msg,
                pane_key,
                k,
                t,
            ));
        }

        body_col = body_col.child(err_card);
        has_reply_body = true;
    }

    if is_aborted {
        let mut stopped_row = row()
            .key(format!("{pane_key}-asst-{id}-aborted"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(10.0)
            .pt(2.0)
            .child(text("Stopped.").font(k.ty.small).color(t.muted));

        if is_latest && !room_busy {
            let conv_id = room.header.id;
            let continue_visual = row()
                .key(format!("{pane_key}-asst-{id}-continue"))
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .justify_center()
                .gap(5.0)
                .px(10.0)
                .py(4.0)
                .radius(t.r_control)
                .fill(t.card_raised)
                .hover_fill(k.c.hover)
                .press_fill(k.c.pressed)
                .border(1.0, t.hair_strong)
                .child(text("Continue").font(k.ty.small_medium).color(t.text))
                .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.text).a11y_hidden());
            stopped_row = stopped_row.child(sheet_button(
                continue_visual,
                "Continue",
                false,
                k,
                move |st: &mut DesktopState| {
                    st.dispatch(AppAction::Submit {
                        id: conv_id,
                        text: "Continue".to_string(),
                        mode: SendMode::FollowUp,
                    });
                },
            ));
        }

        body_col = body_col.child(stopped_row);
        has_reply_body = true;
    }

    if !has_thoughts && !has_reply_body {
        return None;
    }

    // Only a final answer carries its actions: the last run of its words (web `item.end`), and
    // not a step between tool calls (`stopReason == "toolUse"`, web `AnswerEnd`, X-118).
    // Full answer actions show only when collaboration is on (`server.collab >= 2`, X-152); on a
    // solo server Copy stays alone under the answer.
    if has_reply_body && answer_end && stop_reason != Some("toolUse") {
        let full_md = full_entry_markdown(entry);
        if s.is_collab_mode() {
            body_col = body_col.child(render_answer_actions(
                s,
                room,
                id,
                model,
                at,
                full_md,
                quote_source,
                has_ask_someone,
                pane_key,
                k,
                t,
            ));
        } else if !full_md.is_empty() {
            body_col = body_col.child(render_solo_copy_action(id, full_md, pane_key, k, t));
        }
    }

    let mut outer = col()
        .key(format!("{pane_key}-asst-{id}"))
        .w_full()
        .min_w(0.0)
        .gap(6.0);

    if has_thoughts {
        outer = outer.child(thoughts_col);
    }

    if has_reply_body {
        // Crisp coral `π` avatar glyph on the left margin, aligned cleanly with the first paragraph.
        let pi_avatar = el()
            .key(format!("{pane_key}-asst-{id}-pi"))
            .w(AVATAR)
            .pt(1.0)
            .child(
                text("π")
                    .font(TextStyle::new(15.0, 700.0).lh(22.0))
                    .color(t.brand),
            );

        outer = outer.child(
            row()
                .key(format!("{pane_key}-asst-{id}-row"))
                .w_full()
                .min_w(0.0)
                .items_start()
                .gap(GAP)
                .child(pi_avatar)
                .child(body_col),
        );
    }

    Some(outer)
}

/// Solo-server answer action bar (X-152, owner A1): Copy stays alone under a final answer.
fn render_solo_copy_action(
    entry_id: u64,
    full_markdown: String,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .key(format!("{pane_key}-act-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(5.0)
        .pt(3.0)
        .flex_wrap()
        .child(
            action_chip_icon(
                format!("{pane_key}-act-{entry_id}-copy"),
                "Copy reply as Markdown",
                "Copy reply as Markdown",
                &icons::COPY,
                "Copy",
                t.muted,
                Color::TRANSPARENT,
                k,
                t,
            )
            .on_press(move |state: &mut DesktopState, tx: &mut Tx| {
                tx.copy(full_markdown.clone());
                state.app.push_notice("info", "Copied reply");
            }),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        ClientBlock, ClientEntry, ConversationHeader, PinItem, SessionListItem,
    };
    use pp_state::{AppAction, RoomState, SendMode};
    use rune::{Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::worker::BackendCommand;

    fn make_reply_state(
        collab: Option<u64>,
        stop_reason: &str,
    ) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "T-64 reply test".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        let entry = ClientEntry::Assistant {
            id: 7,
            blocks: vec![ClientBlock::Text {
                text: "Here is the final answer body for T-64.".into(),
            }],
            stop_reason: Some(stop_reason.into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: Some(1_765_970_000_000),
            partial: None,
        };
        room.order.push(7);
        room.entries.insert(7, entry);
        let mut by_emoji = HashMap::new();
        by_emoji.insert("👍".to_string(), vec!["u-me".to_string()]);
        room.reactions.insert("7".to_string(), by_emoji);
        room.pins.push(PinItem {
            entry_id: Some(7),
            chat_id: None,
            by: None,
            at: None,
        });

        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.user.id = "u-me".into();
        st.app.user.name = "Tester".into();
        st.app.user.role = "owner".into();
        st.app.server_meta.extensions.push("ask-someone.ts".into());
        if let Some(level) = collab {
            st.app.server_meta.extra.insert("collab".into(), json!(level));
        }
        st.app.sessions.push(SessionListItem {
            id: 101,
            title: Some("T-64 reply test".into()),
            cwd: "/tmp/repo".into(),
            ..SessionListItem::default()
        });
        st.app.rooms.insert(101, room);
        st.app.active_session = Some(101);
        (st, rx)
    }

    fn run_ui(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        for step in 0..3 {
            rt.frame(step as f64 * 0.1);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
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

    #[inline(never)]
    fn check_solo_server(collab: Option<u64>, label: &str) {
        let (st, _rx) = make_reply_state(collab, "stop");
        let mut rt = run_ui(st);
        let audit = rt.a11y_audit();

        let copy = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-act-7-copy"))
            .unwrap_or_else(|| panic!("X-152 ({label}): Copy button must show on a solo server"));
        assert_eq!(copy.role, "button", "X-152 ({label}): Copy must have role button");
        assert!(copy.focusable, "X-152 ({label}): Copy must be a Tab stop");
        assert!(
            copy.rect[2] >= 24.0 && copy.rect[3] >= 24.0,
            "X-152 ({label}): Copy must be >= 24x24 pt, got {:.1}x{:.1}",
            copy.rect[2],
            copy.rect[3]
        );
        let name = copy.accessible_name.or(copy.label).unwrap_or_default();
        assert!(
            name.starts_with("Copy"),
            "X-152 ({label}): Copy name must start with \"Copy\", got {name:?}"
        );
        let copy_issues: Vec<_> = audit
            .iter()
            .filter(|i| i.key.as_deref() == Some("primary-act-7-copy"))
            .collect();
        assert!(
            copy_issues.is_empty(),
            "X-152 ({label}): Copy must have zero a11y_audit issues, got {copy_issues:#?}"
        );

        for forbidden in [
            "primary-act-7-ts",
            "primary-act-7-rx-0",
            "primary-act-7-react",
            "primary-act-7-discuss",
            "primary-act-7-pin",
            "primary-act-7-ask-someone",
            "primary-act-7-more",
            "primary-act-7-model",
        ] {
            assert!(
                !has_key(&rt, forbidden),
                "X-152 ({label}): solo server must hide `{forbidden}` (Copy stays alone)"
            );
        }

        // Pressing Copy still pushes the Copied reply notice.
        rt.click("primary-act-7-copy");
        rt.frame(0.4);
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Copied reply")),
            "X-152 ({label}): clicking solo Copy must copy the reply"
        );
    }

    #[test]
    fn t64_x152_solo_server_shows_copy_only() {
        check_solo_server(None, "no-collab-field");
        check_solo_server(Some(1), "collab-1");
    }

    #[inline(never)]
    fn check_collab_server_and_toggle() {
        let (st, _rx) = make_reply_state(Some(2), "stop");
        let mut rt = run_ui(st);

        for expected in [
            "primary-act-7-ts",
            "primary-act-7-rx-0",
            "primary-act-7-react",
            "primary-act-7-discuss",
            "primary-act-7-pin",
            "primary-act-7-copy",
            "primary-act-7-ask-someone",
            "primary-act-7-more",
            "primary-act-7-model",
        ] {
            assert!(
                has_key(&rt, expected),
                "X-152: collab >= 2 server must show `{expected}`"
            );
        }

        // Dropping collab below 2 must invalidate transcript memos and leave Copy alone.
        rt.update(|s, _| {
            s.app.server_meta.extra.remove("collab");
        });
        rt.frame(0.5);
        rt.frame(0.6);
        assert!(has_key(&rt, "primary-act-7-copy"));
        assert!(
            !has_key(&rt, "primary-act-7-discuss"),
            "X-152: removing collab must hide Discuss without needing an entry bump"
        );
        assert!(
            !has_key(&rt, "primary-act-7-more"),
            "X-152: removing collab must hide More without needing an entry bump"
        );
    }

    #[test]
    fn t64_x152_collab_server_shows_all_answer_actions() {
        check_collab_server_and_toggle();
    }

    #[inline(never)]
    fn check_continue_button(activate_key: Key, label: &str) {
        let (st, mut rx) = make_reply_state(None, "aborted");
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_ui(st);
        while rx.try_recv().is_ok() {}

        let audit = rt.a11y_audit();
        let cont = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-asst-7-continue"))
            .unwrap_or_else(|| panic!("A11Y-5 ({label}): primary-asst-7-continue must render"));
        assert_eq!(
            cont.role, "button",
            "A11Y-5 ({label}): primary-asst-7-continue must have role button"
        );
        assert!(
            cont.focusable,
            "A11Y-5 ({label}): primary-asst-7-continue must be a Tab stop"
        );
        assert!(
            cont.rect[2] >= 24.0 && cont.rect[3] >= 24.0,
            "A11Y-5 ({label}): primary-asst-7-continue must be >= 24x24 pt, got {:.1}x{:.1}",
            cont.rect[2],
            cont.rect[3]
        );
        let name = cont.accessible_name.or(cont.label).unwrap_or_default();
        assert!(
            name.starts_with("Continue"),
            "A11Y-5 ({label}): primary-asst-7-continue name must start with \"Continue\", got {name:?}"
        );

        let cont_issues: Vec<_> = audit
            .iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("primary-asst-7-continue"))
            })
            .collect();
        assert!(
            cont_issues.is_empty(),
            "A11Y-5 ({label}): primary-asst-7-continue must have zero a11y_audit issues, got {cont_issues:#?}"
        );
        // No unnamed decorative arrow icon inside primary-asst-7-continue.
        let unnamed_imgs: Vec<_> = audit
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::UnnamedImage)
            .collect();
        assert!(
            unnamed_imgs.is_empty(),
            "A11Y-5 ({label}): arrow icon inside Continue must be a11y_hidden, got {unnamed_imgs:#?}"
        );

        let mut clock = 0.5;
        let mut reached = false;
        for _ in 0..160 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("primary-asst-7-continue") {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "A11Y-5 ({label}): Tab must reach primary-asst-7-continue"
        );
        clock += 0.05;
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "A11Y-5 ({label}): focused primary-asst-7-continue must paint the kit focus ring"
        );

        rt.key(KeyEvent {
            key: activate_key,
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);

        let mut submitted = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::Submit {
                    id: 101,
                    ref text,
                    mode: SendMode::FollowUp,
                }) if text == "Continue"
            ) {
                submitted = true;
            }
        }
        assert!(
            submitted,
            "A11Y-5 ({label}): activating primary-asst-7-continue must submit FollowUp \"Continue\""
        );
    }

    #[test]
    fn t64_a11y5_stopped_reply_continue_is_keyboard_button() {
        check_continue_button(Key::Enter, "Return");
        check_continue_button(Key::Text(" ".into()), "Space");
    }
}
