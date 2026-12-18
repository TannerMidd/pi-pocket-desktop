
use pp_protocol::types::ClientEntry;
use pp_state::{ActiveModal, AppAction, RoomState, SendMode};
use rune::{Cursor, El, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;

use super::super::agent_cards::parse_agent_cards;

const ATTACHMENTS_HEADING: &str = "\n\nAttached files (saved on the server):\n";
const ATTACHMENTS_HEADING_BARE: &str = "Attached files (saved on the server):\n";
const LINKED_SESSION_END: &str = "</linked-session-message>";

fn written_prompt_text(text: &str) -> &str {
    let fence_end = text.rfind(LINKED_SESSION_END);

    if let Some(at) = text.rfind(ATTACHMENTS_HEADING)
        && fence_end.is_none_or(|fence| at >= fence)
    {
        return &text[..at];
    }

    if text.starts_with(ATTACHMENTS_HEADING_BARE) && fence_end.is_none() {
        return "";
    }

    text
}

fn find_latest_user_prompt(room: &RoomState) -> Option<String> {
    for &eid in room.order.iter().rev() {
        if let Some(ClientEntry::User {
            text,
            from,
            presentation,
            ..
        }) = room.entries.get(&eid)
        {
            if presentation.as_ref().is_some_and(|p| !p.prefixed) {
                continue;
            }
            let trimmed = written_prompt_text(text).trim();
            if trimmed.is_empty() {
                continue;
            }
            if parse_agent_cards(trimmed, from.as_deref()).is_some() {
                continue;
            }
            return Some(trimmed.to_string());
        }
    }
    None
}

pub(super) fn render_turn_recovery_error(
    room: &RoomState,
    entry_id: u64,
    error_text: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let lower = error_text.to_ascii_lowercase();
    let wants_compact = lower.contains("context")
        || lower.contains("token")
        || lower.contains("too long")
        || lower.contains("overflow")
        || lower.contains("max_tokens");
    let wants_providers = lower.contains("401")
        || lower.contains("403")
        || lower.contains("auth")
        || lower.contains("key")
        || lower.contains("token expired")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
        || lower.contains("credential");

    let mut bar = row()
        .key(format!("{pane_key}-rec-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(7.0)
        .pt(2.0)
        .flex_wrap();

    if let Some(last_text) = find_latest_user_prompt(room) {
        bar = bar.child(
            recovery_button(
                format!("{pane_key}-rec-{entry_id}-resend"),
                "Resend text only",
                k,
                t,
                move |st: &mut DesktopState| {
                    st.dispatch(AppAction::Submit {
                        id: conv_id,
                        text: last_text.clone(),
                        mode: SendMode::FollowUp,
                    });
                },
            )
            .help("Retry by resending the last available prompt text without attachments"),
        );
    }

    bar = bar.child(recovery_button(
        format!("{pane_key}-rec-{entry_id}-model"),
        "Switch model…",
        k,
        t,
        move |st: &mut DesktopState| {
            st.open_overlay(Overlay::ModelPicker);
        },
    ));

    if wants_compact {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-compact"),
            "Compact context",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Compact(conv_id));
            },
        ));
    }

    if wants_providers {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-providers"),
            "Providers…",
            k,
            t,
            move |st: &mut DesktopState| {
                st.overlay = None;
                st.app.active_modal = Some(ActiveModal::Providers);
            },
        ));
    }

    bar
}

fn recovery_button(
    key: String,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    el().key(key)
        .px(10.0)
        .py(4.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClientEntry, ConversationHeader, EntryPresentation, SessionListItem,
    };
    use pp_state::{AppAction, RoomState, SendMode};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::worker::BackendCommand;

    fn make_failed_turn_state(
        entries: Vec<ClientEntry>,
    ) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "Recovery test".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        for entry in entries {
            let id = entry.id();
            room.order.push(id);
            room.entries.insert(id, entry);
        }

        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.user.id = "u-me".into();
        st.app.user.name = "Tester".into();
        st.app.user.role = "owner".into();
        st.app.sessions.push(SessionListItem {
            id: 101,
            title: Some("Recovery test".into()),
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

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b107c_p080_resend_text_only_submits_followup_same_session() {
        let (st, mut rx) = make_failed_turn_state(vec![
            ClientEntry::User {
                id: 1,
                text: "Explain borrow lifetimes\n\nAttached files (saved on the server):\n- /tmp/a.png (a.png, image/png, 42 bytes)".into(),
                images: 1,
                from: Some("Tester".into()),
                files: None,
                at: Some(1_765_970_000_000),
                presentation: None,
            },
            ClientEntry::User {
                id: 2,
                text: "Module event payload".into(),
                images: 0,
                from: None,
                files: None,
                at: Some(1_765_970_001_000),
                presentation: Some(EntryPresentation {
                    entry_kind: "x.watch.check".into(),
                    label: "CI".into(),
                    summary: None,
                    clipped: None,
                    prefixed: false,
                }),
            },
            ClientEntry::Assistant {
                id: 3,
                blocks: vec![],
                stop_reason: Some("error".into()),
                error: Some("Rate limit exceeded".into()),
                model: Some("claude-sonnet-4-6".into()),
                provider: None,
                at: Some(1_765_970_002_000),
                partial: None,
            },
        ]);
        let mut rt = run_ui(st);

        rt.click("primary-rec-3-resend");
        rt.frame(0.4);

        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::ResendEntry { .. })),
            "P-080: Resend text only must not fork via ResendEntry, got: {cmds:?}"
        );
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::Submit {
                    id: 101,
                    text,
                    mode: SendMode::FollowUp,
                }) if text == "Explain borrow lifetimes"
            )),
            "P-080: expected FollowUp Submit for same conversation 101 with text only, got: {cmds:?}"
        );
    }
}

