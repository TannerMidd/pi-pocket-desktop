use pp_protocol::types::{ConversationId, EditableDraft, HeldItem};
use pp_state::AppAction;
use rune::{Color, Cursor, El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::worker::BackendCommand;

use super::super::{
    dismiss_icon_button, mode_badge, parse_send_mode, queue_author_label, single_line_preview,
    strip_from_prefix,
};

fn matches_me(s: &DesktopState, who: &str) -> bool {
    let who = who.trim();
    if who.is_empty() {
        return false;
    }
    (!s.app.user.id.is_empty() && who == s.app.user.id)
        || (!s.app.user.name.is_empty() && who.eq_ignore_ascii_case(&s.app.user.name))
}

/// Whether the current user may take `item` back into the composer box (`web/composer-bars.js:333-336`).
pub(crate) fn is_own_held_item(
    s: &DesktopState,
    room_id: ConversationId,
    item: &HeldItem,
) -> bool {
    if s.app.user.role.eq_ignore_ascii_case("viewer") {
        return false;
    }
    let blocked_by_turns = s
        .app
        .rooms
        .get(&room_id)
        .is_some_and(|room| {
            room.turns.on
                && !room
                    .turns
                    .driver
                    .as_deref()
                    .is_some_and(|d| matches_me(s, d))
        });
    if blocked_by_turns {
        return false;
    }
    item.by.as_deref().is_some_and(|by| matches_me(s, by))
}

impl DesktopState {
    /// Takes one's own held message back into the composer box (`Edit`, P-145).
    pub(crate) fn edit_held_message(&mut self, room_id: ConversationId, key: &str) {
        if let Some(item) = self
            .app
            .rooms
            .get(&room_id)
            .and_then(|room| room.held.iter().find(|h| h.key == key))
            .cloned()
        {
            let has_user_identity =
                !self.app.user.id.is_empty() || !self.app.user.name.is_empty();
            if has_user_identity && !is_own_held_item(self, room_id, &item) {
                return;
            }
        }
        if !self.app.demo_mode && self.cmd_tx.is_some() {
            self.send_command(BackendCommand::EditHeld {
                conv_id: room_id,
                key: key.to_string(),
            });
            return;
        }
        // Demo-mode fallback: remove from held list and place back into composer.
        let taken = self.app.rooms.get_mut(&room_id).and_then(|room| {
            let idx = room.held.iter().position(|item| item.key == key)?;
            Some(room.held.remove(idx))
        });
        if let Some(item) = taken {
            self.apply_taken_back_draft(
                room_id,
                EditableDraft {
                    text: item.text,
                    attachments: Vec::new(),
                },
            );
        }
    }
}

/// Renders the held-messages bar checking ownership directly against [`DesktopState`].
pub(crate) fn render_held_bar_for_state(
    s: &DesktopState,
    room_id: ConversationId,
    held: &[HeldItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let header_text = if held.len() == 1 {
        "1 held message".to_string()
    } else {
        format!("{} held messages", held.len())
    };

    let mut container = col()
        .key("composer-held-bar")
        .w_full()
        .gap(4.0)
        .px(10.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text(header_text)
                        .font(k.ty.text_xsmall_medium)
                        .color(t.muted),
                )
                .child(spacer())
                .child(
                    Button::new("Send all")
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .press_on_return(true)
                        .on_press(move |s: &mut DesktopState| {
                            s.dispatch(AppAction::HeldSend(room_id));
                        })
                        .build(k)
                        .key("held-send-all"),
                ),
        );

    for item in held {
        let key_for_edit = item.key.clone();
        let key_for_drop = item.key.clone();
        let mode = parse_send_mode(&item.mode);
        let preview = single_line_preview(strip_from_prefix(&item.text), "(empty)");
        let author = queue_author_label(s, item.by.as_deref(), None);
        let can_edit = is_own_held_item(s, room_id, item);

        let mut item_row = row()
            .key(format!("held-item-{}", item.key))
            .w_full()
            .items_center()
            .gap(6.0)
            .px(6.0)
            .py(3.0)
            .radius(t.r_row)
            .fill(t.well)
            .child(mode_badge(mode, k, t));

        if let Some(author) = author {
            item_row = item_row.child(
                text(author)
                    .font(k.ty.small)
                    .color(t.muted)
                    .max_w(96.0)
                    .truncate(),
            );
        }

        item_row = item_row.child(
            text(preview)
                .font(k.ty.text_xsmall)
                .color(t.body)
                .truncate()
                .grow(1.0)
                .fluid(),
        );

        if can_edit {
            let edit_body = kit_focus_ring(
                row()
                    .key(format!("held-edit-{}", item.key))
                    .help("Take it back into the message box to change it")
                    .cursor(Cursor::Pointer)
                    .hit()
                    .center()
                    .min_w(24.0)
                    .min_h(24.0)
                    .px(5.0)
                    .py(2.0)
                    .radius(t.r_row)
                    .fill(Color::TRANSPARENT)
                    .hover_fill(k.c.hover)
                    .child(text("Edit").font(k.ty.small).color(t.muted)),
                k,
            );
            item_row = item_row.child(
                headless::Button::new(edit_body)
                    .label("Edit held message")
                    .press_on_return(true)
                    .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
                        s.edit_held_message(room_id, &key_for_edit);
                        tx.focus_in("composer-card", "input", false);
                    })
                    .build(),
            );
        }

        item_row = item_row.child(dismiss_icon_button(
            format!("held-drop-{}", item.key),
            "Remove held message",
            false,
            k,
            t,
            move |s: &mut DesktopState| {
                s.dispatch(AppAction::HeldDrop {
                    id: room_id,
                    key: key_for_drop.clone(),
                });
            },
        ));

        container = container.child(item_row);
    }

    container
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::HeldItem;
    use pp_state::ConnectionStatus;
    use rune::{Cx, El, Env, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::theme_kit::PocketTokens;
    use crate::ui::composer::render_composer;
    use crate::worker::BackendCommand;

    use super::render_held_bar_for_state;

    fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active room");
        col()
            .key("test-held-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn held_for_state_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let t = *k.ext::<PocketTokens>();
        let room = s.app.active_room().expect("active room");
        col()
            .key("test-held-state-root")
            .w_full()
            .child(render_held_bar_for_state(s, room.header.id, &room.held, &k, &t))
    }

    #[test]
    fn b107d_p145_held_bar_renders_edit_button_for_own_message() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.held = vec![
            HeldItem {
                key: "held-1".into(),
                mode: "steer".into(),
                by: Some("u-jordan".into()),
                text: "Wait until tests pass".into(),
            },
            HeldItem {
                key: "held-sys".into(),
                mode: "followUp".into(),
                by: None,
                text: "System held note".into(),
            },
        ];
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("held-edit-held-1")),
            "held bar must render an Edit button for one's own held message"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("held-edit-held-sys")),
            "held bar must not render Edit when `by` is missing"
        );
        assert_no_horizontal_overflow(&rt, "composer-held-bar", "held bar at 640");

        rt.click("held-edit-held-1");
        rt.frame(2.5);
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::EditHeld { conv_id: 101, key } if key == "held-1"
            )),
            "pressing Edit on a held message must send EditHeld: {cmds:?}"
        );
    }

    #[test]
    fn b107d_p145_held_bar_hides_edit_for_other_users_message() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.held = vec![
            HeldItem {
                key: "mine".into(),
                mode: "steer".into(),
                by: Some("u-jordan".into()),
                text: "My held message".into(),
            },
            HeldItem {
                key: "theirs".into(),
                mode: "followUp".into(),
                by: Some("u-guest".into()),
                text: "Guest held message".into(),
            },
        ];
        let mut rt = Runtime::new(st, held_for_state_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("held-edit-mine")),
            "own held item must show Edit"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("held-edit-theirs")),
            "another person's held item must not show Edit"
        );

        // Narrow width with long text must not overflow.
        let mut narrow = DesktopState::new_with_demo(None, None, true);
        narrow.apply_scene("chat");
        narrow.app.rooms.get_mut(&101).expect("room").held = vec![HeldItem {
            key: "long".into(),
            mode: "followUp".into(),
            by: Some("u-jordan".into()),
            text: "A very long held message with /a/long/path/without/spaces/that/must/truncate/cleanly.rs".into(),
        }];
        let mut rt_narrow = Runtime::new(narrow, composer_view, (360.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt_narrow.frame(step as f64 * 0.5);
        }
        assert_no_horizontal_overflow(&rt_narrow, "composer-held-bar", "held bar at 360");
    }

    #[test]
    fn t39_b107d_composer_hides_held_edit_for_other_user() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.held = vec![
            HeldItem {
                key: "mine".into(),
                mode: "steer".into(),
                by: Some("u-jordan".into()),
                text: "My held message".into(),
            },
            HeldItem {
                key: "theirs".into(),
                mode: "followUp".into(),
                by: Some("u-guest".into()),
                text: "Guest held message".into(),
            },
        ];
        // Render through full `render_composer` (not `render_held_bar_for_state` directly).
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("held-edit-mine")),
            "composer must render Edit for own held item"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("held-edit-theirs")),
            "composer must hide Edit for another user's held item"
        );
    }

    #[test]
    fn sb03_held_bar_strips_from_prefix_shows_author_and_fits_narrow() {
        let make_state = || {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.users.push(pp_protocol::types::PersonSummary {
                id: "u-alex".into(),
                name: "Alex Rivera".into(),
                role: "member".into(),
                avatar: None,
                online: true,
                last_seen: None,
                sessions: None,
            });
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.held = vec![
                HeldItem {
                    key: "held-own".into(),
                    mode: "followUp".into(),
                    by: Some("u-jordan".into()),
                    text: "[from: Owner] SW-B held msg 1".into(),
                },
                HeldItem {
                    key: "held-other".into(),
                    mode: "steer".into(),
                    by: Some("u-alex".into()),
                    text: "[from: Alex Rivera] Held by Alex".into(),
                },
            ];
            st
        };

        let row_text = |rt: &Runtime<DesktopState>, key: &str| -> String {
            let all = rt.elements();
            let Some((idx, _)) = all
                .iter()
                .enumerate()
                .find(|(_, e)| !e.exiting && e.key.as_deref() == Some(key))
            else {
                return String::new();
            };
            all.iter()
                .filter(|e| !e.exiting && e.parent == Some(idx))
                .filter_map(|e| e.text.as_deref())
                .collect::<Vec<_>>()
                .join(" ")
        };

        for width in [640.0, 360.0] {
            let mut rt = Runtime::new(make_state(), composer_view, (width, 400.0), Env::new(true, 1.0));
            for step in 0..4 {
                rt.frame(step as f64 * 0.5);
            }
            let own_row = row_text(&rt, "held-item-held-own");
            let other_row = row_text(&rt, "held-item-held-other");
            assert!(
                !own_row.contains("[from:"),
                "held own row must strip [from: ...] prefix: {own_row:?}"
            );
            assert!(
                own_row.contains("SW-B held msg 1"),
                "held own row must keep message body: {own_row:?}"
            );
            assert!(
                own_row.contains("· you"),
                "held own row must show web author label `· you`: {own_row:?}"
            );
            assert!(
                !other_row.contains("[from:"),
                "held other row must strip [from: ...] prefix: {other_row:?}"
            );
            assert!(
                other_row.contains("Held by Alex"),
                "held other row must keep message body: {other_row:?}"
            );
            assert!(
                other_row.contains("· Alex Rivera"),
                "held other row must show web author label `· Alex Rivera`: {other_row:?}"
            );
            assert_no_horizontal_overflow(
                &rt,
                "composer-held-bar",
                &format!("held bar with author at {width}"),
            );
        }
    }

    #[test]
    fn sb03_edit_held_strips_from_prefix() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.held = vec![HeldItem {
            key: "held-own".into(),
            mode: "followUp".into(),
            by: Some("u-jordan".into()),
            text: "[from: Owner] SW-B held msg 1".into(),
        }];
        st.edit_held_message(101, "held-own");
        assert_eq!(
            st.composer_edit.text, "SW-B held msg 1",
            "Edit on held message must not leave [from: Owner] prefix in composer"
        );
    }

    #[test]
    fn sc03_edit_held_focuses_composer_and_puts_caret_at_end() {
        use rune::{Key, KeyEvent, Mods};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.held = vec![HeldItem {
            key: "held-sc03".into(),
            mode: "followUp".into(),
            by: Some("u-jordan".into()),
            text: "[from: Owner] held msg".into(),
        }];
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            !rt.state.composer_edit.focused,
            "composer starts unfocused before clicking held Edit"
        );

        rt.click("held-edit-held-sc03");
        rt.frame(2.5);
        assert!(
            rt.state.composer_edit.focused,
            "SC-03: clicking Edit on a held message must focus the composer input"
        );
        assert_eq!(rt.state.composer_edit.text, "held msg");
        assert_eq!(
            (rt.state.composer_edit.anchor, rt.state.composer_edit.focus),
            ("held msg".len(), "held msg".len()),
            "SC-03: caret must sit at the end of the withdrawn held text"
        );

        rt.key(KeyEvent {
            key: Key::Text("!".into()),
            mods: Mods::default(),
        });
        rt.frame(3.0);
        assert_eq!(
            rt.state.composer_edit.text, "held msg!",
            "SC-03: typing immediately after held Edit must append to the composer draft"
        );
        assert_eq!(rt.state.app.active_draft(), "held msg!");
    }
}
