
use pp_protocol::types::ConversationId;
use rune::{
    Align, Cursor, El, Side, Tx, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::{dismiss_icon_button, single_line_preview};

/// Adds the Reply pill to the composer `column` when a reply passage is selected.
pub(crate) fn add_reply_pill(
    column: &mut El,
    s: &DesktopState,
    room_id: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) {
    if let Some(pill) = render_reply_pill(s, room_id, k, t) {
        let taken = std::mem::replace(column, rune::el());
        *column = taken.child(pill);
    }
}

/// The "Reply" pill over a passage selected in a reply of session `room_id` (P-117,
/// `web/quote-reply.js` `QuoteReplyButton`). It floats over the reply block that holds the
/// selection; a press puts the passage in the quote strip and focuses the message box.
pub(crate) fn render_reply_pill(
    s: &DesktopState,
    room_id: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let pick = s.reply_selection.as_deref()?;
    if pick.conv_id != room_id || pick.text.trim().is_empty() {
        return None;
    }
    let entry_id = pick.entry_id;
    let passage = pick.text.clone();
    Some(
        row()
            .key("reply-quote-pill")
            .role("button")
            .label("Reply")
            .help("Quote this passage in the message box")
            .keeps_text_selection()
            .anchored(pick.anchor.clone(), Side::Top, Align::End, 6.0)
            .anchored_in(pick.bounds.clone())
            .items_center()
            .gap(5.0)
            .px(10.0)
            .py(5.0)
            .radius(t.r_control)
            .fill(t.card_raised)
            .border(1.0, t.hair_strong)
            .shadow(4.0, 12.0, rune::Color::BLACK.alpha(if t.is_light { 0.10 } else { 0.35 }))
            .cursor(Cursor::Pointer)
            .hit()
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                let now = tx
                    .text_selection()
                    .map(|sel| sel.text().trim().to_string())
                    .filter(|t| !t.is_empty());
                quote_reply(st, room_id, entry_id, now.unwrap_or_else(|| passage.clone()));
                tx.clear_text_selection();
                tx.focus_in("composer-card", "input", false);
            })
            .child(icons::svg(&icons::CHAT, 13.0, t.text))
            .child(text("Reply").font(k.ty.small_medium).color(t.text)),
    )
}

/// Puts `passage` of reply `entry_id` in session `room_id`'s quote strip, in place of the quote
/// there (`web/composer-state.js` `quoteReply`), and drops the selection's pill.
pub(crate) fn quote_reply(
    s: &mut DesktopState,
    room_id: ConversationId,
    entry_id: u64,
    passage: String,
) {
    s.reply_selection = None;
    let passage = passage.trim();
    if !passage.is_empty() {
        s.app
            .set_quoted_entry(room_id, Some((entry_id, passage.to_string())));
    }
}

/// How many lines quote `excerpt` holds, for the strip's fold label.
fn quote_line_count(excerpt: &str) -> usize {
    excerpt.trim().lines().count().max(1)
}

