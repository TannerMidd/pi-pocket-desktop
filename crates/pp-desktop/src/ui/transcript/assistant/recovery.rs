
use pp_protocol::types::ClientEntry;
use pp_state::{ActiveModal, AppAction, RoomState, SendMode};
use rune::{El, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::sheet_button;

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
                st.provider_page = Default::default();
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
    let body = row()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .items_center()
        .justify_center()
        .px(10.0)
        .py(4.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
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

#[cfg(test)]
mod a11y22_tests {
    use pp_protocol::types::{ClientEntry, ConversationHeader, SessionListItem};
    use pp_state::{ActiveModal, AppAction, RoomState, SendMode};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 900.0);

    fn failed_turn_state() -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "Recovery a11y test".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        let entries = vec![
            ClientEntry::User {
                id: 1,
                text: "Explain borrow lifetimes".into(),
                images: 0,
                from: Some("Tester".into()),
                files: None,
                at: Some(1_765_970_000_000),
                presentation: None,
            },
            ClientEntry::Assistant {
                id: 3,
                blocks: vec![],
                stop_reason: Some("error".into()),
                error: Some("401 unauthorized: context token limit exceeded".into()),
                model: Some("claude-sonnet-4-6".into()),
                provider: None,
                at: Some(1_765_970_002_000),
                partial: None,
            },
        ];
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
            title: Some("Recovery a11y test".into()),
            cwd: "/tmp/repo".into(),
            ..SessionListItem::default()
        });
        st.app.rooms.insert(101, room);
        st.app.active_session = Some(101);
        (st, rx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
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

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64, ring_color: Color) {
        let mut reached = false;
        for _ in 0..128 {
            press_key(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-319: Tab must reach `{target}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            has_kit_focus_ring(rt, *clock, ring_color),
            "X-319: focused `{target}` must paint the kit focus ring"
        );
    }

    fn assert_recovery_button(rt: &Runtime<DesktopState>, key: &str, expected_label: &str) {
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-319: missing live element `{key}`"));
        assert_eq!(el.role, "button", "X-319: `{key}` must expose role button");
        assert!(el.focusable, "X-319: `{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-319: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert_eq!(
            name, expected_label,
            "X-319: `{key}` accessible name must equal {expected_label:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-319: `{key}` must have zero a11y audit issues, got {bad:#?}"
        );
    }

    #[inline(never)]
    fn check_recovery_resend_compact_model() {
        let (st, mut rx) = failed_turn_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_recovery_button(&rt, "primary-rec-3-resend", "Resend text only");
        assert_recovery_button(&rt, "primary-rec-3-model", "Switch model…");
        assert_recovery_button(&rt, "primary-rec-3-compact", "Compact context");
        assert_recovery_button(&rt, "primary-rec-3-providers", "Providers…");

        tab_to(&mut rt, "primary-rec-3-resend", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        let mut saw_resend = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::Submit {
                    id: 101,
                    ref text,
                    mode: SendMode::FollowUp,
                }) if text == "Explain borrow lifetimes"
            ) {
                saw_resend = true;
            }
        }
        assert!(
            saw_resend,
            "X-319: Return on `primary-rec-3-resend` must submit FollowUp text"
        );

        tab_to(&mut rt, "primary-rec-3-compact", &mut clock, ring_color);
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        let mut saw_compact = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::App(AppAction::Compact(101))) {
                saw_compact = true;
            }
        }
        assert!(
            saw_compact,
            "X-319: Space on `primary-rec-3-compact` must dispatch Compact(101)"
        );

        tab_to(&mut rt, "primary-rec-3-model", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::ModelPicker),
            "X-319: Return on `primary-rec-3-model` must open ModelPicker"
        );
    }

    #[inline(never)]
    fn check_recovery_providers() {
        let (st, _rx) = failed_turn_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        tab_to(&mut rt, "primary-rec-3-providers", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Providers),
            "X-319: Return on `primary-rec-3-providers` must open Providers modal"
        );
    }

    #[test]
    fn a11y22_x319_recovery_buttons_are_tab_stops() {
        check_recovery_resend_compact_model();
        check_recovery_providers();
    }
}

