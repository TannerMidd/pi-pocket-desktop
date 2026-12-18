
use pp_protocol::types::ConversationId;
use rune::{
    El, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::super::{dismiss_icon_button, single_line_preview};

pub(crate) fn render_quote_strip(
    room_id: ConversationId,
    entry_id: u64,
    excerpt: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let preview = single_line_preview(excerpt, "(quoted passage)");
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
            text(format!("Quoting #{entry_id}"))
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
}