pub(crate) fn render_quote_strip(
    room_id: ConversationId,
    entry_id: u64,
    excerpt: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let preview = single_line_preview(excerpt, "(quoted passage)");
    let lines = quote_line_count(excerpt);
    let label = if lines > 1 {
        format!("Quoting #{entry_id} · {lines} lines")
    } else {
        format!("Quoting #{entry_id}")
    };
    row()
        .key("composer-quote-strip")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(5.0)
        .radius(t.r_row)
        .fill(t.card)
        .border_sides([1.0, 1.0, 1.0, 3.0], t.link.alpha(0.75))
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(t.link),
        )
        .child(
            text(preview)
                .font(k.ty.text_xsmall)
                .color(t.muted)
                .truncate()
                .grow(1.0),
        )
        .child(dismiss_icon_button(
            "composer-quote-dismiss".to_string(),
            "Clear quote",
            k,
            t,
            move |s: &mut DesktopState| {
                s.app.set_quoted_entry(room_id, None);
            },
        ))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::ConversationId;
    use pp_state::{AppAction, ConnectionStatus};
    use rune::{Cx, El, Env, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;
    use crate::worker::{BackendCommand, BackendEvent};

    fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active room");
        col()
            .key("test-quote-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn connected_two_rooms() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        st.app.connection_id = Some("conn-sb02".into());
        (st, rx)
    }

    fn drain_sends(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<(ConversationId, String, Option<String>)> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                BackendCommand::SubmitWithAttachments {
                    id,
                    text,
                    request_id,
                    ..
                } => out.push((id, text, Some(request_id))),
                BackendCommand::App(AppAction::Submit { id, text, .. }) => {
                    out.push((id, text, None));
                }
                _ => {}
            }
        }
        out
    }

    fn has_quote_strip(rt: &Runtime<DesktopState>) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("composer-quote-strip"))
    }

    #[test]
    fn sb02_quote_belongs_to_its_session_across_switch_and_send() {
        let (mut st, mut rx) = connected_two_rooms();
        let session_a = st.app.active_session.expect("demo active session");
        let session_b = st
            .app
            .rooms
            .keys()
            .copied()
            .find(|&id| id != session_a)
            .expect("second demo room");

        st.app
            .set_quoted_entry(session_a, Some((179, "quoted from session A".into())));
        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(has_quote_strip(&rt), "session A must show its quote chip");

        // Switch to session B: A's quote must not appear in B.
        rt.update(|s, _| s.select_session(session_b));
        rt.frame(0.5);
        assert!(
            !has_quote_strip(&rt),
            "switching to session B must not leak session A's quote chip"
        );

        // Sending in session B must not carry session A's quote.
        drain_sends(&mut rx);
        rt.update(|s, _| {
            s.composer_edit.replace_text("hello from B");
            s.submit_composer();
        });
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0].0, session_b);
        assert_eq!(
            sends[0].1, "hello from B",
            "send in session B must not include session A's quote"
        );

        // Switch back to session A: A's quote is still intact, and dismissing A does not affect B.
        rt.update(|s, _| {
            s.app
                .set_quoted_entry(session_b, Some((200, "quoted from session B".into())));
            s.select_session(session_a);
        });
        rt.frame(1.0);
        assert!(
            has_quote_strip(&rt),
            "switching back to session A must restore session A's quote chip"
        );
        rt.click("composer-quote-dismiss");
        rt.frame(1.5);
        assert!(
            !has_quote_strip(&rt),
            "dismissing quote in session A must clear session A's quote"
        );
        assert_eq!(
            rt.state.app.quoted_entry_of(session_b),
            Some(&(200, "quoted from session B".to_string())),
            "dismissing quote in session A must leave session B's quote intact"
        );
    }

    #[test]
    fn sb02_failed_send_restores_quote_to_its_own_session() {
        let (mut st, mut rx) = connected_two_rooms();
        let session_a = st.app.active_session.expect("demo active session");
        let session_b = st
            .app
            .rooms
            .keys()
            .copied()
            .find(|&id| id != session_a)
            .expect("second demo room");

        st.app
            .set_quoted_entry(session_a, Some((179, "quoted from session A".into())));
        st.composer_edit.replace_text("reply in A");
        st.submit_composer();
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0].1, "> quoted from session A\n\nreply in A");
        let request_id = sends[0].2.clone().expect("request_id");

        // Switch to session B before session A's send fails.
        st.select_session(session_b);
        st.apply_backend_event(BackendEvent::SubmitFailed {
            conv_id: session_a,
            request_id,
            error: "HTTP 502".into(),
        });

        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            !has_quote_strip(&rt),
            "failed send in session A must not show quote chip in session B"
        );
        assert_eq!(
            rt.state.composer_edit.text, "",
            "failed send in session A must not alter session B's composer text"
        );

        // Switching back to session A shows both the restored quote chip and draft text.
        rt.update(|s, _| s.select_session(session_a));
        rt.frame(0.5);
        assert!(
            has_quote_strip(&rt),
            "failed send in session A must restore session A's quote chip"
        );
        assert_eq!(
            rt.state.composer_edit.text, "reply in A",
            "failed send in session A must restore session A's message text"
        );
    }

    fn full_view(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1200.0, 900.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    /// The key of a reply block (`{pane}-md-{id}-{idx}` in `{pane}-asst-{id}-body`) on
    /// screen: one whose top shows when there is one.
    fn reply_block_key(rt: &Runtime<DesktopState>) -> String {
        let shown: Vec<(String, [f32; 4])> = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.rect[3] > 0.0)
            .filter_map(|e| Some((e.key.clone()?, e.rect)))
            .collect();
        let blocks: Vec<&(String, [f32; 4])> = shown
            .iter()
            .filter_map(|(k, _)| k.strip_suffix("-body")?.rsplit_once("-asst-"))
            .flat_map(|(pane, id)| {
                let prefix = format!("{pane}-md-{id}-");
                shown.iter().filter(move |(k, _)| k.starts_with(&prefix))
            })
            .collect();
        blocks
            .iter()
            .find(|(_, r)| r[1] > 60.0)
            .or(blocks.first())
            .map(|(k, _)| k.clone())
            .expect("a reply block on screen")
    }

    fn pill(rt: &Runtime<DesktopState>) -> Option<[f32; 4]> {
        rt.elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("reply-quote-pill"))
            .map(|e| e.rect)
    }

    #[test]
    fn b324e_p117_selection_shows_reply_pill_and_press_quotes_it() {
        let (st, _rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        let mut rt = full_view(st);
        assert!(pill(&rt).is_none(), "no pill without a selection");

        let block = reply_block_key(&rt);
        let block_rect = crate::text_flow::check::rect_of(&rt, &block);
        let card_before = crate::text_flow::check::rect_of(&rt, "composer-card");
        rt.update(|_, tx| tx.select_all_text(block.clone()));
        rt.frame(2.5);
        rt.frame(3.0);
        let crate::app_state::ReplySelection {
            conv_id: conv,
            entry_id: entry,
            anchor,
            bounds,
            text: passage,
        } = rt
            .state
            .reply_selection
            .as_deref()
            .cloned()
            .expect("the selection inside a reply is noted");
        assert_eq!(conv, room);
        assert_eq!(anchor, block, "the pill anchors to the block that holds the selection");
        let view = crate::text_flow::check::rect_of(&rt, &bounds);
        assert!(!passage.is_empty());
        let at = pill(&rt).expect("a selection inside a reply shows the Reply pill");
        assert_eq!(
            crate::text_flow::check::rect_of(&rt, "composer-card"),
            card_before,
            "the floating pill does not move the message box"
        );
        assert!(at[2] > 0.0 && at[3] > 0.0, "the pill has a size: {at:?}");
        let over_block = at[1] + at[3] <= block_rect[1] + 1.0;
        let in_view = at[1] >= view[1] && at[1] + at[3] <= view[1] + view[3];
        assert!(
            in_view && (over_block || block_rect[1] < view[1]),
            "the pill sits over the selected block, inside the transcript: pill {at:?}, block {block_rect:?}, view {view:?}"
        );
        assert!(
            (at[0] + at[2] - (block_rect[0] + block_rect[2])).abs() <= 1.0,
            "the pill lines up with the block's end: pill {at:?}, block {block_rect:?}"
        );

        rt.click("reply-quote-pill");
        rt.frame(3.5);
        rt.frame(4.0);
        assert_eq!(
            rt.state.app.quoted_entry_of(room),
            Some(&(entry, passage.clone())),
            "a press on Reply puts the passage in the quote strip"
        );
        assert!(has_quote_strip(&rt), "the quote strip shows");
        assert!(rt.state.composer_edit.focused, "a press on Reply focuses the message box");
        assert!(pill(&rt).is_none(), "the pill goes once the passage is quoted");
        assert!(rt.state.reply_selection.is_none());
    }

    #[test]
    fn b324e_p117_pill_goes_when_the_selection_clears() {
        let (st, _rx) = connected_two_rooms();
        let mut rt = full_view(st);
        let block = reply_block_key(&rt);
        rt.update(|_, tx| tx.select_all_text(block.clone()));
        rt.frame(2.5);
        rt.frame(3.0);
        assert!(pill(&rt).is_some(), "a selection shows the pill");
        rt.update(|_, tx| tx.clear_text_selection());
        rt.frame(3.5);
        rt.frame(4.0);
        assert!(pill(&rt).is_none(), "the pill goes when the selection clears");
        assert!(rt.state.reply_selection.is_none());
        assert!(rt.state.app.active_quoted_entry().is_none(), "nothing is quoted");
    }

    /// `web/quote-text.js` `QUOTE_MAX`.
    const QUOTE_MAX: usize = 1500;

    #[test]
    fn b324e_p138_long_quote_is_kept_whole() {
        let (mut st, mut rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        let passage = (1..=12)
            .map(|n| if n == 6 { String::new() } else { format!("line {n} of the passage") })
            .collect::<Vec<_>>()
            .join("\n");
        st.app.set_quoted_entry(room, Some((7, passage.clone())));
        st.composer_edit.replace_text("my answer");
        st.submit_composer();
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        let expected = passage
            .split('\n')
            .map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(sends[0].1, format!("{expected}\n\nmy answer"), "every line of the quote goes");

        let (mut st, mut rx) = connected_two_rooms();
        let long = "x".repeat(QUOTE_MAX + 40);
        st.app.set_quoted_entry(room, Some((8, long)));
        st.composer_edit.replace_text("next");
        st.submit_composer();
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        let quoted = sends[0].1.split("\n\n").next().unwrap_or_default();
        assert_eq!(
            quoted.chars().count(),
            2 + QUOTE_MAX + 1,
            "a passage over the web's limit is cut there, with an ellipsis"
        );
        assert!(quoted.ends_with('\u{2026}'));
    }

    #[test]
    fn b324e_p138_long_quote_strip_folds_and_counts_lines() {
        let (mut st, _rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        let passage = (1..=9).map(|n| format!("row {n}")).collect::<Vec<_>>().join("\n");
        st.app.set_quoted_entry(room, Some((5, passage)));
        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Quoting #5 \u{b7} 9 lines")),
            "the strip says how long the folded quote is"
        );
    }

    #[test]
    fn b324e_p138_quote_that_starts_with_slash_is_refused() {
        for command in ["/compact", "!ls -la"] {
            let (mut st, mut rx) = connected_two_rooms();
            let room = st.app.active_session.expect("demo active session");
            st.app.set_quoted_entry(room, Some((3, "a passage".into())));
            st.composer_edit.replace_text(command);
            st.submit_composer();
            if let Ok(cmd) = rx.try_recv() {
                panic!("a command with a quote must not go: {command} sent {cmd:?}");
            }
            assert_eq!(st.composer_edit.text, command, "the command stays in the box");
            assert_eq!(
                st.app.quoted_entry_of(room),
                Some(&(3, "a passage".to_string())),
                "the quote stays"
            );
            assert!(
                st.app
                    .notices
                    .iter()
                    .any(|n| n.message == "A quote cannot go with a command. Remove the quotes to run it."),
                "a notice says why: {command}"
            );
        }
    }
}
